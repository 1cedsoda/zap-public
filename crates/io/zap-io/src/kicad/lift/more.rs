//! What a design has besides the parts, copper and nets that every import writes: a stackup and limits of its own,
//! cutouts, copper of any shape, keepouts, drawings, classes, matched lengths, notes and variants.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zap_base::num::Nm;

use super::{Inst, Source, layer_word, region, zpt};
use crate::kicad::names::{Scope, ident, string};
use crate::kicad::sch::Pt;
use crate::kicad::units::zap_mm;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum On {
    /// Counted from the top.
    Copper(u8),
    Silk {
        bottom: bool,
    },
    Mask {
        bottom: bool,
    },
    Paste {
        bottom: bool,
    },
    Assembly {
        bottom: bool,
    },
}

impl On {
    fn word(self, layers: u8) -> String {
        let (name, bottom) = match self {
            On::Copper(layer) => return layer_word(layer, layers),
            On::Silk { bottom } => ("silk", bottom),
            On::Mask { bottom } => ("mask", bottom),
            On::Paste { bottom } => ("paste", bottom),
            On::Assembly { bottom } => ("assembly", bottom),
        };
        format!("{name}({})", if bottom { "bottom" } else { "top" })
    }
}

/// A filled figure.
#[derive(Clone, Debug)]
pub(crate) struct Area {
    /// The board's name of the net, of copper.
    pub net: Option<String>,
    pub on: On,
    pub outline: Vec<Pt>,
    pub holes: Vec<Vec<Pt>>,
    /// How far it reaches beyond its outline.
    pub grown: Nm,
}

/// An area without copper, or without vias.
#[derive(Clone, Debug)]
pub(crate) struct Keepout {
    pub only_vias: bool,
    pub layers: Vec<u8>,
    pub outline: Vec<Pt>,
    /// Where it does not hold.
    pub holes: Vec<Vec<Pt>>,
}

/// A stroke of the silkscreen or the assembly drawing.
#[derive(Clone, Debug)]
pub(crate) struct Stroke {
    pub on: On,
    pub points: Vec<Pt>,
    pub width: Nm,
}

/// The texts of a side of the silkscreen, drawn in a file of the project.
#[derive(Clone, Debug)]
pub(crate) struct Lettering {
    pub on: On,
    /// `/assets/silk_top.svg`.
    pub path: String,
    /// Where the lower left corner of the drawing is.
    pub at: Pt,
    pub texts: Vec<String>,
}

/// A finding that is meant to be, in a box by two of its corners.
#[derive(Clone, Debug)]
pub(crate) struct Waived {
    pub code: &'static str,
    pub within: (Pt, Pt),
    pub why: String,
}

