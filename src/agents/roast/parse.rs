//! Tolerant reading of the roast JSON contract
//! `{"response": "...", "topic": "..."}`.

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::error::LlmError;

/// Longest plain-text answer accepted when the model ignored the JSON
/// format, in characters: a longer one is probably reasoning, not a roast.
const PLAIN_TEXT_MAX: usize = 1000;

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct RoastOutput {
    /// The text sent on Discord.
    pub response: String,
    /// Microsoft roast: the news used, remembered to avoid repeats.
    #[serde(default)]
    pub topic: Option<String>,
    /// Any other field (analysis such as "target", "drafts" or "angle"):
    /// logged, never sent.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    /// Humour register drawn for this roast (populated by the harness, never parsed from JSON).
    #[serde(skip)]
    pub register: Option<String>,
}

/// Reads the roast JSON, tolerating code fences, prose around the object,
/// and raw line breaks inside strings.
pub fn parse_roast_response(raw: &str) -> Result<RoastOutput, LlmError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(LlmError::Parse("the answer is empty".into()));
    }
    let mut last_error = None;
    // The text as is (a roast may quote a code fence), then inside its
    // fence; each object that starts in it, first to last.
    for text in [trimmed, strip_fences(trimmed)] {
        for (start, _) in text.match_indices('{') {
            match first_object(&text[start..]) {
                Ok(output) => return clean(output),
                Err(e) => last_error.get_or_insert(e),
            };
        }
    }
    Err(LlmError::Parse(match last_error {
        Some(e) => format!("invalid JSON: {e}"),
        None => "no JSON object found".into(),
    }))
}

/// The answer as plain text, when the model wrote a roast without JSON.
/// Refused when it looks like broken JSON (it would leak syntax on
/// Discord) or is too long to be a roast.
pub fn plain_text_response(raw: &str) -> Option<RoastOutput> {
    let text = strip_fences(raw);
    let looks_like_json = text.contains('{') || text.contains("\"response\"");
    (!text.is_empty() && !looks_like_json && text.chars().count() <= PLAIN_TEXT_MAX).then(|| {
        RoastOutput {
            response: text.to_string(),
            topic: None,
            extra: Map::new(),
            register: None,
        }
    })
}

/// The content of the first code fence when there is one, else the text.
fn strip_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    let Some(open) = trimmed.find("```") else {
        return trimmed;
    };
    let after = &trimmed[open + 3..];
    // Skip the language tag ("json") up to the end of the line.
    let body = match after.find('\n') {
        Some(newline) if !after[..newline].contains('{') => &after[newline + 1..],
        _ => after.trim_start_matches(|c: char| c.is_ascii_alphabetic()),
    };
    match body.find("```") {
        Some(close) => body[..close].trim(),
        None => body.trim(),
    }
}

/// Parses the JSON object at the start of `text`, ignoring what follows.
fn first_object(text: &str) -> Result<RoastOutput, serde_json::Error> {
    let parse = |s: &str| {
        serde_json::Deserializer::from_str(s)
            .into_iter::<RoastOutput>()
            .next()
            .unwrap_or_else(|| serde_json::from_str(""))
    };
    parse(text).or_else(|e| match escape_raw_newlines(text) {
        Some(fixed) => parse(&fixed).map_err(|_| e),
        None => Err(e),
    })
}

/// Escapes the raw line breaks and tabs that some models put inside JSON
/// strings. `None` when there are none.
fn escape_raw_newlines(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped, mut changed) = (false, false, false);
    for c in text.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            '\n' | '\r' | '\t' if in_string => {
                changed = true;
                out.push_str(match c {
                    '\n' => "\\n",
                    '\r' => "\\r",
                    _ => "\\t",
                });
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    changed.then_some(out)
}

fn clean(output: RoastOutput) -> Result<RoastOutput, LlmError> {
    let response = output.response.trim();
    if response.is_empty() {
        return Err(LlmError::Parse(
            "response must be a non-empty string".into(),
        ));
    }
    Ok(RoastOutput {
        response: response.into(),
        topic: output
            .topic
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty()),
        extra: output.extra,
        register: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(raw: &str) -> RoastOutput {
        parse_roast_response(raw).unwrap()
    }

    #[test]
    fn parses_json_contract() {
        assert_eq!(
            ok(r#"{"response":"salut","topic":"news"}"#),
            RoastOutput {
                response: "salut".into(),
                topic: Some("news".into()),
                extra: Map::new(),
                register: None,
            }
        );
    }

    #[test]
    fn rejects_missing_or_empty_response() {
        assert!(parse_roast_response(r#"{"topic":"x"}"#).is_err());
        assert!(parse_roast_response(r#"{"response":"  "}"#).is_err());
        assert!(parse_roast_response("").is_err());
        assert!(parse_roast_response("pas de json ici").is_err());
    }

    #[test]
    fn strips_code_fences() {
        assert_eq!(ok("```json\n{\"response\":\"a\"}\n```").response, "a");
        assert_eq!(ok("```\n{\"response\":\"b\"}\n```").response, "b");
        assert_eq!(ok("```json{\"response\":\"c\"}```").response, "c");
        assert_eq!(
            ok("Voici :\n```json\n{\"response\":\"d\"}\n```\nVoilà").response,
            "d"
        );
    }

    #[test]
    fn extracts_the_object_from_prose() {
        let raw = r#"Je pense que l'angle est bon. {"response":"ça {marche} \"vraiment\"","topic":"Teams"} Fin."#;
        let out = ok(raw);
        assert_eq!(out.response, r#"ça {marche} "vraiment""#);
        assert_eq!(out.topic.as_deref(), Some("Teams"));
    }

    #[test]
    fn skips_objects_that_are_not_the_contract() {
        let raw = r#"{"thought":"x"} puis {"response":"le vrai"}"#;
        assert_eq!(ok(raw).response, "le vrai");
    }

    #[test]
    fn tolerates_raw_line_breaks_in_strings() {
        assert_eq!(
            ok("{\"response\":\"ligne 1\nligne 2\"}").response,
            "ligne 1\nligne 2"
        );
    }

    #[test]
    fn keeps_extra_fields_apart_and_cleans_topic() {
        let out = ok(r#"{"target":"Kevin","angle":"irony","response":" r ","topic":"  "}"#);
        assert_eq!(out.response, "r");
        assert_eq!(out.topic, None);
        assert_eq!(out.extra.get("target"), Some(&Value::from("Kevin")));
        assert_eq!(out.extra.get("angle"), Some(&Value::from("irony")));
        assert!(!out.extra.contains_key("response"));
    }

    #[test]
    fn plain_text_only_when_it_cannot_leak_json() {
        assert_eq!(
            plain_text_response("  Un roast sans JSON.  ")
                .unwrap()
                .response,
            "Un roast sans JSON."
        );
        assert!(plain_text_response(r#"{"response": "cassé"#).is_none());
        assert!(plain_text_response(r#""response": "cassé""#).is_none());
        assert!(plain_text_response("   ").is_none());
        assert!(plain_text_response(&"a".repeat(PLAIN_TEXT_MAX + 1)).is_none());
    }
}
