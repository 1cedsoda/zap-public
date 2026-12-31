//! The footprint of each part and which pin goes onto which pad: the land pattern the design made for it, or the
//! footprint of the project its `package` names, with the pins by the part's own pin-to-pad map (`pads`) or by pad
//! name or path order ([`crate::footprint::assign`]). A part without either gets the placeholder.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::footprint::{Body3d, Options, PinMap, assign, assign_mapped, placeholder};
use crate::mech::FixtureBody;
use zap_base::diag::{Diagnostic, Span};
use zap_model::fast::FastMap;
use zap_model::{Design, NodeKind, Path, Value};

use crate::board::content::key_of;
use crate::board::{Placements, WorldPlacement, codes};

pub use crate::footprint::{Footprint, Pad};

#[cfg(test)]
mod tests;

/// The parameter that selects a part's package (`std::package::Package`).
pub const PACKAGE_PARAM: &str = "package";
/// An optional parameter of a part that overrides the density level for it (`std::package::Density`).
pub const DENSITY_PARAM: &str = "density";
/// An optional parameter of a part with its pin-to-pad map ([`PinMap`]).
pub const PADS_PARAM: &str = "pads";
/// An optional parameter of a part with its body height.
pub const HEIGHT_PARAM: &str = "height";

/// Where footprints come from. By default there are none: every part gets the placeholder.
#[derive(Clone, Debug, Default)]
pub struct Footprints {
    /// What the land patterns follow.
    pub options: Options,
    /// The footprints of the project that a package names (`Fixed("<name>")`), or why one cannot be read.
    pub named: BTreeMap<String, Result<Footprint, String>>,
    /// Stated and imported bodies by part, in place of those of their footprints.
    pub bodies: BTreeMap<Path, Body3d>,
    /// The bodies beside the parts: enclosures, standoffs.
    pub fixtures: Vec<FixtureBody>,
    /// Parts whose land pattern the design itself made, a `package` module. They come first.
    pub parts: BTreeMap<Path, PartFootprint>,
}

impl Footprints {
    /// The footprint `package` names; `None` where the part has no package yet. The diagnostic is detached.
    fn by_name(&self, package: &Value) -> Result<Option<&Footprint>, Diagnostic> {
        let refused = |message: String| {
            Diagnostic::error(crate::footprint::codes::UNKNOWN_PACKAGE, Span::DETACHED, message)
        };
        let (variant, name) = match package {
            Value::Variant { variant, fields, .. } => (variant.as_str(), fields.values().next()),
            _ => ("", None),
        };
        match (variant, name) {
            ("Unspecified", _) => Ok(None),
            ("Fixed", Some(Value::Str(name))) => match self.named.get(name) {
                Some(Ok(footprint)) => Ok(Some(footprint)),
                Some(Err(why)) => Err(refused(format!("the footprint `{name}` cannot be read: {why}"))
                    .with_hint(format!("replace `footprints/{name}.kicad_mod`"))),
                None => Err(refused(format!("the project has no footprint `{name}`"))
                    .with_hint(format!("put `footprints/{name}.kicad_mod` next to `zap.toml`"))),
            },
            _ => Err(refused(format!("the package `{package}` has no land pattern"))),
        }
    }
}
/// The footprint of one part and its pins by pad.
#[derive(Clone, Debug, PartialEq)]
pub struct PartFootprint {
    /// Shared by the parts that have the same one.
    pub footprint: Arc<Footprint>,
    /// The pin on each pad, by pad index (`None`: unconnected pad).
    pub pins: Vec<Option<Path>>,
    /// The pins whose pads the part itself joins, as it states: the shell of a connector, the poles of a switch. The pads of
    /// every other pin are apart until copper joins them.
    pub joined: Vec<Path>,
    /// `footprint` only shows where the part is: it has no package, or one that gives no footprint. Nothing is made
    /// from it.
    pub placeholder: bool,
    /// Rejected packages and pins without a pad, with the instance's path and span.
    pub diagnostics: Vec<Diagnostic>,
}

/// The parameter of a component that names what is bought for it.
const PART_PARAM: &str = "part";

/// Whether the part at `path` names an order number.
pub fn names_part(design: &Design, path: &Path) -> bool {
    let named = design.instance(path).and_then(|i| i.params.get(PART_PARAM));
    matches!(named, Some(zap_model::Value::Struct { .. }))
}

impl PartFootprint {
    /// Whether nobody puts it on the board: it is mechanical, or bare copper, and no part is named that somebody could buy.
    /// It is made with the board and is in no placement file, BOM or assembly stage.
    pub fn is_made_with_board(&self, names_part: bool) -> bool {
        !self.placeholder && (self.footprint.is_mechanical() || !names_part && self.footprint.is_bare())
    }
}

