//! What the comparison of two states of the project shows: which states there are to choose from, and the changes as the
//! rows of a table.

use gpui::SharedString;
use zap_protocol::compare::{
    ChangeDetail, ChangeInfo, ChangeNature, ChangeSubject, DiffKind, DiffReport, Marks, RevisionInfo,
};

use crate::kit::Cell;
use crate::theme::{Appearance, Rgba};

/// How many letters of a commit's id are shown.
const ID: usize = 8;
/// How many letters of its message fit into the choice.
const SUMMARY: usize = 48;

/// Which changes the table lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Parts,
    Nets,
    Bom,
    /// Where things are: places, copper, the board itself.
    Layout,
}

impl Filter {
    pub const ALL: [Filter; 5] = [
        Filter::All,
        Filter::Parts,
        Filter::Nets,
        Filter::Bom,
        Filter::Layout,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Filter::All => "diff-all",
            Filter::Parts => "diff-parts",
            Filter::Nets => "diff-nets",
            Filter::Bom => "diff-bom",
            Filter::Layout => "diff-layout",
        }
    }

    pub fn title(self) -> SharedString {
        match self {
            Filter::All => t!("diff-all"),
            Filter::Parts => t!("diff-parts"),
            Filter::Nets => t!("diff-nets"),
            Filter::Bom => t!("diff-bom"),
            Filter::Layout => t!("diff-layout"),
        }
    }

    fn takes(self, subject: ChangeSubject) -> bool {
        match self {
            Filter::All => true,
            Filter::Parts => subject == ChangeSubject::Part,
            Filter::Nets => subject == ChangeSubject::Net,
            Filter::Bom => subject == ChangeSubject::Bom,
            Filter::Layout => matches!(
                subject,
                ChangeSubject::Board
                    | ChangeSubject::Placement
                    | ChangeSubject::Copper
                    | ChangeSubject::Symbol
            ),
        }
    }
}

/// What the table lists of a comparison.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub filter: Filter,
    /// Also what only a tool did anew.
    pub solved: bool,
    /// Only what is on this copper layer.
    pub layer: Option<String>,
}

impl Listed {
    fn takes(&self, change: &ChangeInfo) -> bool {
        self.filter.takes(change.subject)
            && (self.solved || change.nature != ChangeNature::Solved)
            && self
                .layer
                .as_ref()
                .is_none_or(|layer| change.layers.contains(layer))
    }

    /// The changes to list, by their place in the report.
    pub fn of(&self, report: &DiffReport) -> Vec<usize> {
        let taken = report.changes.iter().enumerate().filter(|(_, c)| self.takes(c));
        taken.map(|(at, _)| at).collect()
    }
}

/// How many changes only a tool made.
pub fn solved(report: &DiffReport) -> usize {
    let changes = report.changes.iter();
    changes.filter(|c| c.nature == ChangeNature::Solved).count()
}

/// The states to choose from, by revision (none: the texts as they are now). What is `chosen` is among them, also when it
/// is no commit of the list.
pub fn states(commits: &[RevisionInfo], chosen: [Option<&str>; 2]) -> Vec<(Option<String>, SharedString)> {
    let mut out = vec![
        (None, t!("diff-now")),
        (Some("HEAD".to_owned()), t!("diff-last-commit")),
    ];
    let is_listed = |name: &str| name == "HEAD" || commits.iter().any(|c| c.id == name);
    for name in chosen.into_iter().flatten().filter(|name| !is_listed(name)) {
        if !out.iter().any(|(own, _)| own.as_deref() == Some(name)) {
            out.push((Some(name.to_owned()), name.to_owned().into()));
        }
    }
    out.extend(commits.iter().map(|c| (Some(c.id.clone()), commit(c))));
    out
}

/// `2026-12-01 1a2b3c4d Swap the sensor`.
fn commit(commit: &RevisionInfo) -> SharedString {
    let id = commit.id.get(..ID).unwrap_or(&commit.id);
    let mut summary: String = commit.summary.chars().take(SUMMARY).collect();
    if summary.len() < commit.summary.len() {
        summary.push('…');
    }
    format!("{} {id} {summary}", commit.date).into()
}

