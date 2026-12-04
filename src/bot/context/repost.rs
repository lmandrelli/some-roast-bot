//! The bot's own posts around a social-link conversion (`<@id> posted :`,
//! the converted URL, the fallback and failure notices), recognised from
//! their text so that the transcript can say what they are and whose link
//! they carry.

use std::sync::LazyLock;

use crate::bot::context::TranscriptMessage;
use crate::error::{LINK_FALLBACK_NOTICE, LINK_FIX_FAILED_NOTICE};
use crate::fixers::{self, Platform, Provider};

#[derive(Debug, Clone, PartialEq)]
pub struct ConvertedLink {
    pub url: String,
    pub provider: Provider,
    /// The provider translates the post to French (`/fr`).
    pub translated: bool,
}

impl ConvertedLink {
    /// "Instagram link … via kkinstagram.com (…)".
    pub fn via(&self) -> String {
        let mut out = format!("via {}", self.provider.host);
        if self.translated {
            out.push_str(", translated to French by the provider");
        }
        if self.provider.fallback {
            out.push_str(
                ", the unchecked last resort used when every other Instagram provider failed",
            );
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BotPost {
    /// `<@id> posted :`, announcing the converted link that follows.
    Header { poster: String },
    /// The converted links, alone in their message.
    Links(Vec<ConvertedLink>),
    /// Only the unchecked kkinstagram link could be posted.
    FallbackNotice,
    /// No provider could convert the link (reply to the original message).
    FixFailed,
}

/// The header, with its mention raw or expanded (`@Name (<@id>) posted :`).
static HEADER_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(?:@(.+?) \()?<@!?(\d+)>\)? posted :$").unwrap());

/// What one of the bot's own messages is, if it belongs to a conversion.
pub fn classify(content: &str) -> Option<BotPost> {
    let content = content.trim();
    if let Some(c) = HEADER_RE.captures(content) {
        let poster = match c.get(1) {
            Some(name) => format!("{} (<@{}>)", name.as_str(), &c[2]),
            None => format!("<@{}>", &c[2]),
        };
        return Some(BotPost::Header { poster });
    }
    if content.starts_with(LINK_FALLBACK_NOTICE) {
        return Some(BotPost::FallbackNotice);
    }
    if content.starts_with(LINK_FIX_FAILED_NOTICE) {
        return Some(BotPost::FixFailed);
    }
    converted_links(content.split_whitespace()).map(BotPost::Links)
}

/// The conversion a message of the bot carries, if any.
pub fn self_post(m: &TranscriptMessage) -> Option<BotPost> {
    m.author.is_self.then(|| classify(&m.content)).flatten()
}

fn converted_links<'a>(tokens: impl Iterator<Item = &'a str>) -> Option<Vec<ConvertedLink>> {
    let links = tokens
        .map(|token| {
            fixers::provider_of(token).map(|provider| ConvertedLink {
                url: token.to_string(),
                provider,
                translated: token.trim_end_matches('/').ends_with("/fr"),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!links.is_empty()).then_some(links)
}

/// Converted links at the start of a reply quote (`<urls> [preview …]`).
pub fn quoted_links(quote: &str) -> Option<Vec<ConvertedLink>> {
    converted_links(quote.split_whitespace().take_while(|t| !t.starts_with('[')))
}

pub fn network(platform: Platform) -> &'static str {
    match platform {
        Platform::Twitter => "Twitter/X",
        Platform::Bluesky => "Bluesky",
        Platform::Instagram => "Instagram",
        Platform::Reddit => "Reddit",
        Platform::TikTok => "TikTok",
    }
}

/// "Instagram", or "social" when the links mix networks.
pub fn networks(links: &[ConvertedLink]) -> &'static str {
    match links.first() {
        Some(first)
            if links
                .iter()
                .all(|l| l.provider.platform == first.provider.platform) =>
        {
            network(first.provider.platform)
        }
        _ => "social",
    }
}

/// Who shared the link of the conversion at `index`: the header among the
/// bot's messages just before it.
pub fn poster_before(messages: &[TranscriptMessage], index: usize) -> Option<String> {
    messages[..index]
        .iter()
        .rev()
        .take(3)
        .take_while(|m| m.author.is_self)
        .find_map(|m| match self_post(m) {
            Some(BotPost::Header { poster }) => Some(poster),
            _ => None,
        })
}

/// The poster of the conversion at `index`, or a placeholder when its
/// header is outside the transcript.
pub fn poster_or_member(messages: &[TranscriptMessage], index: usize) -> String {
    poster_before(messages, index).unwrap_or_else(|| "a member".into())
}

/// One phrase for a conversion that a reply points at.
pub fn describe_target(messages: &[TranscriptMessage], index: usize) -> Option<String> {
    match self_post(&messages[index])? {
        BotPost::Header { poster } => Some(format!(
            "your repost header for the link {poster} shared (the converted link follows it)"
        )),
        BotPost::Links(links) => Some(format!(
            "your automatic conversion of the {} link shared by {} ({})",
            networks(&links),
            poster_or_member(messages, index),
            links[0].via()
        )),
        BotPost::FallbackNotice | BotPost::FixFailed => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_headers_raw_and_expanded() {
        assert_eq!(
            classify("<@12> posted :"),
            Some(BotPost::Header {
                poster: "<@12>".into()
            })
        );
        assert_eq!(
            classify("@Kevin (<@2>) posted :"),
            Some(BotPost::Header {
                poster: "Kevin (<@2>)".into()
            })
        );
        assert_eq!(classify("@Kevin (<@2>) posted : mdr"), None);
    }

    #[test]
    fn recognises_converted_links_and_notices() {
        let Some(BotPost::Links(links)) =
            classify("https://kkinstagram.com/reel/A https://fxtwitter.com/a/status/1/fr")
        else {
            panic!("links");
        };
        assert_eq!(links.len(), 2);
        assert!(links[0].provider.fallback);
        assert!(links[1].translated);
        assert_eq!(networks(&links), "social");
        assert_eq!(classify("regarde https://fxtwitter.com/a/status/1"), None);
        assert_eq!(
            classify(&crate::error::link_fallback_response()),
            Some(BotPost::FallbackNotice)
        );
        assert_eq!(
            classify(&crate::error::bot_error_response(
                &crate::error::BotError::LinkFix("x".into())
            )),
            Some(BotPost::FixFailed)
        );
        assert_eq!(classify("salut"), None);
    }

    #[test]
    fn quoted_links_stop_at_the_preview() {
        let links =
            quoted_links("https://fxtwitter.com/a/status/1 [preview content: Benchmarks]").unwrap();
        assert_eq!(links[0].provider.host, "fxtwitter.com");
        assert!(quoted_links("ah https://fxtwitter.com/a/status/1").is_none());
    }
}
