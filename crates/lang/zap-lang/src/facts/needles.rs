//! `std::fixture::NeedlePlan` in the hands of the root of a context (spec section 12.12): which board a fixture asks about,
//! and the plan that answers it as the value of the same parameter.

use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_geom::layers::Side;
use zap_geom::poly::Shape;
use zap_geom::value::Region;

use super::super::program::Space;
use super::super::query::design::Design;
use super::super::query::geometry::metres;
use super::super::query::value::{Geometry, ModuleValue, Struct, Value};
use super::super::query::world::World;
use super::read::Read;

/// What a parameter of the root asks.
#[derive(Clone, Debug)]
pub struct Asked {
    /// The name of the parameter.
    pub param: Arc<str>,
    /// The board under test.
    pub of: Arc<ModuleValue>,
    /// Where the needles are.
    pub side: Side,
    pub min_width: Nm,
    pub pitch: Nm,
    value: Arc<Struct>,
}

/// Where the needles go, in the frame of the fixture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// The net, the middle of the place and its least width.
    pub needles: Vec<(String, Point2, Nm)>,
    /// The holes that a pin fits into, with their diameters.
    pub guides: Vec<(Point2, Nm)>,
    pub outline: Vec<Vec<Point2>>,
}

/// The question of the first parameter of the root that has one. `design` is the design without an answer.
pub fn asked(w: &World<'_>, design: &Design) -> Option<Asked> {
    let def = w.program.std_def("fixture", Space::Value, "NeedlePlan")?;
    let root = &design.instances.first()?.fragment;
    let params = w.module(root.module)?.params.as_ref()?;
    let read = Read::new(w, design);
    root.members.iter().find_map(|(name, value)| {
        let is_param = params
            .iter()
            .any(|p| p.name.as_ref().is_some_and(|n| *n.name == **name));
        let Value::Struct(value) = value.plain() else {
            return None;
        };
        let is_open = matches!(value.field("solved").map(Value::plain), Some(Value::Bool(false)));
        if !is_param || value.def != def || !is_open {
            return None;
        }
        let Value::Module(of) = value.field("of")?.plain() else {
            return None;
        };
        Some(Asked {
            param: Arc::clone(name),
            of: Arc::clone(of),
            side: match read.variant(value.field("side")?)? {
                "top" => Side::Top,
                _ => Side::Bottom,
            },
            min_width: read.length(0, value.field("min_width"))?,
            pitch: read.length(0, value.field("pitch"))?,
            value: Arc::clone(value),
        })
    })
}

/// `answer` as the value of the parameter; `None` where std has no such types or the outline is none.
pub fn value(w: &World<'_>, asked: &Asked, answer: &Answer) -> Option<Value> {
    let def = |name: &str| w.program.std_def("fixture", Space::Value, name);
    let list = |name: &str, items: Vec<Vec<(&str, Value)>>| {
        let def = def(name)?;
        let items = items.into_iter().map(|fields| {
            Value::Struct(Arc::new(Struct {
                def,
                fields: fields.into_iter().map(|(n, v)| (n.into(), v)).collect(),
                site: None,
                call: None,
            }))
        });
        Some(Value::List(items.collect::<Vec<_>>().into()))
    };
    let needles = answer.needles.iter().map(|(net, at, width)| {
        vec![
            ("net", Value::Str(net.as_str().into())),
            ("at", point(*at)),
            ("width", metres(*width)),
        ]
    });
    let guides = answer.guides.iter();
    let guides = guides.map(|(at, d)| vec![("at", point(*at)), ("d", metres(*d))]);
    let area = Shape::from_contours(&answer.outline).ok()?;
    let bounds = area.bbox()?;
    let outline = Region::from_shape(&area, Nm::ZERO).ok()?;
    let said = [
        ("needles", list("Needle", needles.collect())?),
        ("guides", list("Guide", guides.collect())?),
        (
            "outline",
            Value::Some(Arc::new(Value::Geometry(Arc::new(Geometry::Region(outline))))),
        ),
        ("low", point(bounds.min)),
        ("high", point(bounds.max)),
        ("solved", Value::Bool(true)),
    ];
    let mut out = Struct::clone(&asked.value);
    for (name, value) in said {
        match out.fields.iter_mut().find(|(n, _)| **n == *name) {
            Some((_, field)) => *field = value,
            None => out.fields.push((name.into(), value)),
        }
    }
    Some(Value::Struct(Arc::new(out)))
}

fn point(p: Point2) -> Value {
    Value::Tuple([metres(p.x), metres(p.y)].into())
}
