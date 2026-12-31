//! Who puts the parts on the board and what that service takes, from the stages of the context (spec section 10.4): what
//! the rules of an assembler (`std::layout::assembly`) are asked about.

use std::sync::Arc;

use zap_geom::layers::Side;

use super::super::program::Space;
use super::super::query::eval::Eval;
use super::super::query::select::Element;
use super::super::query::value::{Struct, Value};
use super::super::query::world::World;
use super::model;
use super::production::{Stage, StageKind};
use super::read::Read;

/// The services of std that a stage gets which names none, by who assembles: the first one that does the work.
const SERVICES: [(&str, &str); 3] = [
    ("Jlcpcb", "JlcpcbEconomicAssembly"),
    ("Jlcpcb", STANDARD),
    ("Pcbway", "PcbwayAssembly"),
];
const STANDARD: &str = "JlcpcbStandardAssembly";

/// The fields of `std::fab::AssemblyService` that are no limits.
const NO_LIMITS: [&str; 3] = ["name", "by", "sources"];

/// An assembly service with its limits.
#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    /// As people call it: `JLCPCB economic assembly`.
    pub name: String,
    /// Whose it is: `Jlcpcb`, or the name of a `Custom` one.
    pub by: String,
    /// It is `std::fab::JlcpcbStandardAssembly`, which is priced otherwise than the economic one.
    pub is_standard: bool,
    /// The limits without a source, by field name.
    pub unverified: Vec<String>,
    of: Arc<Struct>,
}

/// What one of those who put parts on the board does with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    pub by: String,
    /// `None` where nobody published limits: in house, by hand.
    pub service: Option<Service>,
    /// The parts of the `smt` stages for each side.
    top: Vec<usize>,
    bottom: Vec<usize>,
    /// The parts of the other stages.
    others: Vec<usize>,
    /// The boards come in a panel that the provider makes, with rails and fiducials around them.
    in_panel: bool,
    /// `None` where the context does not say how many.
    boards: Option<u64>,
}

impl Read<'_, '_> {
    pub(super) fn service(&self, value: &Value) -> Option<Service> {
        let Value::Struct(of) = value.plain() else {
            return None;
        };
        let sources = of.field("sources").and_then(Value::elements).unwrap_or_default();
        let sources: Vec<String> = sources
            .into_iter()
            .map(|(key, _)| key.to_string().trim_matches('"').to_owned())
            .collect();
        let limits = of.fields.iter().map(|(name, _)| name.to_string());
        let standard = self.w.program.std_def("fab", Space::Value, STANDARD);
        let is_standard =
            standard.is_some_and(|d| matches!(self.w.constant(d).plain(), Value::Struct(s) if **s == **of));
        Some(Service {
            name: of.field("name").and_then(model::text)?,
            by: self.provider(of.field("by")),
            is_standard,
            unverified: limits
                .filter(|l| !NO_LIMITS.contains(&l.as_str()) && !sources.contains(l))
                .collect(),
            of: Arc::clone(of),
        })
    }

    /// The service of `by` that assembles this many sides of this many boards; the last one where none does.
    fn usual_service(&self, by: &str, sides: usize, boards: u64) -> Option<Service> {
        let of_provider = SERVICES.iter().filter(|(who, _)| *who == by);
        let services = of_provider.filter_map(|(_, name)| {
            let def = self.w.program.std_def("fab", Space::Value, name)?;
            self.service(&self.w.constant(def))
        });
        let services: Vec<Service> = services.collect();
        let takes = |s: &&Service| {
            let is_double = matches!(
                s.of.field("double_sided").map(Value::plain),
                Some(Value::Bool(true))
            );
            let most = match s.of.field("max_boards").map(Value::plain) {
                Some(Value::Some(n)) => match n.plain() {
                    Value::Int(n) => u64::try_from(*n).ok(),
                    _ => None,
                },
                _ => None,
            };
            (sides < 2 || is_double) && most.is_none_or(|most| boards <= most)
        };
        services.iter().find(takes).or(services.last()).cloned()
    }

    /// Everybody who puts parts on the board, in the order of the stages. The `smt` and `tht` stages of one provider are
    /// one order; who works by hand is asked for no limits.
    pub(super) fn assemblies(&self, stages: &[Stage], boards: Option<u64>) -> Vec<Assembly> {
        let in_panel = stages.iter().any(|s| s.kind == StageKind::Fab && s.panel);
        let instances = || 0..self.design.instances.len();
        let of = |stage: &Stage| -> Vec<usize> {
            let is_in = |at: &usize| stage.parts.binary_search(&self.path_of(*at)).is_ok();
            instances().filter(is_in).collect()
        };
        let mut out: Vec<(bool, Assembly)> = Vec::new();
        for stage in stages.iter().filter(|s| s.kind.assembles()) {
            let by_hand = stage.kind == StageKind::Hand;
            let at = out
                .iter()
                .position(|(hand, a)| *hand == by_hand && a.by == stage.by)
                .unwrap_or_else(|| {
                    let new = Assembly {
                        by: stage.by.clone(),
                        service: None,
                        top: Vec::new(),
                        bottom: Vec::new(),
                        others: Vec::new(),
                        in_panel,
                        boards,
                    };
                    out.push((by_hand, new));
                    out.len() - 1
                });
            let Some((_, order)) = out.get_mut(at) else {
                continue;
            };
            if order.service.is_none() {
                order.service.clone_from(&stage.service);
            }
            match (stage.kind, stage.side) {
                (StageKind::Smt, Side::Top) => order.top.extend(of(stage)),
                (StageKind::Smt, Side::Bottom) => order.bottom.extend(of(stage)),
                _ => order.others.extend(of(stage)),
            }
        }
        for (by_hand, order) in &mut out {
            if order.service.is_none() && !*by_hand {
                let sides = usize::from(!order.top.is_empty()) + usize::from(!order.bottom.is_empty());
                order.service = self.usual_service(&order.by, sides, boards.unwrap_or(1));
            }
        }
        out.into_iter().map(|(_, order)| order).collect()
    }
}

impl Service {
    /// The field `name` of the `std::fab::AssemblyService`.
    pub(super) fn limit(&self, name: &str) -> Option<&Value> {
        self.of.field(name)
    }
}

impl Assembly {
    /// As the `std::check::Assembly` that a rule reads.
    pub(in super::super) fn value(&self, w: &World<'_>, eval: &mut Eval<'_, '_>) -> Value {
        let Some(def) = w.program.std_def("check", Space::Value, "Assembly") else {
            return Value::Error;
        };
        let mut parts = |of: &[usize]| {
            let of = of.iter().map(|at| eval.guest(Element::Instance(*at)));
            Value::List(of.collect::<Vec<_>>().into())
        };
        let service = self.service.iter().map(|s| Value::Struct(Arc::clone(&s.of)));
        let fields = vec![
            ("by".into(), Value::text(self.by.as_str())),
            ("services".into(), Value::List(service.collect::<Vec<_>>().into())),
            ("top".into(), parts(&self.top)),
            ("bottom".into(), parts(&self.bottom)),
            ("others".into(), parts(&self.others)),
            ("in_panel".into(), Value::Bool(self.in_panel)),
            (
                "boards".into(),
                self.boards.map_or(Value::None, |n| {
                    Value::Some(Arc::new(Value::Int(i64::try_from(n).unwrap_or(i64::MAX))))
                }),
            ),
        ];
        Value::Struct(Arc::new(Struct {
            def,
            fields,
            site: None,
            call: None,
        }))
    }
}
