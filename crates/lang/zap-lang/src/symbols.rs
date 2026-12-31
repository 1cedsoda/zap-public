//! The drawings of the parts of a design (spec section 14.3): the `symbol` module behind each part, elaborated, with its
//! strokes and with the place of every pin.
//!
//! `std::symbol::drawing` says which module stands behind a `Symbol`. Boxes and connectors have none: their form follows
//! from the pins and from the width of their texts, which the views lay out.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use zap_base::num::Nm;
pub use zap_geom::schematic::drawing::PartSymbol;
use zap_geom::schematic::drawing::{Anchor, Drawing, Stroke};
use zap_model::Path as ModelPath;
use zap_model::schematic::Side;

use super::facts::{codes, given, model_path};
use super::packages::{chosen, flag, header, known, length, pins, point, refusals, repeated, text, variant};
use super::program::DefId;
use super::query::codes::ASSERT_FAILED;
use super::query::design::Design;
use super::query::eval::Args;
use super::query::fragment::{Finding, Fragment};
use super::query::geometry::curves_of;
use super::query::path::Path;
use super::query::value::{ModuleValue, Value};
use super::query::world::World;

/// How the parts of a design are drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Symbols {
    /// By path of the part; none for boxes, connectors and what is not stated.
    pub parts: BTreeMap<ModelPath, PartSymbol>,
    /// With the path of the part.
    pub findings: Vec<(Path, Finding)>,
}

/// What an elaborated `symbol` module gives.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub drawing: Arc<Drawing>,
    /// What is wrong with the module, at its own statements.
    pub findings: Vec<Finding>,
    pub refused: Vec<String>,
}

pub fn build(w: &World<'_>, design: &Design) -> Symbols {
    let mut maker = Maker {
        w,
        chosen: HashMap::new(),
        made: HashMap::new(),
        out: Symbols::default(),
    };
    for (at, instance) in design.instances.iter().enumerate() {
        if w.is_component(instance.fragment.module) {
            maker.part(design, at);
        }
    }
    maker.unused();
    maker.out
}

/// The `symbol` modules of a project without a design, which are only checked.
pub fn alone(w: &World<'_>) -> Vec<(Path, Finding)> {
    let mut maker = Maker {
        w,
        chosen: HashMap::new(),
        made: HashMap::new(),
        out: Symbols::default(),
    };
    maker.unused();
    maker.out.findings
}
/// The module that draws a `Symbol` for a part with `pins`; `None` where the drawing follows from the pins.
pub fn module_of(
    w: &World<'_>,
    symbol: &Value,
    pins: &[&str],
    compact: bool,
    style: Option<&Value>,
) -> Option<Arc<ModuleValue>> {
    chosen(
        w,
        "symbol/drawing",
        "drawing",
        &arguments(symbol, pins, compact, style),
    )
}

/// What `std::symbol::drawing` is called with for a part.
fn arguments(symbol: &Value, pins: &[&str], compact: bool, style: Option<&Value>) -> Vec<Value> {
    let pins: Vec<Value> = pins.iter().map(|p| Value::Str((*p).into())).collect();
    let mut out = vec![known(symbol), Value::List(pins.into()), Value::Bool(compact)];
    out.extend(style.map(known));
    out
}

struct Maker<'m, 'a> {
    w: &'m World<'a>,
    chosen: HashMap<Vec<Value>, Option<Arc<ModuleValue>>>,
    made: HashMap<(DefId, Args), Arc<Drawn>>,
    out: Symbols,
}

