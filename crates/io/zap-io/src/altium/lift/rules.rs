//! The design rules, classes and pairs of a board: the limits the target states, what holds for a pour, the lengths of
//! nets, and a note for everything that says more than Zap has a word for.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use zap_base::num::Nm;

use crate::altium::pcb::{BOTTOM, Board, Corner, Rule, TOP, layer_number};
use crate::altium::record::Units;
use crate::kicad::units::zap_mm;

#[cfg(test)]
mod tests;

/// What a scope is asked about.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Subject<'a> {
    pub net: Option<&'a str>,
    /// The name of the pour it is.
    pub pour: Option<&'a str>,
    pub layer: Option<u8>,
}

/// A query of a rule's scope, as `InNetClass('Power') And OnLayer('Top Layer')`: whether it holds for a subject, or
/// `None` where it asks something that is not known here.
struct Query<'q, 'b> {
    board: &'b Board,
    subject: Subject<'q>,
    rest: &'q str,
}

fn word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let end = text
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    text.split_at(end)
}

impl<'q> Query<'q, '_> {
    fn next_is(&mut self, wanted: &[&str]) -> bool {
        for w in wanted {
            let rest = self.rest.trim_start();
            let found = if w.chars().all(char::is_alphanumeric) {
                word(rest).0.eq_ignore_ascii_case(w)
            } else {
                rest.starts_with(w)
            };
            if found {
                self.rest = &rest[w.len()..];
                return true;
            }
        }
        false
    }

    fn any(&mut self) -> Option<Option<bool>> {
        let mut out = self.every()?;
        while self.next_is(&["or", "||"]) {
            let other = self.every()?;
            out = match (out, other) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            };
        }
        Some(out)
    }

    fn every(&mut self) -> Option<Option<bool>> {
        let mut out = self.one()?;
        while self.next_is(&["and", "&&"]) {
            let other = self.one()?;
            out = match (out, other) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            };
        }
        Some(out)
    }

    fn one(&mut self) -> Option<Option<bool>> {
        if self.next_is(&["not"]) {
            return Some(self.one()?.map(|b| !b));
        }
        if self.next_is(&["("]) {
            let out = self.any()?;
            return self.next_is(&[")"]).then_some(out);
        }
        let (name, rest) = word(self.rest);
        if name.is_empty() {
            return None;
        }
        self.rest = rest;
        let argument = if self.next_is(&["("]) {
            let rest = self.rest.trim_start().strip_prefix('\'')?;
            let (argument, rest) = rest.split_once('\'')?;
            self.rest = rest;
            if !self.next_is(&[")"]) {
                return None;
            }
            Some(argument)
        } else {
            None
        };
        Some(self.holds(&name.to_ascii_lowercase(), argument))
    }

    fn holds(&self, name: &str, argument: Option<&str>) -> Option<bool> {
        let same = |a: &str| argument.is_some_and(|b| a.eq_ignore_ascii_case(b));
        let of_pair = |pair: &(String, String, String)| {
            (self.subject.net)
                .is_some_and(|n| n.eq_ignore_ascii_case(&pair.1) || n.eq_ignore_ascii_case(&pair.2))
        };
        Some(match name {
            "all" => true,
            "innet" => self.subject.net.is_some_and(same),
            "innetclass" if same("All Nets") => self.subject.net.is_some(),
            "innetclass" => (self.board.classes.iter())
                .filter(|c| c.kind == 0 && same(&c.name))
                .any(|c| {
                    c.members
                        .iter()
                        .any(|m| self.subject.net.is_some_and(|n| n.eq_ignore_ascii_case(m)))
                }),
            "isdifferentialpair" | "inanydifferentialpair" => self.board.pairs.iter().any(of_pair),
            "indifferentialpair" => self.board.pairs.iter().any(|p| same(&p.0) && of_pair(p)),
            "indifferentialpairclass" => {
                let named = |p: &(String, String, String)| {
                    same("All Differential Pairs")
                        || (self.board.classes.iter())
                            .filter(|c| c.kind == 6 && same(&c.name))
                            .any(|c| c.members.contains(&p.0))
                };
                self.board.pairs.iter().any(|p| of_pair(p) && named(p))
            }
            "inpolygon" | "ispolygon" | "inpoly" | "ispoly" | "isregion" => self.subject.pour.is_some(),
            "innamedpolygon" => self.subject.pour.is_some_and(same),
            "isvia" | "ispad" | "istrack" | "isarc" | "isthruhole" => {
                return self.subject.pour.map(|_| false);
            }
            "onlayer" => {
                let named = |name: &str| {
                    layer_number(&name.replace(' ', "")).or_else(|| self.board.layer_named(name))
                };
                self.subject.layer? == named(argument?)?
            }
            _ => return None,
        })
    }
}

