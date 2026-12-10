//! Lightweight lookup of older messages in the same Discord channel when the
//! trigger mentions a topic/keyword absent from the recent 6-hour window (e.g.
//! a running gag from a few days ago).

use std::collections::HashSet;

use poise::serenity_prelude as serenity;

use crate::bot::context::{TranscriptMessage, is_bare};

/// Max older messages fetched beyond the initial 20-message window (1 API call).
const OLDER_HISTORY_FETCH_LIMIT: u8 = 100;
/// Max matching older messages injected as background context.
const MAX_OLDER_MATCHES: usize = 5;
/// Max keywords searched per trigger.
const MAX_KEYWORDS: usize = 4;

/// A single older message from the channel that matched a trigger keyword.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalMatch {
    pub timestamp: serenity::Timestamp,
    pub author_name: String,
    pub author_id: serenity::UserId,
    pub content: String,
    pub matched_keyword: String,
}

/// Extract distinctive keywords from the trigger that do NOT already appear in
/// the non-trigger messages of the current conversation window.
pub fn extract_missing_keywords(trigger_text: &str, window: &[TranscriptMessage]) -> Vec<String> {
    if is_bare(trigger_text) {
        return Vec::new();
    }

    // Strip mentions and URLs so we only inspect real words.
    let cleaned = strip_mentions_and_urls(trigger_text);
    let recent_haystack = build_window_haystack(window);

    let mut seen = HashSet::new();
    let mut keywords = Vec::new();
    for raw in cleaned.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_') {
        let token = raw
            .trim_matches(|c: char| c == '-' || c == '_')
            .to_lowercase();
        if token.chars().count() < 4 || is_stopword(&token) {
            continue;
        }
        if recent_haystack.contains(&token) {
            continue;
        }
        if seen.insert(token.clone()) {
            keywords.push(token);
            if keywords.len() >= MAX_KEYWORDS {
                break;
            }
        }
    }
    keywords
}

/// Search `dropped_raw` (messages already fetched before the 6h gap cut) and,
/// if fewer than `MAX_OLDER_MATCHES` are found, fetch up to 100 older messages
/// from Discord before `oldest_id`.
pub async fn find_older_matches(
    ctx: &serenity::Context,
    channel_id: serenity::ChannelId,
    self_id: serenity::UserId,
    keywords: &[String],
    dropped_raw: &[serenity::Message],
    oldest_fetched_id: Option<serenity::MessageId>,
) -> Vec<HistoricalMatch> {
    if keywords.is_empty() {
        return Vec::new();
    }

    let mut candidates: Vec<serenity::Message> = dropped_raw.to_vec();
    // Sort newest first so we prioritize the most recent matching context.
    candidates.sort_by_key(|m| std::cmp::Reverse(m.id));

    let mut matches = collect_matches(&candidates, self_id, keywords, MAX_OLDER_MATCHES);
    if matches.len() >= MAX_OLDER_MATCHES {
        matches.reverse();
        return matches;
    }

    if let Some(before_id) = oldest_fetched_id {
        match channel_id
            .messages(
                &ctx.http,
                serenity::builder::GetMessages::new()
                    .before(before_id)
                    .limit(OLDER_HISTORY_FETCH_LIMIT),
            )
            .await
        {
            Ok(older_page) => {
                let remaining = MAX_OLDER_MATCHES - matches.len();
                matches.extend(collect_matches(&older_page, self_id, keywords, remaining));
            }
            Err(e) => {
                tracing::debug!("Older channel history lookup skipped: {e}");
            }
        }
    }

    // Chronological order (oldest first) for readability.
    matches.reverse();
    matches
}

fn collect_matches(
    messages: &[serenity::Message],
    self_id: serenity::UserId,
    keywords: &[String],
    limit: usize,
) -> Vec<HistoricalMatch> {
    let mut out = Vec::new();
    for m in messages {
        if out.len() >= limit {
            break;
        }
        // Skip the bot's own automatic link conversion headers.
        if m.author.id == self_id && m.content.trim().ends_with("posted :") {
            continue;
        }
        let Some((keyword, snippet)) = match_message(m, keywords) else {
            continue;
        };
        let author_name = m
            .member
            .as_ref()
            .and_then(|mb| mb.nick.clone())
            .or_else(|| m.author.global_name.clone())
            .unwrap_or_else(|| m.author.name.clone());
        out.push(HistoricalMatch {
            timestamp: m.timestamp,
            author_name,
            author_id: m.author.id,
            content: snippet,
            matched_keyword: keyword,
        });
    }
    out
}

fn match_message(m: &serenity::Message, keywords: &[String]) -> Option<(String, String)> {
    let mut parts = Vec::new();
    let trimmed = m.content.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_string());
    }
    for s in &m.message_snapshots {
        if !s.content.trim().is_empty() {
            parts.push(s.content.trim().to_string());
        }
    }
    for e in &m.embeds {
        if let Some(title) = e.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            parts.push(title.to_string());
        }
        if let Some(desc) = e
            .description
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            parts.push(desc.to_string());
        }
    }
    if parts.is_empty() {
        return None;
    }
    let combined = parts.join(" — ");
    let lower = combined.to_lowercase();
    let matched = keywords.iter().find(|k| lower.contains(k.as_str()))?;
    let snippet = collapse_and_truncate(&combined, 220);
    Some((matched.clone(), snippet))
}