impl Maker<'_, '_> {
    fn part(&mut self, design: &Design, at: usize) {
        let instance = &design.instances[at];
        let part = &*instance.fragment;
        let Some(symbol) = part.member("symbol") else {
            return;
        };
        let pins = pins(part);
        let names: Vec<String> = pins.iter().map(|(_, p)| p.to_string()).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let w = self.w;
        let mut module_for = |compact| {
            let module = self
                .chosen
                .entry(arguments(symbol, &names, compact, instance.style.as_ref()));
            let module = module.or_insert_with_key(|a| chosen(w, "symbol/drawing", "drawing", a));
            module.clone()
        };
        let Some(module) = module_for(false) else {
            return;
        };
        let compact = module_for(true).filter(|narrow| names.len() == 2 && *narrow != module);
        let here = &instance.path;
        let drawn = self.drawn(&module);
        let place = header(self.w, part.module, "symbol");
        if !drawn.refused.is_empty() {
            for why in &drawn.refused {
                let finding = Finding::error(ASSERT_FAILED, place, format!("no drawing: {why}"));
                self.out.findings.push((here.clone(), finding));
            }
            return;
        }
        let units = units(self.w, symbol);
        let seats = drawn.drawing.seats(&names, units > 1);
        let mut wrong = Vec::new();
        let listed = |pins: Vec<&str>| {
            pins.iter()
                .map(|p| format!("`{p}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let open = names.iter().zip(&seats.pins).filter(|(_, seat)| seat.is_none());
        let open: Vec<&str> = open.map(|(name, _)| *name).collect();
        if !open.is_empty() {
            wrong.push(format!("the drawing has no place for {}", listed(open)));
        }
        if !seats.doubled.is_empty() {
            let doubled = seats.doubled.iter().map(|i| names[*i]).collect();
            let message = format!("another pin already has the place of {}", listed(doubled));
            wrong.push(message);
        }
        if seats.units() > units {
            wrong.push(format!(
                "the pins are those of {} units, the symbol draws {units}",
                seats.units()
            ));
        }
        if !wrong.is_empty() {
            let finding = Finding::error(codes::SYMBOL_PIN, place, wrong.join("; "));
            self.out.findings.push((here.clone(), finding));
        }
        let compact = compact.map(|narrow| self.drawn(&narrow));
        let compact = compact.filter(|narrow| narrow.refused.is_empty());
        let paths = pins.iter().map(|(_, p)| model_path(&here.join(p)));
        self.out.parts.insert(
            model_path(here),
            PartSymbol {
                drawing: Arc::clone(&drawn.drawing),
                compact: compact.map(|narrow| Arc::clone(&narrow.drawing)),
                pins: paths.zip(seats.pins).collect(),
            },
        );
    }

    fn drawn(&mut self, module: &ModuleValue) -> Arc<Drawn> {
        let args = Args {
            values: module.args.clone(),
            ..Args::default()
        };
        let key = (module.def, args);
        if let Some(found) = self.made.get(&key) {
            return Arc::clone(found);
        }
        let fragment = self.w.fragment(key.0, key.1.clone());
        let made = Arc::new(read(self.w, &fragment));
        let findings = made.findings.iter().map(|f| (Path::root(), f.clone()));
        self.out.findings.extend(findings);
        self.made.insert(key, Arc::clone(&made));
        made
    }

    /// `symbol` modules of the project that no part uses are checked with their defaults.
    fn unused(&mut self) {
        let used: BTreeSet<DefId> = self.made.keys().map(|(def, _)| *def).collect();
        let open: Vec<DefId> = self
            .w
            .modules_of("symbol")
            .filter(|d| !used.contains(d))
            .collect();
        for def in open {
            self.drawn(&ModuleValue {
                def,
                args: Vec::new(),
            });
        }
    }
}

/// How many times a symbol is drawn for one part.
fn units(w: &World<'_>, symbol: &Value) -> usize {
    match known(symbol) {
        Value::Variant { def, index, data } if w.variant(def, index) == Some("OpAmp") => match data.first() {
            Some((_, Value::Int(n))) => usize::try_from(*n).unwrap_or(1).max(1),
            _ => 1,
        },
        _ => 1,
    }
}

/// The facts of an elaborated `symbol` module as a drawing.
pub fn read(w: &World<'_>, fragment: &Fragment) -> Drawn {
    let mut drawing = Drawing::default();
    let mut facts: Vec<_> = fragment.facts.iter().filter(|f| f.guard.is_none()).collect();
    facts.sort_by_key(|f| f.loc);
    for fact in facts {
        let def = w.program.def(fact.value.def);
        if !w.program.is_std(def.file) {
            continue;
        }
        let field = |name| fact.value.field(name);
        // A value without a reading has an error that is already reported.
        match def.name.as_str() {
            "Stroke" => {
                let strokes = (|| {
                    let width = length(field("width"))?;
                    let curves = curves_of(given(field("shape"))?)?;
                    Some(curves.iter().map(move |shape| Stroke {
                        shape: shape.clone(),
                        width,
                        filled: flag(field("filled"), false),
                        pin: text(field("pin")).map(str::to_owned),
                    }))
                })();
                drawing.strokes.extend(strokes.into_iter().flatten());
            }
            "PinAnchor" => drawing.anchors.extend((|| {
                let also = given(field("also"))?.elements()?;
                Some(Anchor {
                    name: text(field("name"))?.to_owned(),
                    also: also
                        .iter()
                        .filter_map(|(_, v)| text(Some(v)).map(str::to_owned))
                        .collect(),
                    at: point(field("at"))?,
                    edge: match variant(w, field("edge"))? {
                        "left" => Side::Left,
                        "right" => Side::Right,
                        "top" => Side::Top,
                        _ => Side::Bottom,
                    },
                    lead: length(field("lead")).unwrap_or(Nm::ZERO),
                })
            })()),
            _ => {}
        }
    }
    let mut findings = fragment.findings.clone();
    findings.extend(repeated(fragment));
    Drawn {
        drawing: Arc::new(drawing),
        findings,
        refused: refusals(fragment),
    }
}
