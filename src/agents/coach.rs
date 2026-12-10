//! Coach agent: reviews rated roasts (context, register, target analysis,
//! response, 👍/👎/😂 scores, and immediate chat follow-ups) and evolves the
//! compact server humour playbook stored in `prompt_lessons` (plus optional
//! server lore updates).

use serde::Deserialize;
use tracing::Instrument;

use crate::agents::llm::{self, LlmService, ROAST_LIMITS};
use crate::db::{LoreEntry, MemoryRepository, PromptLesson, RatedRoast, RegisterScore};
use crate::error::LlmError;

/// Maximum rated roasts inspected per evolution pass.
const MAX_ROASTS_FOR_COACH: usize = 20;
/// Hard ceiling on the learned playbook so it never bloats the roast prompt.
pub const MAX_LESSONS_CHARS: usize = 1200;
const MAX_LESSONS_LINES: usize = 10;
const MAX_LORE_NOTE_CHARS: usize = 240;

const COACH_PREAMBLE: &str = r#"Tu es le coach d'humour de Some(roast), un bot de roast sarcastique sur un serveur Discord privé d'anciens étudiants de TELECOM Nancy (ingénieurs en informatique/IA, humour de potes tech en français parlé).

TA MISSION
On te donne :
1. Les notes d'humour actuelles du bot (s'il y en a).
2. Les stats de performance par registre d'humour (scores 👍/👎/😂).
3. Le lore / running gags déjà mémorisés sur le serveur.
4. Les derniers roasts notés par les membres, avec leur contexte de conversation, le registre tiré, la réponse postée, le score des réactions et parfois les réactions écrites dans le chat juste après.

Tu dois analyser POURQUOI les roasts positifs ont marché et POURQUOI les roasts négatifs ont floppé, puis produire une version améliorée et COMPACTE des notes d'humour du bot.

