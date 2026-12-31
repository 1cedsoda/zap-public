//! The layers that facts name (spec section 12.2): whether they are roles of a board, whether the stackup in force has
//! them, and whether the target makes that stackup.

use std::fmt;

use zap_base::num::Nm;
use zap_geom::layers::FabProfile;
use zap_geom::poly::Shape;

use super::super::program::{DefId, Space};
use super::super::query::facts::Fact;
use super::super::query::fragment::Finding;
use super::super::query::geometry::nanometres;
use super::super::query::value::Value;
use super::super::query::world::World;
use super::layout::frame_in;
use super::read::Read;
use super::{Lowered, codes};

/// Copper layers of a board without a region and without a target (`Jlc2L`).
const STANDARD_LAYERS: usize = 2;

/// A stackup in force on an area of the board `board`.
struct InForce {
    board: usize,
    area: Shape,
    layers: usize,
}

pub(super) fn faults(read: &Read<'_, '_>, target: Option<&FabProfile>, out: &mut Lowered) {
    let regions = regions(read, target, out);
    let standard = target.map_or(STANDARD_LAYERS, |t| t.copper_layers);
    let mut found = Vec::new();
    let names = Names::new(read.w);
    for (at, fact) in read.doubtful_facts() {
        let mut roles = Vec::new();
        for (_, value) in &fact.value.fields {
            names.of(value, &mut roles);
        }
        if let Some(role) = roles.iter().find(|r| r.is_of_part()) {
            let message = format!("`{role}` is a layer of a part, not of the board");
            let hint = "write `top`, `bottom` or `inner(n)`; `near` and `far` belong into a `package` module";
            let finding = Finding::error(codes::LAYER_ROLE, fact.loc, message);
            found.push((at, finding.with_hint(hint)));
            continue;
        }
        let Some(inner) = roles.iter().filter_map(Role::inner).max_by_key(|n| (*n < 1, *n)) else {
            continue;
        };
        let layers = in_force(read, out, at, fact, &regions).unwrap_or(standard);
        let last = i64::try_from(layers).map_or(i64::MAX, |n| n - 2);
        if inner < 1 || inner > last {
            let message = match last {
                ..=0 => format!("there is no `inner({inner})`: the stackup here has no inner copper layer"),
                1 => format!("there is no `inner({inner})`: the stackup here has only `inner(1)`"),
                n => format!("there is no `inner({inner})`: the stackup here has `inner(1)` to `inner({n})`"),
            };
            found.push((at, Finding::error(codes::LAYER_REGION, fact.loc, message)));
        }
    }
    for (at, finding) in found {
        out.found(read, at, finding);
    }
}

/// The stackups of the board. One that the target does not make is reported.
fn regions(read: &Read<'_, '_>, target: Option<&FabProfile>, out: &mut Lowered) -> Vec<InForce> {
    let mut regions = Vec::new();
    for (at, fact) in read.facts("layout", "StackupRegion") {
        let Some(Value::Struct(stack)) = fact.value.field("stack").map(Value::plain) else {
            continue;
        };
        let Some(sheets) = stack.field("layers").and_then(Value::elements) else {
            continue;
        };
        let sheets: Vec<_> = sheets.iter().filter_map(|(_, s)| read.data(s)).collect();
        let layers = sheets.iter().filter(|(name, _)| *name == "copper").count();
        // Coverlay is no part of the thickness a fab states.
        let thickness = sheets
            .iter()
            .filter(|(name, _)| *name != "coverlay")
            .map(|(_, data)| {
                let of = data
                    .iter()
                    .find(|(n, _)| matches!(n.as_deref(), Some("weight" | "thickness")));
                of.and_then(|(_, v)| nanometres(v))
            });
        let thickness: Option<Vec<Nm>> = thickness.collect();
        if let Some(target) = target
            && let Some(message) = not_made(target, layers, thickness.map(|t| t.iter().map(|t| t.0).sum()))
        {
            let finding = Finding::error(codes::FAB_STACKUP, fact.loc, message);
            out.found(read, at, finding);
        }
        if at == read.board(at)
            && let Some(area) = read.shape(at, fact.value.field("area"))
        {
            regions.push(InForce {
                board: at,
                area,
                layers,
            });
        }
    }
    regions
}

/// Why `target` does not make a stackup.
fn not_made(target: &FabProfile, layers: usize, thickness: Option<i64>) -> Option<String> {
    // A process beyond the standard one has rules of its own (`stack.zap`).
    if target.process.is_some() {
        return None;
    }
    if layers != target.copper_layers {
        return Some(format!(
            "the target makes boards with {} copper layers, this stackup has {layers}",
            target.copper_layers
        ));
    }
    let nominal = target.board_thickness.0;
    let thickness = thickness?;
    // Fabs state the thickness of a finished board within a tenth.
    ((thickness - nominal).abs() > nominal / 10).then(|| {
        let mm = |nm: i64| nm as f64 / 1e6;
        format!(
            "the target makes boards of {} mm, this stackup is {} mm thick",
            mm(nominal),
            mm(thickness)
        )
    })
}