/// Whether a scope holds for a subject, `None` where that is not known.
pub(super) fn holds(board: &Board, scope: &str, subject: Subject<'_>) -> Option<bool> {
    let mut query = Query {
        board,
        subject,
        rest: scope,
    };
    let out = query.any().flatten();
    if query.rest.trim().is_empty() { out } else { None }
}

fn is_all(scope: &str) -> bool {
    let scope = scope.trim().trim_matches(['(', ')']);
    scope.is_empty() || scope.eq_ignore_ascii_case("all")
}

/// The enabled rules of a kind, the governing first.
fn of_kind<'b>(board: &'b Board, kind: &str) -> Vec<&'b Rule> {
    let mut rules: Vec<&Rule> = board
        .rules
        .iter()
        .filter(|r| r.enabled && r.kind == kind)
        .collect();
    rules.sort_by_key(|r| r.priority);
    rules
}

/// The nearest tenth of a micrometer: Altium's grid does not have the metric length that was meant.
pub(super) fn neat(length: Nm) -> Nm {
    Nm((length.0 + 50).div_euclid(100) * 100)
}

/// A limit that figures keep which stand at exactly this distance, but for the grid: the next lower micrometer.
fn limit(length: Nm) -> Nm {
    Nm(((length.0 - 15).div_euclid(1_000) * 1_000).max(1_000))
}

fn length(rule: &Rule, key: &str) -> Option<Nm> {
    rule.record.length(key).map(|l| neat(l.nm())).filter(|l| l.0 > 0)
}

/// The clearances between two kinds of figure that a rule has instead of its own: `ClearanceObj_Via-ClearanceObj_Poly:78740`.
fn between(rule: &Rule) -> Vec<(&str, Nm)> {
    let pairs = rule
        .record
        .text("OBJECTCLEARANCES")
        .split(';')
        .filter_map(|p| p.split_once(':'));
    let pairs = pairs.filter_map(|(pair, value)| Some((pair, neat(Units(value.trim().parse().ok()?).nm()))));
    pairs.filter(|(_, value)| value.0 > 0).collect()
}

/// The rule of a kind that governs a pour, by how it stands to anything else.
fn governing<'b>(board: &'b Board, kind: &str, pour: Subject<'_>) -> Option<&'b Rule> {
    let other = Subject {
        layer: pour.layer,
        ..Subject::default()
    };
    of_kind(board, kind).into_iter().find(|rule| {
        let [a, b] = &rule.scopes;
        let both = |a: &str, b: &str| {
            holds(board, a, pour) == Some(true) && (is_all(b) || holds(board, b, other) == Some(true))
        };
        both(a, b) || both(b, a)
    })
}

/// How a pour stands to what is around it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pour {
    pub clearance: Nm,
    /// (spoke, gap), or `None` where it covers the pads of its net.
    pub relief: Option<(Nm, Nm)>,
    /// It keeps off the pads of its net.
    pub apart: bool,
}

