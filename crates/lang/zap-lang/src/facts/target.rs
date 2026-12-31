//! The profile of a fab as the value of `std::fab::FabProfile` that a rule reads.

use std::sync::Arc;

use zap_base::num::Nm;
use zap_geom::layers::FabProfile;
use zap_geom::stack::{self, StackFab};

use super::super::program::Space;
use super::super::query::geometry::metres;
use super::super::query::value::{Struct, Value};
use super::super::query::world::World;

/// The lengths of a profile by the names of `std::fab`.
macro_rules! lengths {
    ($($field:ident),* $(,)?) => {
        fn lengths(of: &FabProfile) -> Vec<(&'static str, Nm)> {
            vec![$((stringify!($field), of.$field)),*]
        }
    };
}
lengths!(
    board_thickness,
    min_track,
    min_clearance,
    min_drill,
    min_annular_ring,
    min_via_drill,
    min_via_annular_ring,
    min_hole_to_hole,
    min_via_hole_to_hole,
    min_hole_to_copper,
    min_edge_clearance,
    mask_expansion,
    min_mask_sliver,
    min_silk_width,
    min_silk_to_pad,
    min_silk_gap,
    track,
    clearance,
    via_drill,
    via_diameter,
);

/// The names of `std::fab::FabProcess` with the processes they stand for.
const PROCESSES: [(&str, &StackFab); 5] = [
    ("jlcpcb_hdi", &stack::JLCPCB_HDI),
    ("jlcpcb_flex", &stack::JLCPCB_FLEX),
    ("eurocircuits_hdi_pool", &stack::EUROCIRCUITS_HDI_POOL),
    ("oshpark_flex", &stack::OSHPARK_FLEX),
    ("multicb_rigid_flex", &stack::MULTICB_RIGID_FLEX),
];

/// The limits of a process; `None` for `standard`.
pub(super) fn process(name: &str) -> Option<&'static StackFab> {
    PROCESSES.iter().find(|(n, _)| *n == name).map(|(_, fab)| *fab)
}
/// The maker as an `Option<Provider>`.
fn maker(w: &World<'_>, name: Option<&str>) -> Option<Value> {
    let Some(name) = name else {
        return Some(Value::None);
    };
    let def = w.program.std_def("fab", Space::Value, "Provider")?;
    let (_, variants) = w.signatures.enums.get(&def)?;
    let of = |name: &str| variants.iter().position(|v| v.name == name);
    let (index, data) = match of(name).filter(|_| name != "Custom") {
        Some(index) => (index, Vec::new()),
        None => (
            of("Custom")?,
            vec![(Some("name".into()), Value::Str(name.into()))],
        ),
    };
    Some(Value::Some(Arc::new(Value::Variant {
        def,
        index: u32::try_from(index).ok()?,
        data: data.into(),
    })))
}
/// The profile as a value of `std::fab::FabProfile`.
pub(super) fn value(w: &World<'_>, of: &FabProfile) -> Option<Value> {
    let def = w.program.std_def("fab", Space::Value, "FabProfile")?;
    let layers = i64::try_from(of.copper_layers).ok()?;
    let mut fields = vec![("copper_layers".into(), Value::Int(layers))];
    fields.extend(lengths(of).into_iter().map(|(name, v)| (name.into(), metres(v))));
    let process = of.process.as_deref();
    let known = PROCESSES.iter().find(|(_, fab)| Some(*fab) == process);
    let name = known.map_or("standard", |(name, _)| *name);
    let processes = w.program.std_def("fab", Space::Value, "FabProcess")?;
    let (_, variants) = w.signatures.enums.get(&processes)?;
    let process = Value::Variant {
        def: processes,
        index: u32::try_from(variants.iter().position(|v| v.name == name)?).ok()?,
        data: Arc::from([]),
    };
    fields.push(("process".into(), process));
    fields.push(("maker".into(), maker(w, of.maker.as_deref())?));
    Some(Value::Struct(Arc::new(Struct {
        def,
        fields,
        site: None,
        call: None,
    })))
}