RÈGLES STRICTES
- Écris les notes en français naturel, direct, concret et actionnable.
- Maximum 8 à 10 puces ("- ..."), maximum 1000 caractères au total. Fusionne, remplace ou supprime les vieilles règles redondantes : ne fais JAMAIS une liste qui grossit à l'infini.
- Ne contredis JAMAIS les règles techniques fixes du bot (format JSON, mentions <@id>, limite de 40 mots, ne jamais inventer de faits).
- Concentre-toi sur le fond et le style : ce qui fait rire CE groupe, les défauts précis vus dans les flops (ex: erreurs de lecture de graphiques, calques anglais, chutes artificielles, deuxième vanne rajoutée, hors-sujet, manque de mordant ou trop long).
- Si un vrai running gag récurrent sur un membre ou un sujet ressort clairement du contexte (ex: quelqu'un connu pour défendre DeepSeek), tu peux proposer 0 à 2 entrées courtes dans `lore_updates`. Sinon laisse `lore_updates` vide `[]`.
- Réponds UNIQUEMENT en JSON valide :
{"lessons":"- règle 1\n- règle 2","summary":"Résumé court des changements en 1 phrase","lore_updates":[{"topic":"nom_court","note":"fait/running gag court"}]}"#;

#[derive(Debug, Clone, Deserialize)]
struct CoachOutput {
    lessons: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    lore_updates: Vec<LoreUpdate>,
}

#[derive(Debug, Clone, Deserialize)]
struct LoreUpdate {
    topic: String,
    note: String,
}

/// Result of one coach evolution run.
#[derive(Debug, Clone)]
pub struct EvolutionReport {
    pub lesson: PromptLesson,
    pub lore_updated: Vec<(String, String)>,
    pub model_used: String,
}

/// Run the Coach agent on the recent rated roasts and persist a new active
/// version of `prompt_lessons` (and any new `server_lore`).
pub async fn evolve_prompt(
    llm: &LlmService,
    memory: &dyn MemoryRepository,
    triggered_by: &str,
) -> Result<EvolutionReport, LlmError> {
    let rated = memory
        .get_recent_rated_roasts(MAX_ROASTS_FOR_COACH)
        .await
        .map_err(|e| LlmError::Completion(e.to_string()))?;
    if rated.is_empty() {
        return Err(LlmError::Parse(
            "Aucun roast noté pour l'instant (réagis avec 👍 ou 👎 d'abord).".into(),
        ));
    }

    let current = memory
        .get_active_prompt_lessons()
        .await
        .map_err(|e| LlmError::Completion(e.to_string()))?;
    let register_scores = memory
        .get_register_scores()
        .await
        .map_err(|e| LlmError::Completion(e.to_string()))?;
    let lore = memory
        .list_lore()
        .await
        .map_err(|e| LlmError::Completion(e.to_string()))?;

    let user_prompt = build_coach_prompt(current.as_ref(), &register_scores, &lore, &rated);
    let model_name = llm.coach_model_name().to_string();

    async {
        tracing::info!(
            model = %model_name,
            rated_count = rated.len(),
            triggered_by,
            "starting prompt coach evolution"
        );
        let agent = llm.build_plain_agent(&model_name, COACH_PREAMBLE);
        let run = llm::with_timeout(
            ROAST_LIMITS.timeout,
            llm::run_agent(
                &agent,
                rig::message::Message::user(user_prompt),
                ROAST_LIMITS,
            ),
        )
        .await?;

        let parsed = parse_coach_output(&run.text)?;
        let lessons = normalize_lessons(&parsed.lessons)?;
        let summary = if parsed.summary.trim().is_empty() {
            format!("Mise à jour basée sur {} roasts notés", rated.len())
        } else {
            truncate_chars(parsed.summary.trim(), 240)
        };

        let saved = memory
            .save_prompt_lessons(&lessons, &summary, rated.len() as i64, triggered_by)
            .await
            .map_err(|e| LlmError::Completion(e.to_string()))?;

        let mut lore_updated = Vec::new();
        for item in parsed.lore_updates.into_iter().take(3) {
            let topic = normalize_lore_topic(&item.topic);
            let note = truncate_chars(&collapse_ws(&item.note), MAX_LORE_NOTE_CHARS);
            if !topic.is_empty() && !note.is_empty() {
                if let Err(e) = memory.set_lore(&topic, &note, triggered_by).await {
                    tracing::warn!(topic, error = %e, "failed to save coach lore update");
                } else {
                    lore_updated.push((topic, note));
                }
            }
        }

        tracing::info!(
            version = saved.version,
            summary = %saved.summary,
            lore_updates = lore_updated.len(),
            "prompt coach evolution saved"
        );

        Ok(EvolutionReport {
            lesson: saved,
            lore_updated,
            model_used: model_name,
        })
    }
    .instrument(llm::request_span("coach.evolve"))
    .await
}

/// Normalize a lore key to lowercase trimmed ASCII/UTF-8 without extra whitespace.
pub fn normalize_lore_topic(raw: &str) -> String {
    collapse_ws(raw).to_lowercase()
}

fn build_coach_prompt(
    current: Option<&PromptLesson>,
    register_scores: &[RegisterScore],
    lore: &[LoreEntry],
    rated: &[RatedRoast],
) -> String {
    let mut out = String::new();
    match current {
        Some(lesson) => {
            out.push_str(&format!(
                "=== NOTES ACTUELLES (v{}, basées sur {} roasts) ===\n{}\n\n",
                lesson.version, lesson.source_count, lesson.content
            ));
        }
        None => {
            out.push_str("=== NOTES ACTUELLES ===\n(Aucune pour l'instant — première version)\n\n");
        }
    }

    out.push_str("=== STATS PAR REGISTRE ===\n");
    if register_scores.is_empty() {
        out.push_str("(Aucune stat de registre)\n\n");
    } else {
        for r in register_scores {
            out.push_str(&format!(
                "- {} : score total {:+}, {} notés ({} positifs, {} négatifs)\n",
                r.register, r.total_score, r.rated_count, r.positive_count, r.negative_count
            ));
        }
        out.push('\n');
    }

    out.push_str("=== LORE SERVEUR EXISTANT ===\n");
    if lore.is_empty() {
        out.push_str("(Vide)\n\n");
    } else {
        for l in lore {
            out.push_str(&format!("- {} : {}\n", l.topic, l.note));
        }
        out.push('\n');
    }

    out.push_str("=== DERNIERS ROASTS NOTÉS ===\n");
    for (idx, r) in rated.iter().enumerate() {
        let reg = r.register.as_deref().unwrap_or("-");
        out.push_str(&format!(
            "\n--- Roast #{} | agent={} | registre={} | score={:+} (pos={}, neg={}) ---\n",
            idx + 1,
            r.agent_type,
            reg,
            r.net_score,
            r.upvotes,
            r.downvotes
        ));
        out.push_str(&format!(
            "Déclencheur : {}\n",
            truncate_chars(&r.trigger_text, 220)
        ));
        if let Some(target) = &r.target_analysis {
            out.push_str(&format!(
                "Analyse interne : {}\n",
                truncate_chars(target, 280)
            ));
        }
        out.push_str(&format!(
            "Extrait contexte :\n{}\n",
            truncate_tail(&r.transcript, 900)
        ));
        out.push_str(&format!("Réponse du bot : {}\n", r.response));
        if let Some(followup) = &r.followup_context {
            out.push_str(&format!("Réactions écrites juste après :\n{followup}\n"));
        }
    }

    out.push_str("\nProduis le JSON demandé (lessons, summary, lore_updates).");
    out
}

fn parse_coach_output(raw: &str) -> Result<CoachOutput, LlmError> {
    let trimmed = raw.trim();
    let stripped = strip_code_fences(trimmed);
    for candidate in [trimmed, stripped] {
        for (start, _) in candidate.match_indices('{') {
            let mut stream =
                serde_json::Deserializer::from_str(&candidate[start..]).into_iter::<CoachOutput>();
            if let Some(Ok(parsed)) = stream.next() {
                return Ok(parsed);
            }
        }
    }
    Err(LlmError::Parse(format!(
        "Le coach n'a pas renvoyé de JSON valide : {}",
        llm::excerpt(trimmed, 240)
    )))
}

fn strip_code_fences(raw: &str) -> &str {
    let Some(open) = raw.find("```") else {
        return raw;
    };
    let after = &raw[open + 3..];
    let body = match after.find('\n') {
        Some(nl) if !after[..nl].contains('{') => &after[nl + 1..],
        _ => after.trim_start_matches(|c: char| c.is_ascii_alphabetic()),
    };
    match body.find("```") {
        Some(close) => body[..close].trim(),
        None => body.trim(),
    }
}

fn normalize_lessons(raw: &str) -> Result<String, LlmError> {
    let lines: Vec<String> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(MAX_LESSONS_LINES)
        .map(|l| {
            if l.starts_with('-') || l.starts_with('•') {
                l.to_string()
            } else {
                format!("- {l}")
            }
        })
        .collect();
    if lines.is_empty() {
        return Err(LlmError::Parse(
            "Le coach a renvoyé des notes vides.".into(),
        ));
    }
    Ok(truncate_chars(&lines.join("\n"), MAX_LESSONS_CHARS))
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    match s.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", &s[..end]),
        None => s.to_string(),
    }
}

fn truncate_tail(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        return s.to_string();
    }
    let skip = total - max_chars;
    let tail: String = s.chars().skip(skip).collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_coach_json_with_fences() {
        let raw = "Voici :\n```json\n{\"lessons\":\"- Sois sec\\n- Lis bien les axes\",\"summary\":\"Plus sec\",\"lore_updates\":[{\"topic\":\"Rom100main\",\"note\":\"Fan de DeepSeek\"}]}\n```";
        let out = parse_coach_output(raw).unwrap();
        assert!(out.lessons.contains("Sois sec"));
        assert_eq!(out.summary, "Plus sec");
        assert_eq!(out.lore_updates.len(), 1);
        assert_eq!(
            normalize_lore_topic(&out.lore_updates[0].topic),
            "rom100main"
        );
    }

    #[test]
    fn normalizes_and_caps_lessons() {
        let raw = (1..=15)
            .map(|i| format!("règle {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let normalized = normalize_lessons(&raw).unwrap();
        assert_eq!(normalized.lines().count(), MAX_LESSONS_LINES);
        assert!(normalized.lines().all(|l| l.starts_with("- ")));
        assert!(normalized.chars().count() <= MAX_LESSONS_CHARS);
    }
}