pub(super) fn pour(board: &Board, subject: Subject<'_>) -> Pour {
    let clearance = governing(board, "Clearance", subject).and_then(|r| {
        let to_track = between(r)
            .into_iter()
            .find(|(pair, _)| *pair == "ClearanceObj_Track-ClearanceObj_Poly");
        to_track.map(|(_, value)| value).or_else(|| length(r, "GAP"))
    });
    let connect = governing(board, "PolygonConnect", subject);
    // Newer rules say it apart for pads with a hole and pads on the surface, which are most of those on outer layers.
    let kind = if matches!(subject.layer, Some(TOP | BOTTOM)) {
        "SMDPAD"
    } else {
        "THPAD"
    };
    let of = |key: &str| {
        let own = format!("{kind}.{key}");
        if connect.is_some_and(|r| r.record.get(&own).is_some()) {
            own
        } else {
            key.to_owned()
        }
    };
    let style = connect.map_or("Relief", |r| r.record.text(&of("CONNECTSTYLE")));
    let value = |key| connect.and_then(|r| length(r, &of(key))).unwrap_or(Nm(254_000));
    Pour {
        clearance: clearance.unwrap_or(Nm(254_000)),
        relief: (style != "Direct").then(|| (value("RELIEFCONDUCTORWIDTH"), value("AIRGAPWIDTH"))),
        apart: matches!(style, "NoConnect" | "No Connect"),
    }
}

/// The rule about the distance of a pour from the copper of another net.
pub(super) fn beside<'b>(board: &'b Board, pour: Subject<'_>, net: &str) -> Option<&'b Rule> {
    let other = Subject {
        net: Some(net),
        pour: None,
        layer: pour.layer,
    };
    of_kind(board, "Clearance").into_iter().find(|rule| {
        let [a, b] = &rule.scopes;
        let both =
            |a: &str, b: &str| holds(board, a, pour) == Some(true) && holds(board, b, other) == Some(true);
        both(a, b) || both(b, a)
    })
}

/// How far a rule keeps a pour from a kind of figure: `Track`, `Via`, `SMDPad`.
pub(super) fn off(rule: &Rule, kind: &str) -> Option<Nm> {
    let pair = format!("ClearanceObj_{kind}-ClearanceObj_Poly");
    let own = between(rule).into_iter().find(|(name, _)| *name == pair);
    own.map(|(_, value)| value).or_else(|| length(rule, "GAP"))
}

/// How far pours stay from the edge of the board.
pub(super) fn edge(board: &Board) -> Option<Nm> {
    let rule = of_kind(board, "BoardOutlineClearance")
        .into_iter()
        .find(|r| is_all(&r.scopes[0]));
    rule.and_then(|r| length(r, "GAP"))
}

/// The solder mask or paste expansion for figures of copper that take the rule's.
pub(super) fn expansion(board: &Board, kind: &str) -> i64 {
    let rule = of_kind(board, kind).into_iter().find(|r| is_all(&r.scopes[0]));
    rule.and_then(|r| r.record.length("EXPANSION"))
        .unwrap_or_default()
        .0
}

#[derive(Clone, Debug, Default)]
pub(super) struct Lifted {
    /// The fields of the target.
    pub target: Vec<String>,
    pub classes: Vec<(String, Vec<String>)>,
    pub matched: Vec<(String, Vec<String>, Nm)>,
    pub longest: Vec<(String, Vec<String>, Nm)>,
    pub notes: Vec<String>,
}

/// The fields of a target that a rule over everything states, with the key of the rule. Where several rules of a kind
/// are over everything, the first governs. A field `min_..` is what no copper of the board goes below, so it is the least
/// that any rule allows.
const LIMITS: &[(&str, &str, &[&str])] = &[
    ("Width", "MINLIMIT", &["min_track"]),
    ("Width", "PREFEREDWIDTH", &["track"]),
    ("Clearance", "GAP", &["min_clearance", "clearance"]),
    ("HoleSize", "MINLIMIT", &["min_drill"]),
    (
        "MinimumAnnularRing",
        "MINIMUMRING",
        &["min_annular_ring", "min_via_annular_ring"],
    ),
    ("RoutingVias", "MINHOLEWIDTH", &["min_via_drill"]),
    ("RoutingVias", "HOLEWIDTH", &["via_drill"]),
    ("RoutingVias", "WIDTH", &["via_diameter"]),
    (
        "HoleToHoleClearance",
        "GAP",
        &["min_hole_to_hole", "min_via_hole_to_hole"],
    ),
    ("BoardOutlineClearance", "GAP", &["min_edge_clearance"]),
    ("SolderMaskExpansion", "EXPANSION", &["mask_expansion"]),
    (
        "MinimumSolderMaskSliver",
        "MINSOLDERMASKWIDTH",
        &["min_mask_sliver"],
    ),
    (
        "SilkToSolderMaskClearance",
        "MINSILKSCREENTOMASKGAP",
        &["min_silk_to_pad"],
    ),
];