/// The footprint of the part at `path`: what the design made for it, the one its `package` names, else the placeholder
/// for its pin count. A name without a footprint is reported (at the instance); pins that find no pad are a
/// `board.pin_without_pad` error and are not drawn.
pub fn resolve(design: &Design, path: &Path, footprints: &Footprints) -> PartFootprint {
    if let Some(made) = footprints.parts.get(path) {
        let mut made = made.clone();
        if let Some(body) = footprints.bodies.get(path) {
            Arc::make_mut(&mut made.footprint).body = body.clone();
        }
        return made;
    }
    let pins = pins_of(design, path);
    let instance = design.instance(path);
    let span = instance.map_or(zap_base::diag::Span::DETACHED, |i| i.span);
    let mut diagnostics = Vec::new();
    let package = instance.and_then(|i| i.params.get(PACKAGE_PARAM));
    let named = match package.map_or(Ok(None), |package| footprints.by_name(package)) {
        Ok(named) => named,
        Err(mut d) => {
            d.span = span;
            diagnostics.push(d.with_path(path.to_string()));
            None
        }
    };
    let from_package = named.is_some();
    let mut footprint = named.cloned().unwrap_or_else(|| placeholder(pins.len()));
    if let Some(body) = footprints.bodies.get(path) {
        footprint.body = body.clone();
    }
    let map = match instance.and_then(|i| i.params.get(PADS_PARAM)) {
        // The map belongs to the package's pads; the placeholder numbers its pads by pin order instead.
        Some(Value::Str(text)) if from_package => match PinMap::parse(text) {
            Ok(map) => Some(map),
            Err(mut d) => {
                d.span = span;
                diagnostics.push(
                    d.with_path(path.to_string())
                        .with_hint("write one `pin=pad` entry per pin, e.g. `vin=1 gnd=2,5`"),
                );
                None
            }
        },
        _ => None,
    };
    let assignment = match &map {
        Some(map) => {
            let mapped = assign_mapped(&footprint, path, &pins, map);
            if !mapped.unknown_pads.is_empty() || !mapped.unknown_pins.is_empty() {
                let mut parts = Vec::new();
                if !mapped.unknown_pads.is_empty() {
                    parts.push(format!(
                        "pads {} that `{}` does not have",
                        ticked(&mapped.unknown_pads),
                        footprint.name
                    ));
                }
                if !mapped.unknown_pins.is_empty() {
                    parts.push(format!(
                        "pins {} that `{path}` does not have",
                        ticked(&mapped.unknown_pins)
                    ));
                }
                diagnostics.push(
                    Diagnostic::error(
                        crate::footprint::codes::PIN_MAP,
                        span,
                        format!("the pin-to-pad map of `{path}` names {}", parts.join(" and ")),
                    )
                    .with_path(path.to_string())
                    .with_hint("the map must match the part's ports and its package's pad numbers"),
                );
            }
            mapped.assignment
        }
        None => assign(&footprint, &pins),
    };
    if !assignment.unassigned.is_empty() {
        let names: Vec<String> = assignment.unassigned.iter().map(|p| format!("`{p}`")).collect();
        diagnostics.push(
            Diagnostic::error(
                codes::PIN_WITHOUT_PAD,
                span,
                format!(
                    "footprint `{}` of `{path}` has no pad for {}",
                    footprint.name,
                    names.join(", ")
                ),
            )
            .with_path(path.to_string())
            .with_hint("choose a package with enough pads, or one whose pads are named after the pins"),
        );
    }
    PartFootprint {
        footprint: Arc::new(footprint),
        placeholder: !from_package,
        pins: assignment.pads,
        joined: Vec::new(),
        diagnostics,
    }
}

/// A part of the board with its footprint and its place.
#[derive(Clone, Debug)]
pub struct PartAt<'a> {
    pub path: &'a Path,
    /// `None` while it has no placement.
    pub world: Option<WorldPlacement>,
    pub part: PartFootprint,
    /// The key of the content of its footprint.
    pub footprint_key: u128,
}

/// The parts of `design` that go on the board, in path order.
pub fn parts_at<'a>(design: &'a Design, placements: &Placements, footprints: &Footprints) -> Vec<PartAt<'a>> {
    let on_board = design.instances().keys().filter(|path| design.is_on_board(path));
    parts_of(design, on_board, placements, footprints)
}

/// Those of [`parts_at`] that `paths` names, in the order it does.
pub fn parts_of<'a>(
    design: &'a Design,
    paths: impl IntoIterator<Item = &'a Path>,
    placements: &Placements,
    footprints: &Footprints,
) -> Vec<PartAt<'a>> {
    // By address: every footprint seen stays alive in `out`, so no address is used twice.
    let mut keys: FastMap<*const Footprint, u128> = FastMap::default();
    let on_board = paths.into_iter().filter(|path| design.is_on_board(path));
    let mut out = Vec::new();
    for path in on_board {
        let part = resolve(design, path, footprints);
        let footprint_key = *keys
            .entry(Arc::as_ptr(&part.footprint))
            .or_insert_with(|| key_of(&*part.footprint));
        out.push(PartAt {
            path,
            world: placements.world(path),
            part,
            footprint_key,
        });
    }
    out
}
/// What is wrong with the footprints of the parts of a design, in path order: every finding of [`resolve`]. A part
/// without a package is none; only manufacturing it is ([`undecided`]).
pub fn findings(design: &Design, footprints: &Footprints) -> Vec<Diagnostic> {
    let parts = design
        .instances()
        .iter()
        .filter(|(path, _)| design.is_on_board(path));
    parts
        .flat_map(|(path, _)| resolve(design, path, footprints).diagnostics)
        .collect()
}

/// A part that is to be manufactured has no footprint.
pub fn undecided(design: &Design, path: &Path) -> Diagnostic {
    let span = design
        .instance(path)
        .map_or(zap_base::diag::Span::DETACHED, |i| i.span);
    Diagnostic::error(
        crate::footprint::codes::UNSPECIFIED,
        span,
        format!("part `{path}` has no footprint, so nothing can be manufactured for it"),
    )
    .with_path(path.to_string())
    .with_hint("choose its `package`")
}
fn ticked(items: &[String]) -> String {
    items
        .iter()
        .map(|i| format!("`{i}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The pins of the part at `path`, in path order: a range scan of the nodes below it (paths sort directly
/// before everything below them), not a scan of the whole design.
pub fn pins_of(design: &Design, path: &Path) -> Vec<Path> {
    design
        .nodes()
        .range(path.clone()..)
        .take_while(|(p, _)| p.starts_with(path))
        .filter(|(_, node)| node.kind == NodeKind::Pin && node.scope == *path)
        .map(|(pin, _)| pin.clone())
        .collect()
}
