//! The humour register of a channel roast, drawn adaptively from past server
//! feedback (multi-armed bandit with exploration floor).
//!
//! Descriptions are written in natural French so English meta-words never leak
//! as awkward calques into the joke, and framed as a suggestion rather than a
//! rigid obligation.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::db::RegisterScore;

/// A way to land the punchline.
pub struct Register {
    pub name: &'static str,
    pub description: &'static str,
}

pub const REGISTERS: &[Register] = &[
    Register {
        name: "free",
        description: "angle libre : choisis simplement la vanne la plus naturelle et la plus drôle qui vient de la situation, sans te forcer à un format particulier",
    },
    Register {
        name: "dev",
        description: "culture dev (mise en prod le vendredi, git push --force, dette technique, code review, ESN, stagiaire, soutenance) en français parlé normal ; la mécanique technique doit vraiment coller à la situation, jamais du jargon gratuit",
    },
    Register {
        name: "format",
        description: "micro-parodie sèche d'un vrai format : message de commit, patch note, postmortem, post LinkedIn, avis Google 1 étoile, fiche de paie ou alerte SNCF ; reste dans le format, moins de 40 mots",
    },
    Register {
        name: "absurd",
        description: "conséquence absurde : pars d'UN détail réel de la discussion et pousse sa conséquence logique un cran trop loin, avec un lien de cause à effet limpide, jamais du random ni des méta-mots",
    },
    Register {
        name: "fake_praise",
        description: "faux compliment : félicite la cible avec un sérieux imperturbable pour un choix ou un avis catastrophique ; reste dans le rôle jusqu'au bout, sans jamais ajouter « mais en vrai c'est nul »",
    },
    Register {
        name: "deadpan",
        description: "pince-sans-rire : une seule phrase courte, froide et sèche (12 à 25 mots), sans point d'exclamation, sans mise en place, sans deuxième phrase",
    },
    Register {
        name: "flip",
        description: "retournement ironique : retourne le postulat contre lui-même — le flex prouve l'inverse, l'excuse incrimine, ou la personne qui demande le roast est la vraie blague",
    },
];

/// Minimum sampling weight so a struggling register still gets explored
/// occasionally (in case the prompt or model improved).
const MIN_WEIGHT: f64 = 0.15;
/// Laplace smoothing pseudo-count: avoids overreacting to 1 or 2 votes.
const PRIOR_COUNT: f64 = 3.0;

static DRAWS: AtomicU64 = AtomicU64::new(0);

/// Draws a register with uniform weights (used when no feedback exists yet).
#[allow(dead_code)]
pub fn draw() -> &'static Register {
    draw_weighted(&[])
}

/// Draws a register using softmax-weighted bandit sampling from historical
/// 👍/👎/😂 scores. Registers with positive average scores are picked more
/// often; poorly rated ones drop down to `MIN_WEIGHT`.
pub fn draw_weighted(scores: &[RegisterScore]) -> &'static Register {
    let weights = compute_weights(scores);
    let total: f64 = weights.iter().sum();
    let u = pseudo_random_unit();
    select_by_weight(&weights, u * total)
}

/// Compute sampling weights for every register in `REGISTERS`.
pub fn compute_weights(scores: &[RegisterScore]) -> Vec<f64> {
    let by_name: HashMap<&str, &RegisterScore> =
        scores.iter().map(|s| (s.register.as_str(), s)).collect();
    REGISTERS
        .iter()
        .map(|reg| match by_name.get(reg.name) {
            Some(s) => {
                let smoothed_avg = (s.total_score as f64) / (s.rated_count as f64 + PRIOR_COUNT);
                smoothed_avg.clamp(-2.0, 2.0).exp().max(MIN_WEIGHT)
            }
            None => 1.0,
        })
        .collect()
}

fn select_by_weight(weights: &[f64], mut target: f64) -> &'static Register {
    for (reg, &w) in REGISTERS.iter().zip(weights.iter()) {
        target -= w;
        if target <= 0.0 {
            return reg;
        }
    }
    REGISTERS.last().expect("REGISTERS is non-empty")
}

/// Pseudo-random float in `[0.0, 1.0)` derived from clock nanoseconds and an
/// atomic counter (no extra RNG crate required).
fn pseudo_random_unit() -> f64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or_default();
    let draw = DRAWS.fetch_add(1, Ordering::Relaxed);
    // SplitMix64 finalizer step for good bit dispersion across consecutive calls.
    let mut x = nanos
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(draw.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / ((1u64 << 53) as f64)
}

/// The note added to the instruction.
pub fn note(register: &Register) -> String {
    format!(
        "Piste de registre suggérée pour ce roast : {}. Suis-la si elle colle naturellement au sujet, mais abandonne-la sans hésiter si un autre angle frappe plus fort ou si un pote demande un format précis — ne reprends jamais les mots de cette consigne dans ta blague.",
        register.description
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_vary_and_stay_in_range() {
        let names: std::collections::HashSet<_> = (0..80).map(|_| draw().name).collect();
        assert!(names.len() > 1);
    }

    #[test]
    fn note_names_the_register() {
        let dev = REGISTERS.iter().find(|r| r.name == "dev").unwrap();
        assert!(note(dev).contains("git push --force"));
    }

    #[test]
    fn bandit_favors_positive_registers_and_keeps_exploration_floor() {
        let scores = vec![
            RegisterScore {
                register: "deadpan".into(),
                total_score: 12,
                rated_count: 4,
                positive_count: 4,
                negative_count: 0,
            },
            RegisterScore {
                register: "absurd".into(),
                total_score: -10,
                rated_count: 4,
                positive_count: 0,
                negative_count: 4,
            },
        ];
        let weights = compute_weights(&scores);
        let deadpan_idx = REGISTERS.iter().position(|r| r.name == "deadpan").unwrap();
        let absurd_idx = REGISTERS.iter().position(|r| r.name == "absurd").unwrap();
        assert!(weights[deadpan_idx] > weights[absurd_idx] * 5.0);
        assert!(weights[absurd_idx] >= MIN_WEIGHT);
    }
}
