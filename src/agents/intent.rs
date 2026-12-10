//! What an agent is asked to do: the preamble (the magic word swaps it for
//! the easter-egg one) and the instruction that opens the user message.
//! Shared by every agent so the easter-egg branching lives in one place.

use crate::agents::llm::{LlmService, excerpt};
use crate::agents::preambles::{select_preamble, trigger_active};

pub struct Intent {
    pub preamble: String,
    pub easter_egg: bool,
    instruction: String,
    /// Extra lines for normal mode only (reply hint, past topics), with a
    /// label for the logs.
    notes: Vec<(&'static str, String)>,
}

impl Intent {
    /// `trigger` is the text checked for the magic word. In easter-egg mode
    /// the preamble is the easter-egg one, and `easter_egg_instruction`
    /// replaces `instruction` when given.
    pub fn new(
        llm: &LlmService,
        preamble: &str,
        trigger: Option<&str>,
        instruction: impl Into<String>,
        easter_egg_instruction: Option<&str>,
    ) -> Self {
        let easter_egg = trigger_active(trigger, llm.magic_word());
        let instruction = match easter_egg_instruction {
            Some(text) if easter_egg => text.to_string(),
            _ => instruction.into(),
        };
        Self {
            preamble: select_preamble(preamble, trigger, llm.magic_word()),
            easter_egg,
            instruction,
            notes: Vec::new(),
        }
    }

    /// Adds a line to the instruction, in normal mode only: hints that name
    /// a target to roast never reach the easter egg.
    pub fn with_note(mut self, label: &'static str, note: Option<String>) -> Self {
        if let Some(note) = note
            && !self.easter_egg
        {
            self.notes.push((label, note));
        }
        self
    }

    /// The instruction followed by its notes.
    pub fn text(&self) -> String {
        std::iter::once(self.instruction.as_str())
            .chain(self.notes.iter().map(|(_, note)| note.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn log(&self) {
        tracing::info!(
            easter_egg = self.easter_egg,
            instruction = ?excerpt(&self.instruction, 500),
            "intent"
        );
        for (label, note) in &self.notes {
            tracing::info!(note = ?note, "intent {label}");
        }
        tracing::debug!(preamble = %self.preamble, "system prompt");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn llm() -> LlmService {
        LlmService::new(&Config {
            discord_token: String::new(),
            openai_api_key: String::new(),
            openai_base_url: String::new(),
            model_name: "model".into(),
            coach_model_name: None,
            coach_auto_threshold: 5,
            model_providers: vec![],
            reasoning_effort: None,
            status_message: String::new(),
            memory_db_path: "memory.db".into(),
            database_url: None,
            magic_word: "sesame".into(),
        })
    }

    #[test]
    fn normal_mode_keeps_the_instruction_and_its_notes() {
        let intent = Intent::new(&llm(), "BASE", Some("roast him"), "roast", Some("be nice"))
            .with_note("reply_hint", Some("target #2".into()))
            .with_note("none", None);
        assert!(!intent.easter_egg);
        assert_eq!(intent.preamble, "BASE");
        assert_eq!(intent.text(), "roast\ntarget #2");
    }

    #[test]
    fn easter_egg_swaps_the_instruction_and_drops_notes() {
        let intent = Intent::new(
            &llm(),
            "BASE",
            Some("SESAME please"),
            "roast",
            Some("be nice"),
        )
        .with_note("reply_hint", Some("target #2".into()));
        assert!(intent.easter_egg);
        assert_ne!(intent.preamble, "BASE");
        assert_eq!(intent.text(), "be nice");
        let kept = Intent::new(&llm(), "BASE", Some("sesame"), "verify", None);
        assert_eq!(kept.text(), "verify");
    }
}