/// The copper layers where a fact lies: of several regions the most, since copper is cut off where its layer ends. `None`
/// where no region is in force.
fn in_force(
    read: &Read<'_, '_>,
    out: &Lowered,
    at: usize,
    fact: &Fact,
    regions: &[InForce],
) -> Option<usize> {
    let board = read.board(at);
    let stated = fact.value.field("area").or_else(|| fact.value.field("shape"));
    let shape = stated
        .and_then(|v| read.shape(at, Some(v)))
        .zip(frame_in(read, out, at, board))
        .and_then(|(shape, frame)| {
            let ring = |c: &zap_geom::poly::Contour| -> Option<Vec<_>> {
                c.points().iter().map(|p| frame.apply_point(*p)).collect()
            };
            let polygons = shape.polygons();
            let rings = polygons
                .iter()
                .flat_map(|p| std::iter::once(p.outer()).chain(p.holes()));
            Shape::from_contours(&rings.map(ring).collect::<Option<Vec<_>>>()?).ok()
        });
    let here =
        |r: &&InForce| r.board == board && shape.as_ref().is_none_or(|s| r.area.intersection(s).area() > 0);
    regions.iter().filter(here).map(|r| r.layers).max()
}

/// A layer as a fact names it.
struct Role<'a> {
    name: &'a str,
    /// The n of `inner(n)` and `near_inner(n)`.
    number: Option<i64>,
}

impl Role<'_> {
    /// `near`, `far` and `near_inner(n)`.
    fn is_of_part(&self) -> bool {
        matches!(self.name, "near" | "far" | "near_inner")
    }

    /// `top`, `bottom` and `inner(n)`.
    fn is_of_board(&self) -> bool {
        matches!(self.name, "top" | "bottom") || self.inner().is_some()
    }

    fn inner(&self) -> Option<i64> {
        self.number.filter(|_| self.name == "inner")
    }
}

impl fmt::Display for Role<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.number {
            Some(n) => write!(f, "{}({n})", self.name),
            None => f.write_str(self.name),
        }
    }
}
/// Whether a fact names a layer that not every board has.
pub(super) fn has_doubtful_role(w: &World<'_>, fact: &Fact) -> bool {
    let mut roles = Vec::new();
    let names = Names::new(w);
    for (_, value) in &fact.value.fields {
        names.of(value, &mut roles);
    }
    roles.iter().any(|r| r.is_of_part() || r.inner().is_some())
}
/// The types whose variants are layers.
struct Names<'w, 'a> {
    w: &'w World<'a>,
    types: [Option<DefId>; 2],
}

impl<'w, 'a> Names<'w, 'a> {
    fn new(w: &'w World<'a>) -> Names<'w, 'a> {
        let types = ["Layer", "LayerSide"].map(|name| w.program.std_def("layers", Space::Value, name));
        Names { w, types }
    }

    /// The layers in a value, whatever holds them.
    fn of(&self, value: &Value, out: &mut Vec<Role<'a>>) {
        match value.plain() {
            Value::Some(of) => self.of(of, out),
            Value::List(items) | Value::Tuple(items) => items.iter().for_each(|v| self.of(v, out)),
            Value::Map(entries) => entries.iter().for_each(|(_, v)| self.of(v, out)),
            Value::Variant { def, index, data } => {
                if self.types.contains(&Some(*def)) {
                    let Some(name) = self.w.variant(*def, *index) else {
                        return;
                    };
                    let number = data.iter().find_map(|(_, v)| match v.plain() {
                        Value::Int(n) => Some(*n),
                        _ => None,
                    });
                    out.push(Role { name, number });
                }
                data.iter().for_each(|(_, v)| self.of(v, out));
            }
            _ => {}
        }
    }
}
/// A fact of a `package` that names a side of the board: the part may be on either.
pub(in super::super) fn of_board_in_part(w: &World<'_>, fact: &Fact) -> Option<Finding> {
    let mut roles = Vec::new();
    let names = Names::new(w);
    for (_, value) in &fact.value.fields {
        names.of(value, &mut roles);
    }
    let role = roles.iter().find(|r| r.is_of_board())?;
    let instead = match role.name {
        "top" => "near".to_owned(),
        "bottom" => "far".to_owned(),
        _ => format!("near_{role}"),
    };
    let message = format!("`{role}` is a layer of the board, and a part may be on either side");
    let finding = Finding::error(codes::LAYER_ROLE, fact.loc, message);
    Some(finding.with_hint(format!("write `{instead}`")))
}