/// The least that any rule allows for a field.
pub(super) fn least(board: &Board, field: &str) -> Option<Nm> {
    let mut values: Vec<Nm> = Vec::new();
    for rule in board.rules.iter().filter(|r| r.enabled) {
        for (_, key, _) in LIMITS
            .iter()
            .filter(|(kind, _, fields)| *kind == rule.kind && fields.contains(&field))
        {
            values.extend(length(rule, key));
        }
        if (rule.kind.as_str(), field) == ("Clearance", "min_clearance") {
            values.extend(between(rule).into_iter().map(|(_, value)| value));
        }
        let word = match (rule.kind.as_str(), field) {
            ("Width" | "DiffPairsRouting", "min_track") => "MINWIDTH",
            ("DiffPairsRouting", "min_clearance") => "MINGAP",
            _ => continue,
        };
        if word == "MINGAP" {
            values.extend(length(rule, "MINLIMIT"));
        }
        let copper = board.copper();
        let on_board =
            |key: &str| layer_of_key(key).is_some_and(|(layer, w)| w == word && copper.contains(&layer));
        values.extend(
            rule.record
                .iter()
                .filter(|(key, _)| on_board(key))
                .filter_map(|(key, _)| length(rule, key)),
        );
    }
    values.into_iter().min()
}

/// What a rule says besides its values: in every record, or for Altium alone.
const HOUSEKEEPING: &[&str] = &[
    "SELECTION",
    "LAYER",
    "LOCKED",
    "POLYGONOUTLINE",
    "USERROUTED",
    "KEEPOUT",
    "UNIONINDEX",
    "RULEKIND",
    "NETSCOPE",
    "LAYERKIND",
    "SCOPE1EXPRESSION",
    "SCOPE2EXPRESSION",
    "NAME",
    "ENABLED",
    "PRIORITY",
    "COMMENT",
    "UNIQUEID",
    "DEFINEDBYLOGICALDOCUMENT",
    "VALID",
    "INDEXFORSAVE",
    "GENERICCLEARANCE",
    "GUID",
];

/// The layer a key is about: `TOPLAYER_MINWIDTH`, `MIDLAYER3_MINWIDTH`.
fn layer_of_key(key: &str) -> Option<(u8, &str)> {
    let (layer, word) = key.split_once('_')?;
    let token = layer.replace("LAYER", "");
    Some((layer_number(&token)?, word))
}

/// What a rule says beyond `taken`, as `KEY=value` with commas between.
fn rest_of(board: &Board, rule: &Rule, taken: &BTreeSet<&str>) -> String {
    let copper = board.copper();
    let general = |word: &str| match word {
        "MINWIDTH" => rule.record.get("MINLIMIT"),
        "MAXWIDTH" => rule.record.get("MAXLIMIT"),
        "PREFWIDTH" => rule.record.get("PREFEREDWIDTH"),
        _ => None,
    };
    let geometry = |key: &str| {
        let prefix = key.trim_end_matches(|c: char| c.is_ascii_digit());
        prefix != key && matches!(prefix, "KIND" | "VX" | "VY" | "CX" | "CY" | "SA" | "EA" | "R")
    };
    let mut out = Vec::new();
    for (key, value) in rule.record.iter() {
        let value = value.trim();
        if value.is_empty() || HOUSEKEEPING.contains(&key) || taken.contains(key) || geometry(key) {
            continue;
        }
        if let Some((layer, word)) = layer_of_key(key)
            && (!copper.contains(&layer) || general(word).is_some_and(|v| v.trim() == value))
        {
            continue;
        }
        out.push(format!("{key}={value}"));
    }
    out.join(", ")
}

