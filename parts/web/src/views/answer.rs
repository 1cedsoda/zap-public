use serde::Serialize;
use zs_derive::{Answer, Reason};
use zs_engine::view::{JobView, MentionView};

/// The answer to "make this model", in words a user can act on.
#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModelAnswer {
    Ready { simplified: Vec<String> },
    Working { step: String },
    Impossible { explanation: Explanation },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Explanation {
    pub summary: String,
    /// Whether a datasheet could change the answer.
    pub datasheet_helps: bool,
    /// Whether pins wait on the page for a person to confirm them.
    pub pins_to_confirm: bool,
    /// Each way that was tried, without rule names.
    pub tried: Vec<String>,
}

impl ModelAnswer {
    /// `proposed`: pins read from the datasheet wait for a person.
    pub fn new(kind: &str, answer: Answer, proposed: bool) -> ModelAnswer {
        match answer {
            Answer::Ready { .. } => ModelAnswer::Ready { simplified: vec![] },
            Answer::Degraded { losses, .. } => ModelAnswer::Ready { simplified: losses },
            Answer::Pending { route, .. } => ModelAnswer::Working {
                step: step(&route).to_owned(),
            },
            Answer::Impossible { reasons } => ModelAnswer::Impossible {
                explanation: explain(kind, &reasons, proposed),
            },
        }
    }

    /// Nothing is made for a number that only a datasheet names.
    pub fn mentioned(mention: &MentionView) -> ModelAnswer {
        ModelAnswer::Impossible {
            explanation: Explanation {
                summary: format!("{}.", mention.answer()),
                datasheet_helps: false,
                pins_to_confirm: false,
                tried: vec![],
            },
        }
    }
}

/// What a finished job did.
pub fn done(job: &JobView) -> String {
    let step = step(&job.rule);
    if job.status == "done" {
        step.to_owned()
    } else {
        format!("{step}: did not work")
    }
}

fn step(rule: &str) -> &'static str {
    match rule.split('@').next().unwrap_or_default() {
        "fetch.document" => "Fetching the datasheet",
        "extract.pages" => "Reading the pages of the datasheet",
        "extract.datasheet" => "Looking for the pin table and the package",
        "fetch.model3d" => "Fetching the 3D model",
        _ => "Working on it",
    }
}

pub fn explain(kind: &str, reasons: &[Reason], proposed: bool) -> Explanation {
    let why = |code: &str| reasons.iter().find(|reason| reason.code == code);
    let says = |code: &str| why(code).is_some();
    let (summary, datasheet_helps) = match kind {
        _ if says("licence") => (
            "A model exists, but its licence does not allow showing it here.".to_owned(),
            false,
        ),
        "symbol" if proposed => (
            "Pins were read from the datasheet, but not surely enough to draw a symbol from them. Compare them with the datasheet first.".to_owned(),
            false,
        ),
        // The answer still names the proposal after somebody has rejected it.
        "symbol" if says("pin_table_proposed") => (
            "No library has a symbol for this part, and the pins read from its datasheet were rejected.".to_owned(),
            true,
        ),
        "symbol" if says("no_datasheet") => (
            "No library has a symbol for this part, and there is no datasheet to read the pins from.".to_owned(),
            true,
        ),
        "symbol" if says("download_failed") => (
            "No library has a symbol for this part, and its datasheet could not be downloaded.".to_owned(),
            true,
        ),
        "symbol" if says("no_pin_table") => (
            "No library has a symbol for this part, and no pin table could be read from its datasheet.".to_owned(),
            true,
        ),
        "symbol" => ("No library has a symbol for this part.".to_owned(), true),
        "footprint" | "body" => {
            let missing = if kind == "body" { "3D model" } else { "footprint" };
            if says("no_package") {
                (
                    format!("No source says which package this part has, so its {missing} cannot be made."),
                    true,
                )
            } else if says("package_open") {
                (
                    format!("The package name fits several bodies of different size, and no source says which one this part has. A {missing} would be a guess."),
                    true,
                )
            } else if says("no_dimensions") {
                (
                    format!("The package is known by name, but not its dimensions, and no library has a {missing} for it."),
                    true,
                )
            } else if says("no_generator") {
                (
                    format!("No library has a {missing} for this package, and it cannot be calculated yet."),
                    false,
                )
            } else {
                (format!("No library has a {missing} for this part."), true)
            }
        }
        _ => (
            "This cannot be made from what is known about the part.".to_owned(),
            true,
        ),
    };
    let mut tried: Vec<String> = Vec::new();
    for reason in reasons
        .iter()
        .filter(|reason| proposed || reason.code != "pin_table_proposed")
    {
        let text = without_rule(&reason.detail);
        if !tried.contains(&text) {
            tried.push(text);
        }
    }
    Explanation {
        summary,
        datasheet_helps,
        pins_to_confirm: kind == "symbol" && proposed,
        tried,
    }
}

/// `generate.symbol@6: no datasheet` without the rule in front, starting with a capital.
fn without_rule(reason: &str) -> String {
    let mut text = reason.trim();
    while let Some((rule, rest)) = text.split_once(": ") {
        let names_a_goal = rule.starts_with("needs ") && rule.contains('/');
        if !names_a_goal && (!rule.contains('@') || rule.contains(' ')) {
            break;
        }
        text = rest;
    }
    let mut letters = text.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_derive::Why;

    #[test]
    fn an_impossible_answer_names_what_is_missing_and_no_rules() {
        let reasons = [
            Reason::new("generate.symbol.standard@6", "category Crystals has no standard symbol"),
            Reason::new(
                "import.kicad.symbol@1",
                Why::new("no_library", "no linked KiCad symbol"),
            ),
            Reason::new(
                "generate.symbol@6",
                Why::new(
                    "no_pin_table",
                    "needs part_1/pin_table: extract.datasheet@9: no pin table found",
                ),
            ),
        ];

        let explanation = explain("symbol", &reasons, false);

        assert!(explanation.summary.contains("no pin table could be read"));
        assert!(explanation.datasheet_helps);
        assert!(explanation.tried.iter().all(|reason| !reason.contains('@')));
        assert_eq!(explanation.tried[1], "No linked KiCad symbol");
        assert_eq!(explanation.tried[2], "No pin table found");
    }

    #[test]
    fn a_package_that_is_open_is_told_from_one_nobody_knows() {
        let summary = |code: &str| explain("footprint", &[Reason::new("", Why::new(code, "x"))], false).summary;

        assert!(summary("package_open").contains("several bodies"));
        assert!(summary("no_dimensions").contains("known by name"));
        assert!(summary("no_package").contains("No source says"));
    }

    #[test]
    fn proposed_pins_ask_for_a_person_until_they_are_rejected() {
        let reasons = [Reason::new(
            "",
            Why::new("pin_table_proposed", "proposal, not verified"),
        )];

        let waiting = explain("symbol", &reasons, true);
        assert!(waiting.pins_to_confirm && !waiting.datasheet_helps);

        let rejected = explain("symbol", &reasons, false);
        assert!(!rejected.pins_to_confirm && rejected.datasheet_helps);
        assert!(rejected.tried.is_empty());
    }
}
