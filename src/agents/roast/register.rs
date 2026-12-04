//! The humour register of a channel roast, drawn at random for each roast.
//!
//! Left alone, the model writes every roast in the same register. The
//! harness draws one and suggests it; the model drops it when it does not
//! fit the situation.

use std::sync::atomic::{AtomicU64, Ordering};

/// A way to land the punchline.
pub struct Register {
    pub name: &'static str,
    pub description: &'static str,
}

pub const REGISTERS: &[Register] = &[
    Register {
        name: "dev",
        description: "dev culture (mise en prod le vendredi, git push --force, dette technique, code review, ESN, stagiaire, soutenance) in normal spoken French; the technical mechanism MUST genuinely match what happened, never random jargon",
    },
    Register {
        name: "format",
        description: "a crisp micro-parody of a real-world format: commit message, patch note, postmortem, LinkedIn post, 1-star Google review, payslip or SNCF alert; stay inside the format, under 40 words",
    },
    Register {
        name: "absurd",
        description: "absurd escalation: take ONE real detail from the chat and push its consequence one step into the absurd, with a clear cause-and-effect chain, not random nonsense",
    },
    Register {
        name: "fake_praise",
        description: "fake praise: congratulate the target with dead-serious enthusiasm for a terrible choice or take; stay in character, never add \"mais en vrai c'est nul\"",
    },
    Register {
        name: "deadpan",
        description: "deadpan: one short, cold, understated sentence (12 to 25 words), no exclamation mark, no buildup, no second sentence",
    },
    Register {
        name: "flip",
        description: "ironic flip: turn the premise on its head: the brag proves the opposite, the excuse incriminates them, or the requester is the real joke",
    },
];

static DRAWS: AtomicU64 = AtomicU64::new(0);

/// Draws a register: pseudo-random from the clock, so two roasts in a row
/// rarely share one.
pub fn draw() -> &'static Register {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or_default();
    let draw = DRAWS.fetch_add(1, Ordering::Relaxed);
    let index = (nanos / 1000 + draw * 7) % REGISTERS.len() as u64;
    &REGISTERS[index as usize]
}

/// The note added to the instruction.
pub fn note(register: &Register) -> String {
    format!(
        "Humour register for this roast: {}. Commit to it, unless the friend asked for a specific format or you must own a mistake.",
        register.description
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_vary_and_stay_in_range() {
        let names: std::collections::HashSet<_> = (0..60).map(|_| draw().name).collect();
        assert!(names.len() > 1);
    }

    #[test]
    fn note_names_the_register() {
        assert!(note(&REGISTERS[0]).contains("git push --force"));
    }
}