fn corners(outline: &[Corner]) -> String {
    let mm = |v: i64| zap_mm(Units(v).nm());
    let points: Vec<String> = outline
        .iter()
        .map(|c| format!("({}, {})", mm(c.at.x), mm(c.at.y)))
        .collect();
    points.join(" ")
}

fn note(rule: &Rule, says: &str) -> String {
    let [a, b] = [0, 1].map(|n| rule.scopes[n].trim());
    let mut out = format!("Rule {} ({})", rule.name, rule.kind);
    if !rule.enabled {
        out.push_str(", switched off");
    }
    let _ = write!(out, ", for {}", if a.is_empty() { "All" } else { a });
    if !is_all(b) {
        let _ = write!(out, " against {b}");
    }
    if !says.is_empty() {
        let _ = write!(out, ": {says}");
    }
    if !rule.outline.is_empty() {
        let _ = write!(out, "; the room has the corners {}", corners(&rule.outline));
    }
    let comment = rule.record.text("COMMENT").trim();
    if !comment.is_empty() {
        let _ = write!(out, " ({comment})");
    }
    out
}

/// Every net or pair that a scope names, as the groups in which lengths are compared; `None` where the scope asks
/// something else.
fn nets_of(board: &Board, rule: &Rule) -> Option<Vec<String>> {
    if !is_all(&rule.scopes[1]) || is_all(&rule.scopes[0]) {
        return None;
    }
    let mut out = Vec::new();
    for net in &board.nets {
        let subject = Subject {
            net: Some(net),
            ..Subject::default()
        };
        if holds(board, &rule.scopes[0], subject)? {
            out.push(net.clone());
        }
    }
    Some(out).filter(|nets| !nets.is_empty())
}

pub(super) fn lift(board: &Board) -> Lifted {
    let mut out = Lifted::default();
    let mut governed: BTreeSet<&str> = BTreeSet::new();
    let mut rules: Vec<&Rule> = board.rules.iter().collect();
    rules.sort_by(|a, b| (&a.kind, a.priority, &a.name).cmp(&(&b.kind, b.priority, &b.name)));
    for rule in rules {
        let mut taken: BTreeSet<&str> = BTreeSet::new();
        // The silkscreen keeps off pads, whatever else the rule reaches.
        let everywhere = is_all(&rule.scopes[1])
            && (is_all(&rule.scopes[0])
                || rule.kind == "SilkToSolderMaskClearance"
                    && rule.scopes[0].trim().eq_ignore_ascii_case("IsPad"));
        if rule.enabled && everywhere && governed.insert(&rule.kind) {
            for (_, key, fields) in LIMITS.iter().filter(|(kind, ..)| *kind == rule.kind) {
                if let Some(value) = length(rule, key) {
                    taken.insert(key);
                    out.target.extend(fields.iter().map(|f| {
                        let value = match least(board, f) {
                            Some(least) if f.starts_with("min_") => limit(least),
                            _ => value,
                        };
                        format!("{f}: {}", zap_mm(value))
                    }));
                }
            }
            // What every pour here gets is written at the pours.
            if matches!(
                rule.kind.as_str(),
                "PolygonConnect" | "PlaneConnect" | "PlaneClearance"
            ) {
                taken.extend(rule.record.iter().map(|(key, _)| key));
            }
        }
        if rule.enabled
            && rule.kind == "Length"
            && let Some(nets) = nets_of(board, rule)
        {
            if let Some(most) = length(rule, "MAXLIMIT") {
                taken.insert("MAXLIMIT");
                out.longest.push((rule.name.clone(), nets, most));
            }
        } else if rule.enabled && rule.kind == "MatchedLengths" && !rule.record.is_set("USEDELAYUNITS") {
            lengths(board, rule, &mut taken, &mut out);
        }
        let says = rest_of(board, rule, &taken);
        if taken.is_empty() || !says.is_empty() {
            out.notes.push(note(rule, &says));
        }
    }
    classes(board, &mut out);
    out
}

