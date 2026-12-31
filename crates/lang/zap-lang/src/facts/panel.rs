//! `std::panel::Panel` as the root of a context (spec section 12.11): what its call asks for, and the plan that answers it
//! as the value of its parameter `plan`.

use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_geom::poly::Shape;
use zap_geom::value::Region;
use zap_model::{PanelLimits, PanelPlan, PanelRules};

use super::super::program::{DefId, Space};
use super::super::query::context;
use super::super::query::design::Design;
use super::super::query::geometry::{degrees, metres};
use super::super::query::path::Key;
use super::super::query::value::{Geometry, ModuleValue, Struct, Value};
use super::super::query::world::World;
use super::production::Production;
use super::read::Read;
use super::{model, shape::given};

/// The parameter that takes the plan.
pub const PLAN: &str = "plan";

/// What the root of a context asks the panel solver for.
#[derive(Clone, Debug)]
pub struct Asked {
    pub designs: Vec<Arc<ModuleValue>>,
    /// Columns and rows; `None` leaves them to the solver.
    pub array: Option<(i64, i64)>,
    /// V-scores instead of tabs.
    pub score: bool,
    /// The most boards of each design.
    pub most: Option<i64>,
    pub rules: PanelRules,
    pub limits: PanelLimits,
    rules_value: Value,
}

/// `None` where the root is no `std::panel::Panel`, or states its plan itself. `design` is the design without a plan, in
/// which the context is known.
pub fn asked(
    w: &World<'_>,
    context: Option<DefId>,
    design: &Design,
    production: &Production,
) -> Option<Asked> {
    let (def, args) = context::evaluate(w, context).1?;
    if w.program.std_def("panel", Space::Value, "Panel") != Some(def) {
        return None;
    }
    let arg = |name: &str| {
        let of = args.values.iter().find(|(n, _)| &**n == name);
        given(of.map(|(_, v)| v))
    };
    if arg(PLAN).is_some() {
        return None;
    }
    let read = Read::new(w, design);
    let whole = |v: &Value| match v.plain() {
        Value::Int(n) => Some(*n),
        _ => None,
    };
    let designs = arg("of").and_then(Value::elements)?;
    let designs = designs.iter().map(|(_, of)| match of.plain() {
        Value::Module(of) => Some(Arc::clone(of)),
        _ => None,
    });
    let array = arg("array").and_then(|v| match v.plain() {
        Value::Tuple(of) => Some((whole(of.first()?)?, whole(of.get(1)?)?)),
        _ => None,
    });
    let maker = production.target.as_ref().and_then(|t| t.maker.as_deref());
    let rules_value = arg("rules").cloned().or_else(|| {
        let name = if maker == Some("Pcbway") {
            "PcbwayPanel"
        } else {
            "JlcpcbPanel"
        };
        let def = w.program.std_def("fab", Space::Value, name)?;
        Some(w.constant(def))
    })?;
    Some(Asked {
        designs: designs.collect::<Option<Vec<_>>>().filter(|d| !d.is_empty())?,
        array: array.filter(|(x, y)| *x > 0 && *y > 0),
        score: arg("by").and_then(|v| read.variant(v)) == Some("score"),
        most: arg("most").and_then(whole),
        rules: rules(&read, &rules_value)?,
        limits: limits(&read, production),
        rules_value,
    })
}

fn rules(read: &Read<'_, '_>, value: &Value) -> Option<PanelRules> {
    let Value::Struct(of) = value.plain() else {
        return None;
    };
    let length = |name: &str| read.length(0, of.field(name));
    let whole = |name: &str| match of.field(name)?.plain() {
        Value::Int(n) => Some(*n),
        _ => None,
    };
    Some(PanelRules {
        name: of.field("name").and_then(model::text)?,
        rail: length("rail")?,
        fiducial_to_edge: length("fiducial_to_edge")?,
        tooling: length("tooling")?,
        side: length("side")?,
        gap: length("gap")?,
        tab: length("tab")?,
        tab_spacing: length("tab_spacing")?,
        bites: whole("bites")?,
        bite_drill: length("bite_drill")?,
        bite_gap: length("bite_gap")?,
        bite_into: length("bite_into")?,
        score_min_side: length("score_min_side")?,
        score_max_side: length("score_max_side")?,
        score_min_thickness: length("score_min_thickness")?,
        score_spacing: length("score_spacing")?,
        max_scores: whole("max_scores")?,
        scores_apart: of.field("score_layer").and_then(|v| read.variant(v)) == Some("own"),
    })
}