/// The colour of a change, that of its marks in the pictures.
pub fn color(change: &ChangeInfo, appearance: Appearance) -> Option<Rgba> {
    let marks = marks(appearance);
    Some(shown(match (change.kind, change.nature) {
        (_, ChangeNature::Naming) => return None,
        (_, ChangeNature::Solved) => marks.solved,
        (DiffKind::Added | DiffKind::Moved, _) => marks.added,
        (DiffKind::Removed, _) => marks.removed,
        (DiffKind::Changed, _) => marks.changed,
    }))
}

fn marks(appearance: Appearance) -> Marks {
    match appearance {
        Appearance::Light => Marks::SHEET,
        Appearance::Dark => Marks::BOARD,
    }
}

fn shown(color: zap_base::color::Rgba) -> Rgba {
    Rgba {
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
}

/// What the colours of the pictures mean.
pub fn legend(appearance: Appearance) -> [(SharedString, Rgba); 4] {
    let marks = marks(appearance);
    [
        (t!("diff-added"), shown(marks.added)),
        (t!("diff-removed"), shown(marks.removed)),
        (t!("diff-changed"), shown(marks.changed)),
        (t!("diff-solved"), shown(marks.solved)),
    ]
}

fn kind(change: &ChangeInfo) -> SharedString {
    match (change.kind, change.nature) {
        (_, ChangeNature::Solved) => t!("diff-solved"),
        (_, ChangeNature::Naming) => t!("diff-renamed"),
        (DiffKind::Added, _) => t!("diff-added"),
        (DiffKind::Removed, _) => t!("diff-removed"),
        (DiffKind::Moved, _) => t!("diff-moved"),
        (DiffKind::Changed, ChangeNature::Supply) => t!("diff-supply"),
        (DiffKind::Changed, _) => t!("diff-changed"),
    }
}

fn subject(subject: ChangeSubject) -> SharedString {
    match subject {
        ChangeSubject::Part => t!("diff-part"),
        ChangeSubject::Net => t!("diff-net"),
        ChangeSubject::Bom => t!("diff-bom"),
        ChangeSubject::Board => t!("diff-board"),
        ChangeSubject::Placement => t!("diff-placement"),
        ChangeSubject::Copper => t!("diff-copper"),
        ChangeSubject::Symbol => t!("diff-symbol"),
    }
}

fn name(change: &ChangeInfo) -> String {
    let name = match (&change.was, &change.is) {
        (Some(was), Some(is)) if was != is => format!("{was} → {is}"),
        _ => change.name().to_owned(),
    };
    match &change.designator {
        Some(designator) => format!("{name} ({designator})"),
        None => name,
    }
}

/// The property a detail is about; one that is none of the comparison's words is a parameter of the design.
fn what(word: &str) -> SharedString {
    match word {
        "component" => t!("diff-what-component"),
        "parts" => t!("diff-what-parts"),
        "fitted" => t!("diff-what-fitted"),
        "footprint" => t!("diff-what-footprint"),
        "part" => t!("diff-what-part"),
        "order_number" => t!("diff-what-order-number"),
        "unit_price" => t!("diff-what-unit-price"),
        "quantity" => t!("diff-what-quantity"),
        "designator" => t!("diff-what-designator"),
        "path" => t!("diff-what-path"),
        "pins" => t!("diff-what-pins"),
        "pins_joined" => t!("diff-what-pins-joined"),
        "pins_left" => t!("diff-what-pins-left"),
        "name" => t!("diff-what-name"),
        "parts_added" => t!("diff-what-parts-added"),
        "parts_removed" => t!("diff-what-parts-removed"),
        "outline" => t!("diff-what-outline"),
        "layers" => t!("diff-what-layers"),
        "position" => t!("diff-what-position"),
        "rotation" => t!("diff-what-rotation"),
        "side" => t!("diff-what-side"),
        "mirror" => t!("diff-what-mirror"),
        parameter => parameter.to_owned().into(),
    }
}

fn detail(detail: &ChangeDetail) -> Option<String> {
    let text = match (&detail.was, &detail.is) {
        (Some(was), Some(is)) => format!("{was} → {is}"),
        (Some(one), None) | (None, Some(one)) => one.clone(),
        (None, None) => return None,
    };
    Some(format!("{}: {text}", what(&detail.what)))
}

/// The row of a change: how it changed, what it is, its name, what is different, and the copper layers it is on.
pub fn row(change: &ChangeInfo, appearance: Appearance) -> Vec<Cell> {
    let details: Vec<String> = change.details.iter().filter_map(detail).collect();
    vec![
        Cell::text(kind(change)).tinted(color(change, appearance)),
        Cell::text(subject(change.subject)),
        Cell::text(name(change)),
        Cell::text(details.join("; ")),
        Cell::text(change.layers.join(", ")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(subject: ChangeSubject, kind: DiffKind, nature: ChangeNature) -> ChangeInfo {
        ChangeInfo {
            subject,
            kind,
            nature,
            was: Some("r1".to_owned()),
            is: Some("r1".to_owned()),
            designator: Some("R1".to_owned()),
            layers: Vec::new(),
            details: Vec::new(),
            places: Vec::new(),
        }
    }

    fn report() -> DiffReport {
        let mut copper = change(ChangeSubject::Copper, DiffKind::Changed, ChangeNature::Layout);
        copper.layers = vec!["F.Cu".to_owned()];
        DiffReport {
            changes: vec![
                change(ChangeSubject::Part, DiffKind::Changed, ChangeNature::Electrical),
                change(ChangeSubject::Bom, DiffKind::Changed, ChangeNature::Supply),
                copper,
                change(ChangeSubject::Placement, DiffKind::Moved, ChangeNature::Solved),
            ],
            ..DiffReport::default()
        }
    }

    #[test]
    fn what_a_tool_did_anew_is_listed_only_when_asked_for() {
        let report = report();
        let mut listed = Listed::default();
        assert_eq!(listed.of(&report), [0, 1, 2]);
        assert_eq!(solved(&report), 1);
        listed.solved = true;
        assert_eq!(listed.of(&report), [0, 1, 2, 3]);
        listed.filter = Filter::Layout;
        assert_eq!(listed.of(&report), [2, 3]);
        listed.layer = Some("F.Cu".to_owned());
        assert_eq!(listed.of(&report), [2]);
    }

    #[test]
    fn a_row_says_what_was_and_what_is() {
        let mut change = change(ChangeSubject::Part, DiffKind::Changed, ChangeNature::Electrical);
        let one = |what: &str, was: &str, is: &str| ChangeDetail {
            what: what.to_owned(),
            was: Some(was.to_owned()),
            is: Some(is.to_owned()),
        };
        change.details = vec![one("value", "1kΩ", "2.2kΩ"), one("order_number", "A", "B")];
        let texts: Vec<String> = row(&change, Appearance::Dark)
            .iter()
            .map(|c| c.text.to_string())
            .collect();
        assert_eq!(
            texts,
            [
                "changed",
                "Part",
                "r1 (R1)",
                "value: 1kΩ → 2.2kΩ; order number: A → B",
                ""
            ]
        );
    }

    #[test]
    fn a_tag_that_is_chosen_is_among_the_states() {
        let commits = [RevisionInfo {
            id: "0123456789abcdef".to_owned(),
            date: "2026-12-01".to_owned(),
            summary: "Swap the sensor".to_owned(),
        }];
        let states = states(&commits, [Some("v1"), Some("0123456789abcdef")]);
        let names: Vec<Option<&str>> = states.iter().map(|(name, _)| name.as_deref()).collect();
        assert_eq!(names, [None, Some("HEAD"), Some("v1"), Some("0123456789abcdef")]);
        assert_eq!(states[3].1, "2026-12-01 01234567 Swap the sensor");
    }
}