/// Nets that are to have one length, or the two halves of each pair.
fn lengths<'b>(board: &'b Board, rule: &'b Rule, taken: &mut BTreeSet<&'b str>, out: &mut Lifted) {
    let (Some(nets), Some(within)) = (nets_of(board, rule), length(rule, "TOLERANCE")) else {
        return;
    };
    let in_pairs = rule.record.is_set("CHECKNETSINDIFFPAIR");
    let known = ["CHECKDIFFPAIRVSDIFFPAIR", "CHECKOTHERS"]
        .iter()
        .any(|k| rule.record.get(k).is_some());
    if in_pairs {
        for (_, a, b) in &board.pairs {
            if nets.contains(a) && nets.contains(b) {
                out.matched
                    .push((rule.name.clone(), vec![a.clone(), b.clone()], within));
            }
        }
    }
    let together = ["CHECKDIFFPAIRVSDIFFPAIR", "CHECKOTHERS"]
        .iter()
        .any(|k| rule.record.is_set(k));
    if together || !in_pairs && !known {
        out.matched.push((rule.name.clone(), nets, within));
    }
    taken.extend([
        "TOLERANCE",
        "CHECKNETSINDIFFPAIR",
        "CHECKDIFFPAIRVSDIFFPAIR",
        "CHECKOTHERS",
        "CHECKXSIGNALS",
        "DELAYTOLERANCE",
        "USEDELAYUNITS",
    ]);
}

/// The classes Altium keeps by itself.
const KEPT: &[&str] = &[
    "Inside Board Components",
    "Outside Board Components",
    "Top Side Components",
    "Bottom Side Components",
];

fn classes(board: &Board, out: &mut Lifted) {
    for class in &board.classes {
        if class.members.is_empty() || KEPT.contains(&class.name.as_str()) {
            continue;
        }
        match class.kind {
            0 => out.classes.push((class.name.clone(), class.members.clone())),
            6 => {
                let of = board.pairs.iter().filter(|p| class.members.contains(&p.0));
                let nets = of.flat_map(|p| [p.1.clone(), p.2.clone()]).collect();
                out.classes.push((class.name.clone(), nets));
            }
            kind => {
                let what = match kind {
                    1 => "Component",
                    2 => "From-to",
                    3 => "Pad",
                    4 => "Layer",
                    7 => "Polygon",
                    _ => "Object",
                };
                out.notes.push(format!(
                    "{what} class {}: {}",
                    class.name,
                    class.members.join(", ")
                ));
            }
        }
    }
    for (name, positive, negative) in &board.pairs {
        out.notes
            .push(format!("Differential pair {name}: {positive}, {negative}"));
    }
}

impl Board {
    /// The copper layer that the stack calls `name`.
    fn layer_named(&self, name: &str) -> Option<u8> {
        if name.eq_ignore_ascii_case("Top Layer") {
            return Some(TOP);
        }
        self.stack.iter().find_map(|s| match s {
            crate::altium::pcb::Stacked::Copper { layer, name: own, .. }
                if own.eq_ignore_ascii_case(name) =>
            {
                Some(*layer)
            }
            _ => None,
        })
    }
}

/// How the planes of a board stand to the holes through them.
pub(super) fn plane(board: &Board, clearance: Nm) -> Pour {
    let connect = of_kind(board, "PlaneConnect")
        .into_iter()
        .find(|r| is_all(&r.scopes[0]));
    let style = connect.map_or("Relief", |r| r.record.text("PLANECONNECTSTYLE"));
    let value = |key| connect.and_then(|r| length(r, key)).unwrap_or(Nm(254_000));
    Pour {
        clearance,
        relief: (style != "Direct").then(|| (value("RELIEFCONDUCTORWIDTH"), value("RELIEFAIRGAP"))),
        apart: matches!(style, "NoConnect" | "No Connect"),
    }
}