/// What an assembly variant does to a part.
#[derive(Clone, Debug, Default)]
pub(crate) struct Override {
    pub not_fitted: bool,
    pub value: Option<String>,
    /// By the names the design has for them.
    pub fields: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct More {
    /// The value of the `Stackup`.
    pub stack: Option<String>,
    /// The fields of the target that the design states, after those it takes from a standard one: `min_track: 0.1mm`.
    pub target: Option<Vec<String>>,
    pub cutouts: Vec<Vec<Pt>>,
    /// How far every pour stays from the edge of the board and its cutouts.
    pub pullback: Option<Nm>,
    pub areas: Vec<Area>,
    pub keepouts: Vec<Keepout>,
    pub strokes: Vec<Stroke>,
    pub letterings: Vec<Lettering>,
    /// (name, the board's names of its nets).
    pub classes: Vec<(String, Vec<String>)>,
    /// (the rule, nets, how much their lengths may differ).
    pub matched: Vec<(String, Vec<String>, Nm)>,
    /// (the rule, nets, their longest length).
    pub longest: Vec<(String, Vec<String>, Nm)>,
    pub waived: Vec<Waived>,
    /// What is said about the board as a whole.
    pub notes: Vec<String>,
    /// By name, with what each does to parts by their reference.
    pub variants: Vec<(String, Vec<(String, Override)>)>,
    /// The bodies of a part, by its reference: the arguments of `body(..)`.
    pub bodies: BTreeMap<String, Vec<String>>,
    /// Files that the project gets besides its own.
    pub files: Vec<(String, String)>,
}

/// What the lines of `board` need from std.
pub(super) fn imports(more: &More) -> String {
    let mut out = String::new();
    if !more.notes.is_empty() || !more.waived.is_empty() {
        out.push_str("use std::design::*\n");
    }
    let names: Vec<&str> = [("match_length", &more.matched), ("max_length", &more.longest)]
        .iter()
        .filter(|(_, rules)| !rules.is_empty())
        .map(|(name, _)| *name)
        .collect();
    if !names.is_empty() {
        let _ = writeln!(out, "use std::si::{{{}}}", names.join(", "));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// The names that the edge of the board has.
pub(super) struct EdgeNames {
    /// The fact.
    pub outline: String,
    /// The region pours are in.
    pub inside: Option<String>,
}

/// The edge of the board with its cutouts, and the stackup on it.
pub(super) fn outline(more: &More, points: &[Pt], names: &mut Scope, pcb: &mut String) -> EdgeNames {
    let edge = names.fresh("edge", "edge");
    let outline = names.fresh("board_edge", "board_edge");
    let _ = writeln!(pcb, "let {edge} = {}", region(points, &more.cutouts));
    let _ = writeln!(pcb, "let {outline} = board_outline({edge})");
    if let Some(stack) = &more.stack {
        let name = names.fresh("main_stack", "main_stack");
        let _ = writeln!(pcb, "let {name} = {stack}\nstackup_region({name}, area: {edge})");
    }
    let inside = more.pullback.map(|by| {
        let name = names.fresh("inside", "inside");
        let _ = writeln!(
            pcb,
            "/// Where pours are.\nlet {name} = offset({edge}, by: -{})",
            zap_mm(by)
        );
        name
    });
    EdgeNames { outline, inside }
}

/// Everything that comes after the tracks. `nets` are the names of the board's nets, `subject` is what a note about the
/// board is at.
pub(super) fn board(
    more: &More,
    layers: u8,
    nets: &BTreeMap<String, String>,
    subject: Option<&str>,
    names: &mut Scope,
    pcb: &mut String,
) {
    let mut lines: Vec<String> = Vec::new();
    // Every one has a name: of two without, on one layer, the later counts as the first said again.
    let mut numbers: BTreeMap<&str, usize> = BTreeMap::new();
    let mut said = |names: &mut Scope, what: &'static str, call: String| {
        let number = numbers.entry(what).or_default();
        *number += 1;
        let name = names.fresh(&format!("{what}_{number}"), what);
        format!("let {name} = {call}")
    };
    // Copper of no net is one figure on each layer: where two such meet they are no short.
    let mut drawn: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for area in &more.areas {
        let mut shape = region(&area.outline, &area.holes);
        if area.grown != Nm::ZERO {
            shape = format!("offset({shape}, by: {})", zap_mm(area.grown));
        }
        let layer = area.on.word(layers);
        let net = area.net.as_ref().and_then(|n| nets.get(n));
        if net.is_none() && matches!(area.on, On::Copper(_)) {
            drawn.entry(layer).or_default().push(shape);
            continue;
        }
        lines.push(match net {
            Some(net) => said(
                names,
                "area",
                format!("copper({net}, on: {layer}, shape: {shape})"),
            ),
            None => said(names, "mark", format!("marking(on: {layer}, shape: {shape})")),
        });
    }
    for (layer, shapes) in drawn {
        let shape = match &shapes[..] {
            [shape] => shape.clone(),
            _ => super::entries("union([", &shapes, "])"),
        };
        lines.push(said(
            names,
            "mark",
            format!("marking(on: {layer}, shape: {shape})"),
        ));
    }
    for keepout in &more.keepouts {
        let on: Vec<String> = keepout.layers.iter().map(|l| layer_word(*l, layers)).collect();
        let area = region(&keepout.outline, &keepout.holes);
        let of = if keepout.only_vias { "vias" } else { "copper" };
        let call = format!("keepout({area}, on: [{}], of: {of})", on.join(", "));
        lines.push(said(names, "kept_out", call));
    }
    for stroke in &more.strokes {
        let points: Vec<String> = stroke.points.iter().map(|p| zpt(*p)).collect();
        let open = format!("line(on: {}, shape: polyline([", stroke.on.word(layers));
        let call = super::entries(&open, &points, &format!("]), width: {})", zap_mm(stroke.width)));
        lines.push(said(names, "stroke", call));
    }
    for lettering in &more.letterings {
        let (layer, path) = (lettering.on.word(layers), string(&lettering.path));
        let texts: Vec<String> = lettering.texts.iter().map(|t| in_code(t)).collect();
        let call = format!(
            "marking(on: {layer}, shape: import_shape({path}).painted().translate(by: {}))",
            zpt(lettering.at)
        );
        lines.push(format!(
            "/// The texts {}.\n{}",
            texts.join(", "),
            said(names, "lettering", call)
        ));
    }
    if !lines.is_empty() {
        let _ = writeln!(pcb, "\n{}", lines.join("\n"));
    }
    let known = |of: &[String]| {
        let mut known: Vec<&str> = of
            .iter()
            .filter_map(|n| nets.get(n))
            .map(String::as_str)
            .collect();
        known.sort_unstable();
        known.dedup();
        known.join(", ")
    };
    let mut rules: Vec<String> = Vec::new();
    for (name, of) in &more.classes {
        let of = known(of);
        if !of.is_empty() {
            let id = names.fresh(&format!("class_{}", ident(name, true)), "class");
            rules.push(format!("/// The net class {}.\nlet {id} = [{of}]", in_code(name)));
        }
    }
    let calls = [
        (&more.matched, "match_length", "within"),
        (&more.longest, "max_length", "max"),
    ];
    for (list, call, limit) in calls {
        for (rule, of, value) in list {
            let of = known(of);
            // A length is matched with another one, and limited net by net.
            let subjects = match call {
                "match_length" if of.contains(", ") => vec![format!("[{of}]")],
                "max_length" => of
                    .split(", ")
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned)
                    .collect(),
                _ => Vec::new(),
            };
            let comment = format!("// The rule {}.", in_code(rule));
            let calls = subjects.iter().map(|s| {
                said(
                    names,
                    "length",
                    format!("{call}({s}, {limit}: {})", zap_mm(*value)),
                )
            });
            let calls: Vec<String> = calls.collect();
            if !calls.is_empty() {
                rules.push(format!("{comment}\n{}", calls.join("\n")));
            }
        }
    }
    for waived in &more.waived {
        let (a, b) = waived.within;
        let corners = [a, Pt { x: b.x, y: a.y }, b, Pt { x: a.x, y: b.y }];
        let (within, why) = (region(&corners, &[]), string(&waived.why));
        let call = format!("waive({}, within: {within}, because: {why})", string(waived.code));
        rules.push(said(names, "meant", call));
    }
    if let Some(subject) = subject {
        rules.extend(
            more.notes
                .iter()
                .map(|note| said(names, "rule", format!("note({subject}, {})", string(note)))),
        );
    }
    if !rules.is_empty() {
        let _ = writeln!(pcb, "\n{}", rules.join("\n"));
    }
}

/// A name in a comment.
fn in_code(name: &str) -> String {
    format!("`{}`", name.replace(['\n', '\r', '`'], " "))
}

/// `contexts.zap` with the limits of the design as its target, and a context per variant.
pub(super) fn contexts(
    source: &Source<'_>,
    insts: &[Inst],
    designated: &str,
    params: &dyn Fn(&Inst, &str) -> Option<String>,
) -> String {
    let more = &source.more;
    let layers = source.board.map_or(2, |b| b.zap_layers);
    let base = if layers > 2 {
        "JlcpcbStandard4L"
    } else {
        "JlcpcbStandard2L"
    };
    let limits = more
        .target
        .iter()
        .flatten()
        .fold(String::new(), |mut out, field| {
            let _ = writeln!(out, "  {field},");
            out
        });
    let mut out = format!(
        "// What the board is built with. A part is called what {tool} calls it: by its name in `Main`.
use std::units::*
use std::build::*
{design}use std::fab::*
use ./main::Main

/// The limits that the design rules of the board state. The others are those of a standard board.
let BoardRules = FabProfile {{
  ..{base},
  maker: None,
  copper_layers: {layers},
{limits}}}

context Default {{
  root: Main()
  target: BoardRules
  designators: Designators {{ print: scope(of: board, policy: by((part, n) => \"{{part}}\")) }}
{designated}}}
",
        design = if designated.is_empty() {
            ""
        } else {
            "use std::design::designate\n"
        },
        tool = source.words.tool,
    );
    let mut names = Scope::new();
    for taken in ["Default", "BoardRules", "Main"] {
        names.reserve(taken);
    }
    for (name, overrides) in &more.variants {
        let mut id = ident(name, false);
        if id.starts_with(|c: char| c.is_ascii_digit()) {
            id = format!("Variant{id}");
        }
        if let Some(first) = id.get(..1) {
            id = format!("{}{}", first.to_ascii_uppercase(), &id[1..]);
        }
        let id = names.fresh(&id, "Variant");
        let _ = writeln!(
            out,
            "\n/// The variant {}.\ncontext {id} extends Default {{",
            in_code(name)
        );
        for (reference, change) in overrides {
            let Some(inst) = insts.iter().find(|i| i.reference.eq_ignore_ascii_case(reference)) else {
                continue;
            };
            let mut fields = Vec::new();
            if change.not_fitted {
                fields.push("fitted: false".to_owned());
            }
            if let Some(value) = change.value.as_ref().filter(|v| **v != inst.value) {
                fields.push(format!("value: {}", string(value)));
            }
            for (field, value) in &change.fields {
                let own = inst.fields.iter().find(|(n, _)| n == field);
                if own.is_none_or(|(_, v)| v != value)
                    && let Some(param) = params(inst, field)
                {
                    fields.push(format!("{param}: {}", string(value)));
                }
            }
            if !fields.is_empty() {
                let _ = writeln!(out, "  override {} {{ {} }}", inst.name, fields.join(", "));
            }
        }
        out.push_str("}\n");
    }
    out
}