/// The narrowest of the services of the context.
fn limits(read: &Read<'_, '_>, production: &Production) -> PanelLimits {
    let mut out = PanelLimits::default();
    let services = production.assemblies.iter().filter_map(|a| a.service.as_ref());
    for service in services {
        let length = |name: &str| read.length(0, service.limit(name));
        out.min_side = out.min_side.max(length("min_side").unwrap_or(Nm::ZERO));
        out.part_to_break = out.part_to_break.max(length("part_to_break").unwrap_or(Nm::ZERO));
        out.copper_to_break = out
            .copper_to_break
            .max(length("copper_to_break").unwrap_or(Nm::ZERO));
        if let (Some(short), Some(long)) = (length("max_short"), length("max_long")) {
            out.max = Some(match out.max {
                Some((s, l)) => (s.min(short), l.min(long)),
                None => (short, long),
            });
        }
    }
    out
}

/// `plan` as a `std::panel::PanelPlan`; `None` where std has no such type or the outline is none.
pub fn value(w: &World<'_>, asked: &Asked, plan: &PanelPlan) -> Option<Value> {
    let def = |name: &str| w.program.std_def("panel", Space::Value, name);
    let of = |def: DefId, fields: Vec<(&str, Value)>| {
        let fields = fields.into_iter().map(|(name, v)| (name.into(), v)).collect();
        Value::Struct(Arc::new(Struct {
            def,
            fields,
            site: None,
            call: None,
        }))
    };
    let list = |items: Vec<Value>| Value::List(items.into());
    let points = |of: &[Point2]| list(of.iter().map(|p| point(*p)).collect());
    let (board, tab, score) = (def("PanelBoard")?, def("BreakTab")?, def("ScoreLine")?);
    let boards = plan.boards.iter().map(|((x, y), b)| {
        let fields = vec![
            ("of", Value::Int(i64::try_from(b.of).unwrap_or(0))),
            ("at", point(b.at)),
            ("turn", degrees(b.turn)),
        ];
        (Key::Tuple([Key::Int(*x), Key::Int(*y)].into()), of(board, fields))
    });
    let tabs = plan.tabs.iter().map(|t| {
        let fields = vec![
            ("at", point(t.at)),
            ("turn", degrees(t.turn)),
            ("from", point(t.from)),
            ("to", point(t.to)),
        ];
        of(tab, fields)
    });
    let scores = plan.scores.iter();
    let scores = scores.map(|(a, b)| of(score, vec![("from", point(*a)), ("to", point(*b))]));
    let outline = Shape::from_contours(&plan.outline).ok()?;
    let outline = Region::from_shape(&outline, Nm::ZERO).ok()?;
    let fields = vec![
        ("width", metres(plan.width)),
        ("height", metres(plan.height)),
        ("boards", Value::Map(boards.collect::<Vec<_>>().into())),
        (
            "outline",
            Value::Some(Arc::new(Value::Geometry(Arc::new(Geometry::Region(outline))))),
        ),
        ("tabs", list(tabs.collect())),
        ("scores", list(scores.collect())),
        ("fiducials", points(&plan.fiducials)),
        ("tooling", points(&plan.tooling)),
        ("rules", asked.rules_value.clone()),
        ("solved", Value::Bool(true)),
    ];
    Some(of(def("PanelPlan")?, fields))
}

fn point(p: Point2) -> Value {
    Value::Tuple([metres(p.x), metres(p.y)].into())
}
