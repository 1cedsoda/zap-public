//! What a look into the PDF said about a disagreement in dev (`data/eval/judgements.toml`). A wrong
//! label is taken out with its reason; the sampled verdicts together estimate how many silver labels
//! are wrong.

use crate::label::Silver;
use crate::props::{PACKAGE, PITCH};
use crate::values::Stated;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The datasheet contradicts the library.
    LabelWrong,
    /// This document does not state it: it is about another part or package, or draws the leads
    /// without numbers.
    LabelNotOfDocument,
    /// Library and extraction say the same in words the comparison does not equate.
    Spelling,
    /// The label is right.
    ExtractorWrong,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Judgement {
    pub id: String,
    /// `pins`, `package`, `pitch` or `all`; for a distributor's value its property id.
    pub metric: String,
    pub verdict: Verdict,
    /// The pins it is about; all when left out.
    #[serde(default)]
    pub pins: Vec<String>,
    pub reason: String,
    /// Drawn at random (`zs-eval misses --sample`), so it counts for the estimate. Judgements on
    /// documents picked for another reason do not.
    #[serde(default)]
    pub sampled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Judgements {
    #[serde(default)]
    pub judgement: Vec<Judgement>,
}

/// Of the sampled disagreements of a metric, how many are the label's fault.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Sampled {
    pub judged: usize,
    pub label_wrong: usize,
    pub spelling: usize,
    /// Right or not, this document does not say it.
    pub not_stated: usize,
}

/// Answers that name a pin as the datasheet does where the label has another word
/// (`data/eval/functional.toml`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Functional {
    #[serde(default)]
    pub same: Vec<Same>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seen {
    /// Drawn at random and compared with the page.
    Pdf,
    /// Compared with the text of the sheet.
    Text,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Same {
    pub id: String,
    pub seen: Seen,
    /// Pin number to the name the answer has.
    pub names: BTreeMap<String, String>,
    /// Pads the label numbers and the sheet does not.
    #[serde(default)]
    pub absent: Vec<String>,
}

impl Functional {
    pub fn load(path: &Path) -> Result<Functional, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The label with the answer's words as further names of its pins.
    pub fn widen(&self, s: &Silver) -> Silver {
        let mut s = s.clone();
        for same in self.same.iter().filter(|f| f.id == s.id) {
            s.pins.retain(|p| !same.absent.contains(&p[0]));
            for pin in &mut s.pins {
                pin.extend(same.names.get(&pin[0]).cloned());
            }
        }
        s
    }
}
impl Judgements {
    pub fn load(path: &Path) -> Result<Judgements, String> {
        if !path.is_file() {
            return Ok(Judgements::default());
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The labels left after taking out the wrong ones; `None` when nothing is left. Spelling
    /// disagreements stay in: they are the comparison's fault and are reported, not hidden.
    pub fn apply(&self, s: &Silver) -> Option<Silver> {
        let mut s = s.clone();
        for j in self.judgement.iter().filter(|j| j.id == s.id) {
            if !matches!(j.verdict, Verdict::LabelWrong | Verdict::LabelNotOfDocument) {
                continue;
            }
            let all = j.metric == "all";
            if all || j.metric == "pins" {
                s.pins.retain(|p| !j.pins.is_empty() && !j.pins.contains(&p[0]));
            }
            if all || j.metric == PACKAGE {
                s.package = None;
            }
            if all || j.metric == PITCH {
                s.pitch = None;
            }
        }
        (!s.pins.is_empty() || s.package.is_some() || s.pitch.is_some()).then_some(s)
    }

    /// A distributor's values without those the datasheet contradicts; the metric is the property id.
    pub fn apply_values(&self, id: &str, s: &Stated) -> Stated {
        let mut s = s.clone();
        s.values.retain(|(p, _, _)| {
            !self.judgement.iter().any(|j| {
                j.id == id
                    && &j.metric == p
                    && matches!(j.verdict, Verdict::LabelWrong | Verdict::LabelNotOfDocument)
            })
        });
        s
    }
    pub fn sampled(&self) -> BTreeMap<String, Sampled> {
        let mut out: BTreeMap<String, Sampled> = BTreeMap::new();
        for j in self.judgement.iter().filter(|j| j.sampled) {
            let e = out
                .entry(if j.id.starts_with("jlcpcb:") {
                    "values".to_owned()
                } else {
                    j.metric.clone()
                })
                .or_default();
            e.judged += 1;
            match j.verdict {
                Verdict::LabelWrong => e.label_wrong += 1,
                Verdict::LabelNotOfDocument => e.not_stated += 1,
                Verdict::Spelling => e.spelling += 1,
                Verdict::ExtractorWrong => {}
            }
        }
        out
    }

    /// Judgements about parts that are not in dev: a held-out label must not be touched.
    pub fn outside(&self, dev: impl Fn(&str) -> bool) -> Vec<String> {
        self.judgement
            .iter()
            .filter(|j| !dev(&j.id))
            .map(|j| j.id.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_labels_go_and_spellings_stay() {
        let j: Judgements = toml::from_str(
            r#"
            [[judgement]]
            id = "a"
            metric = "pins"
            pins = ["2"]
            verdict = "label_wrong"
            reason = "swapped"
            sampled = true
            [[judgement]]
            id = "a"
            metric = "package"
            verdict = "spelling"
            reason = "x"
            sampled = true
            [[judgement]]
            id = "a"
            metric = "pitch"
            verdict = "label_not_of_document"
            reason = "y"
            "#,
        )
        .unwrap();
        let pin = |n: &str| vec![n.to_owned(), "X".to_owned()];
        let s = Silver {
            id: "a".into(),
            manufacturer: "m".into(),
            mpn: "P".into(),
            package: Some("SOIC-8".into()),
            terminals: 8,
            pitch: Some(1.27),
            pins: vec![pin("1"), pin("2")],
        };
        let left = j.apply(&s).unwrap();
        assert_eq!(left.pins, vec![pin("1")]);
        assert_eq!((left.package.is_some(), left.pitch), (true, None));
        let n = j.sampled();
        assert_eq!((n["pins"].label_wrong, n["package"].spelling), (1, 1));
        assert!(!n.contains_key("pitch"));
        assert_eq!(j.outside(|id| id != "a").len(), 3);
    }
}