fn build_window_haystack(window: &[TranscriptMessage]) -> String {
    let mut out = String::new();
    for m in window.iter().filter(|m| !m.is_trigger) {
        out.push_str(&m.content);
        out.push(' ');
        for f in &m.forwarded {
            out.push_str(f);
            out.push(' ');
        }
        for e in &m.embeds {
            if let Some(t) = &e.title {
                out.push_str(t);
                out.push(' ');
            }
            if let Some(d) = &e.description {
                out.push_str(d);
                out.push(' ');
            }
        }
    }
    out.to_lowercase()
}

fn strip_mentions_and_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if word.starts_with("http://")
            || word.starts_with("https://")
            || word.starts_with("<@")
            || word.starts_with("(<@")
            || word.starts_with("@Moi")
        {
            continue;
        }
        out.push_str(word);
        out.push(' ');
    }
    out
}

fn collapse_and_truncate(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match collapsed.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", &collapsed[..end]),
        None => collapsed,
    }
}

fn is_stopword(token: &str) -> bool {
    matches!(
        token,
        "roast"
            | "roaste"
            | "roaster"
            | "clash"
            | "clache"
            | "vanne"
            | "blague"
            | "drole"
            | "drôle"
            | "avis"
            | "donne"
            | "donnes"
            | "nous"
            | "vous"
            | "leur"
            | "leurs"
            | "elle"
            | "elles"
            | "avec"
            | "sans"
            | "dans"
            | "pour"
            | "mais"
            | "donc"
            | "alors"
            | "quoi"
            | "quel"
            | "quels"
            | "quelle"
            | "quelles"
            | "tout"
            | "tous"
            | "toute"
            | "toutes"
            | "cette"
            | "celui"
            | "celle"
            | "ceux"
            | "aussi"
            | "meme"
            | "même"
            | "plus"
            | "moins"
            | "bien"
            | "tres"
            | "très"
            | "trop"
            | "juste"
            | "genre"
            | "vrai"
            | "vraiment"
            | "fait"
            | "fais"
            | "faire"
            | "dire"
            | "parle"
            | "parler"
            | "sont"
            | "etait"
            | "était"
            | "etre"
            | "être"
            | "avoir"
            | "comme"
            | "quand"
            | "comment"
            | "pourquoi"
            | "truc"
            | "trucs"
            | "chose"
            | "mec"
            | "gars"
            | "pote"
            | "potes"
            | "regard"
            | "regarde"
            | "tiens"
            | "allez"
            | "vas-y"
            | "this"
            | "that"
            | "true"
            | "what"
            | "about"
            | "with"
            | "from"
            | "they"
            | "them"
            | "have"
            | "just"
            | "some"
            | "notice"
            | "something"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::context::AuthorIdentity;

    fn msg(id: u64, text: &str, is_trigger: bool) -> TranscriptMessage {
        TranscriptMessage {
            id: serenity::MessageId::new(id),
            timestamp: serenity::Timestamp::from_unix_timestamp(1_000_000 + id as i64).unwrap(),
            author: AuthorIdentity {
                id: serenity::UserId::new(id),
                name: format!("u{id}"),
                is_bot: false,
                is_self: false,
            },
            content: text.into(),
            is_trigger,
            is_reply_target: false,
            reply_to: None,
            reply_quote: None,
            forwarded: vec![],
            attachments: vec![],
            stickers: vec![],
            embeds: vec![],
            visuals: vec![],
        }
    }

    #[test]
    fn extracts_keywords_missing_from_recent_window() {
        let window = vec![
            msg(1, "Microslop compétitif ?", false),
            msg(
                2,
                "@Moi (<@1482700154518769664>) roast romain ce fan de DeepSeek",
                true,
            ),
        ];
        let keywords = extract_missing_keywords(&window[1].content, &window);
        assert!(keywords.contains(&"deepseek".to_string()));
        assert!(keywords.contains(&"romain".to_string()));
        assert!(!keywords.contains(&"roast".to_string()));
    }

    #[test]
    fn skips_keywords_already_present_in_window() {
        let window = vec![
            msg(1, "DeepSeek for the win", false),
            msg(2, "@Moi (<@999>) roast ce fan de DeepSeek", true),
        ];
        let keywords = extract_missing_keywords(&window[1].content, &window);
        assert!(!keywords.contains(&"deepseek".to_string()));
    }

    #[test]
    fn bare_triggers_produce_no_keywords() {
        let window = vec![msg(1, "salut", false), msg(2, "@Moi (<@999>) .", true)];
        assert!(extract_missing_keywords(&window[1].content, &window).is_empty());
    }
}
