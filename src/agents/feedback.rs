//! Server-specific humour guidance loaded from DB feedback, learned lessons,
//! and server lore, then formatted into a compact prompt note.

use crate::bot::context::{ChannelContext, formatter};
use crate::db::{LoreEntry, MemoryRepository, RatedRoast, RegisterScore};

/// Max best-rated roasts injected as positive few-shots.
const MAX_TOP_EXAMPLES: usize = 3;
/// Max worst-rated roasts injected as negative examples ("flops to avoid").
const MAX_WORST_EXAMPLES: usize = 2;
/// Max stored transcript characters in `roast_history`.
const MAX_STORED_TRANSCRIPT_CHARS: usize = 6000;

/// Learned humour context loaded before generating a roast.
#[derive(Debug, Clone, Default)]
pub struct RoastGuidance {
    pub prompt_version: i64,
    pub lessons: Option<String>,
    pub top_roasts: Vec<RatedRoast>,
    pub worst_roasts: Vec<RatedRoast>,
    pub lore: Vec<LoreEntry>,
    pub register_scores: Vec<RegisterScore>,
}

impl RoastGuidance {
    /// Load active lessons, top/flop examples, server lore and register scores.
    /// Any individual DB error degrades gracefully so roasts never fail because
    /// of feedback storage.
    pub async fn load(memory: &dyn MemoryRepository) -> Self {
        let active = match memory.get_active_prompt_lessons().await {
            Ok(active) => active,
            Err(e) => {
                tracing::warn!("Could not load active prompt lessons: {e}");
                None
            }
        };
        let top_roasts = memory
            .get_top_roasts(MAX_TOP_EXAMPLES)
            .await
            .unwrap_or_else(|e| {
                tracing::warn!("Could not load top roasts: {e}");
                Vec::new()
            });
        let worst_roasts = memory
            .get_worst_roasts(MAX_WORST_EXAMPLES)
            .await
            .unwrap_or_else(|e| {
                tracing::warn!("Could not load worst roasts: {e}");
                Vec::new()
            });
        let lore = memory.list_lore().await.unwrap_or_else(|e| {
            tracing::warn!("Could not load server lore: {e}");
            Vec::new()
        });
        let register_scores = memory.get_register_scores().await.unwrap_or_else(|e| {
            tracing::warn!("Could not load register scores: {e}");
            Vec::new()
        });

        Self {
            prompt_version: active.as_ref().map(|a| a.version).unwrap_or(0),
            lessons: active.map(|a| a.content),
            top_roasts,
            worst_roasts,
            lore,
            register_scores,
        }
    }

    /// Format the learned guidance into a prompt note, or `None` when the DB
    /// has no lore, lessons, or rated examples yet.
    pub fn format_note(&self) -> Option<String> {
        let mut sections = Vec::new();

        if !self.lore.is_empty() {
            let lines = self
                .lore
                .iter()
                .take(20)
                .map(|l| format!("- {} : {}", l.topic, truncate_one_line(&l.note, 220)))
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!(
                "MÉMOIRE DU SERVEUR (running gags connus — utilise-les seulement si ça colle au sujet du moment) :\n{lines}"
            ));
        }

        if let Some(lessons) = self
            .lessons
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sections.push(format!(
                "NOTES D'HUMOUR APPRISES SUR CE SERVEUR (v{} — à respecter en priorité pour le style) :\n{lessons}",
                self.prompt_version
            ));
        }

        if !self.top_roasts.is_empty() {
            let lines = self
                .top_roasts
                .iter()
                .map(|r| {
                    format!(
                        "- [score +{}] Déclencheur : « {} » → Roast apprécié : « {} »",
                        r.net_score,
                        truncate_one_line(&r.trigger_text, 120),
                        truncate_one_line(&r.response, 220),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!(
                "CE QUI FAIT RIRE CE SERVEUR (exemples 👍/😂 — inspire-toi du rythme et du mordant, sans répéter les mêmes vannes) :\n{lines}"
            ));
        }

        if !self.worst_roasts.is_empty() {
            let lines = self
                .worst_roasts
                .iter()
                .map(|r| {
                    let followup = r
                        .followup_context
                        .as_deref()
                        .map(|f| format!(" | Réaction du chat : « {} »", truncate_one_line(f, 120)))
                        .unwrap_or_default();
                    format!(
                        "- [score {}] Déclencheur : « {} » → Flop : « {} »{followup}",
                        r.net_score,
                        truncate_one_line(&r.trigger_text, 120),
                        truncate_one_line(&r.response, 220),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!(
                "FLOPS À NE PAS REPRODUIRE (exemples 👎) :\n{lines}"
            ));
        }

        (!sections.is_empty()).then(|| sections.join("\n\n"))
    }
}

/// Compact plain-text snapshot of a channel context for `roast_history`.
pub fn format_transcript_snapshot(context: &ChannelContext) -> String {
    let mut text = format!(
        "#{} ({})\n",
        context.channel_name,
        context.channel_description.as_deref().unwrap_or("no topic")
    );
    for block in formatter::format_messages(context) {
        text.push_str(&block);
    }
    if text.chars().count() > MAX_STORED_TRANSCRIPT_CHARS {
        let kept: String = text.chars().take(MAX_STORED_TRANSCRIPT_CHARS).collect();
        format!("{kept}…")
    } else {
        text
    }
}

fn truncate_one_line(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match collapsed.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", &collapsed[..end]),
        None => collapsed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_roast(response: &str, score: i64, followup: Option<&str>) -> RatedRoast {
        RatedRoast {
            bot_message_id: "1".into(),
            channel_id: "2".into(),
            agent_type: "channel".into(),
            register: Some("deadpan".into()),
            model_name: "m".into(),
            prompt_version: 1,
            transcript: "t".into(),
            trigger_text: "roast romain".into(),
            target_analysis: Some("romain".into()),
            response: response.into(),
            followup_context: followup.map(String::from),
            created_at: "2026-12-10T22:00:00Z".into(),
            net_score: score,
            upvotes: score.max(0),
            downvotes: (-score).max(0),
        }
    }

    #[test]
    fn empty_guidance_produces_no_note() {
        assert!(RoastGuidance::default().format_note().is_none());
    }

    #[test]
    fn guidance_formats_lore_lessons_and_examples() {
        let guidance = RoastGuidance {
            prompt_version: 3,
            lessons: Some("- Reste sec et court.".into()),
            top_roasts: vec![sample_roast("Vanne qui tape", 3, None)],
            worst_roasts: vec![sample_roast("Casio 37e", -2, Some("BaptTF: pas drôle"))],
            lore: vec![LoreEntry {
                topic: "rom100main".into(),
                note: "Fan de DeepSeek".into(),
                updated_at: "2026-12-10T22:00:00Z".into(),
                updated_by: "u1".into(),
            }],
            register_scores: vec![],
        };
        let note = guidance.format_note().unwrap();
        assert!(note.contains("MÉMOIRE DU SERVEUR"));
        assert!(note.contains("rom100main : Fan de DeepSeek"));
        assert!(note.contains("NOTES D'HUMOUR APPRISES SUR CE SERVEUR (v3"));
        assert!(note.contains("Vanne qui tape"));
        assert!(note.contains("Casio 37e"));
        assert!(note.contains("Réaction du chat : « BaptTF: pas drôle »"));
    }
}
