//! How sure an answer is, from facts about it that can be checked: a logistic model over a handful of them.
//! `data/extract/confidence.toml` holds the weights, `zs-eval calibrate` fits them on the dev set. An answer
//! below its threshold is a proposal for review.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The answers that are judged.
pub const PINS: &str = "pins";
pub const PACKAGE: &str = "package";
pub const PITCH: &str = "pitch";

/// The checked facts of one answer, each between 0 and 1.
pub type Facts = BTreeMap<String, f32>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Judged {
    /// The share of answers like this one that are right.
    pub confidence: f32,
    pub facts: Facts,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// Below it an answer is a proposal.
    pub threshold: f32,
    pub bias: f64,
    /// By fact; what each is worth in log odds.
    pub weights: BTreeMap<String, f64>,
}

impl Model {
    pub fn judge(&self, facts: Facts) -> Judged {
        let z = self.bias
            + facts
                .iter()
                .map(|(k, x)| self.weights.get(k).copied().unwrap_or(0.0) * f64::from(*x))
                .sum::<f64>();
        Judged {
            confidence: (1.0 / (1.0 + (-z).exp())) as f32,
            facts,
        }
    }
}

pub type Models = BTreeMap<String, Model>;

pub fn models() -> &'static Models {
    static MODELS: OnceLock<Models> = OnceLock::new();
    MODELS.get_or_init(|| {
        toml::from_str(include_str!("../../../../parts/data/extract/confidence.toml"))
            .expect("data/extract/confidence.toml is valid")
    })
}

/// The pins with their judgement.
pub(crate) fn with_pins(
    pins: Vec<crate::PinRow>,
    facts: impl FnOnce(&[crate::PinRow]) -> Facts,
) -> crate::Extraction {
    let mut out = crate::Extraction::default();
    if !pins.is_empty() {
        let j = judge(PINS, facts(&pins));
        out.judged.insert(PINS.to_owned(), j);
    }
    out.pins = pins;
    out
}
/// Without a model for it an answer is worth a coin toss.
pub fn judge(answer: &str, facts: Facts) -> Judged {
    match models().get(answer) {
        Some(m) => m.judge(facts),
        None => Judged {
            confidence: 0.5,
            facts,
        },
    }
}

pub fn threshold(answer: &str) -> f32 {
    models().get(answer).map_or(1.0, |m| m.threshold)
}

impl Judged {
    /// The judgement of somebody who knows: a person's reading, a test's.
    pub fn certain() -> Judged {
        Judged {
            confidence: 1.0,
            facts: Facts::new(),
        }
    }

    /// Whether the answer may stand without review.
    pub fn stands(&self, answer: &str) -> bool {
        self.confidence >= threshold(answer)
    }

    /// The facts that speak against the answer the most, in words, for the reviewer.
    pub fn doubts(&self, answer: &str) -> Vec<&'static str> {
        let Some(m) = models().get(answer) else {
            return Vec::new();
        };
        let mut against: Vec<(f64, &'static str)> = self
            .facts
            .iter()
            .filter_map(|(k, x)| {
                let w = m.weights.get(k).copied().unwrap_or(0.0);
                let (missing, present) = in_words(k)?;
                // A fact that would have helped and is absent, or one that hurts and is there.
                if w > 0.0 && *x < 0.5 {
                    Some((w * f64::from(1.0 - x), missing))
                } else if w < 0.0 && *x > 0.2 {
                    Some((-w * f64::from(*x), present))
                } else {
                    None
                }
            })
            .filter(|(_, t)| !t.is_empty())
            .collect();
        against.sort_by(|a, b| b.0.total_cmp(&a.0));
        against.into_iter().take(3).map(|(_, t)| t).collect()
    }
}

/// What the absence and the presence of a fact mean.
fn in_words(fact: &str) -> Option<(&'static str, &'static str)> {
    Some(match fact {
        "complete" => ("the numbering has gaps", ""),
        "counted" => ("the part's pin count is not known", ""),
        "drawing" => ("no drawing confirms it", ""),
        "both" => ("table and drawing do not confirm each other", ""),
        "cut" => ("", "the table goes on past the pin count read from the sheet"),
        "rival" => ("", "another table or drawing says something else"),
        "columns" => ("", "the table has number columns for several packages"),
        "siblings" => ("", "the document names several packages with this pin count"),
        "wordy" => ("", "names of several words"),
        "supply" => ("no supply or ground among the pins", ""),
        "names" => ("names that do not look like pin names", ""),
        "ocr" => ("", "read from a picture"),
        _ => return None,
    })
}
