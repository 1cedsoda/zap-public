//! The stackups of the board, its regions, bends and fold states (spec sections 12.2 and 12.5) as the stackup model of
//! the geometry kernel.

use std::collections::BTreeMap;

use zap_base::diag::Severity;
use zap_base::num::{Nm, round::round_f64_to_i64};
use zap_geom::layers::{CopperUse, CopperWeight, Side};
use zap_geom::stack::{
    self, Bend, BendUse, BoardStack, FoldState, LayerStack, Material, MaterialPoint, Region, SheetKind,
    StackBuilder, StackKind, Stiffener, StiffenerMaterial, library,
};

use super::super::query::facts::{Fact, Identity};
use super::super::query::fragment::Finding;
use super::super::query::geometry::nanometres;
use super::super::query::value::{Struct, Value};
use super::read::{Fields, Read};
use super::{Lowered, codes};

/// Solder mask of a stackup that states no coverlay.
const MASK: Nm = Nm(20_000);
/// The frequency at which `er` of a stackup layer holds.
const ER_HZ: u64 = 1_000_000_000;

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let board = read.main_board();
    let here = |module: &'static str, name: &'static str| {
        let mut found: Vec<&Fact> = read
            .facts(module, name)
            .filter(|(at, _)| *at == board)
            .map(|(_, f)| f)
            .collect();
        // The first region in the text is the root.
        found.sort_by_key(|f| {
            let span = f.loc.span(read.w.program);
            (span.file, span.start)
        });
        found
    };
    let mut board_stack = BoardStack::default();
    let mut stated: BTreeMap<String, &Fact> = BTreeMap::new();
    for fact in here("layout", "StackupRegion") {
        let name = name_of(fact, "region", board_stack.regions.len());
        let Some(region) = region(read, out, board, fact, &name) else {
            continue;
        };
        stated.insert(name, fact);
        out.statements.regions.push(read.element(board, fact));
        board_stack.regions.push(region);
    }
    for fact in here("layout", "Bend") {
        let name = name_of(fact, "bend", board_stack.bends.len());
        let Some(bend) = bend(read, board, fact, &name) else {
            continue;
        };
        stated.insert(name, fact);
        out.statements.bends.push(read.element(board, fact));
        board_stack.bends.push(bend);
    }
    for fact in here("layout", "FoldState") {
        let Some(Value::Str(name)) = fact.value.field("name").map(Value::plain) else {
            continue;
        };
        let mut angles = BTreeMap::new();
        for (bend, angle) in texts(fact.value.field("angles")) {
            if !board_stack.bends.iter().any(|b| b.name == bend) {
                let message = format!("the board has no bend `{bend}`");
                let hint = "a bend has the name of its `let`";
                let finding = Finding::error(codes::BEND_UNKNOWN, fact.loc, message);
                out.found(read, board, finding.with_hint(hint));
            } else if let Some(angle) = read.angle(board, Some(&angle)) {
                angles.insert(bend, angle);
            }
        }
        board_stack.states.push((name.to_string(), FoldState::At(angles)));
    }
    // Without a target nobody else looks at them; what a fab does not make is found by the rules over the board.
    for found in board_stack.check(None).unwrap_or_default() {
        // Overlaps are reported with both statements where the areas are read.
        if found.code == stack::codes::REGION_OVERLAP {
            continue;
        }
        let Some(fact) = found.path.as_ref().and_then(|p| stated.get(p.as_str())) else {
            continue;
        };
        let mut finding = Finding::error(found.code, fact.loc, found.message);
        if found.severity == Severity::Warning {
            finding = finding.with_severity(Severity::Warning);
        }
        out.found(read, board, finding);
    }
    out.regions = board_stack;
}

/// The name of a `let`, else one by the position among the statements of a kind.
fn name_of(fact: &Fact, what: &str, index: usize) -> String {
    match &fact.identity {
        Identity::Named(name) => name.to_string(),
        Identity::Site(_) => format!("{what} {}", index + 1),
    }
}

/// The entries of a map with texts as keys.
fn texts(map: Option<&Value>) -> Vec<(String, Value)> {
    let entries = map.and_then(Value::elements).unwrap_or_default();
    entries
        .into_iter()
        .map(|(key, value)| (key.to_string().trim_matches('"').to_owned(), value))
        .collect()
}

fn region(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, name: &str) -> Option<Region> {
    let field = |of| fact.value.field(of);
    let Some(Value::Struct(stack)) = field("stack").map(Value::plain) else {
        return None;
    };
    let stack = layer_stack(read, at, stack)?;
    let mut region = Region::new(name, stack, read.shape(at, field("area"))?);
    for (from, to) in texts(field("layers")) {
        let position = |name: &str| name.strip_prefix('L')?.parse::<usize>().ok()?.checked_sub(1);
        match to_text(&to).and_then(|to| Some((position(&from)?, position(&to)?))) {
            Some((from, to)) => {
                region.layers.insert(from, to);
            }
            None => {
                let message = "a layer map names copper layers as `L1`, `L2`, .. of the two stackups";
                let finding = Finding::error(stack::codes::LAYER_MAP, fact.loc, message);
                out.found(read, at, finding);
            }
        }
    }
    for (_, value) in field("stiffeners").and_then(Value::elements).unwrap_or_default() {
        if let Value::Struct(of) = value.plain() {
            region.stiffeners.push(Stiffener {
                side: side(read, of.field("side")),
                area: read.shape(at, of.field("area"))?,
                material: match read.variant(of.field("material")?)? {
                    "polyimide" => StiffenerMaterial::Polyimide,
                    "steel" => StiffenerMaterial::Steel,
                    _ => StiffenerMaterial::Fr4,
                },
                thickness: read.length(at, of.field("thickness"))?,
            });
        }
    }
    Some(region)
}

fn to_text(value: &Value) -> Option<String> {
    match value.plain() {
        Value::Str(text) => Some(text.to_string()),
        _ => None,
    }
}

pub(super) fn side(read: &Read<'_, '_>, value: Option<&Value>) -> Side {
    match value.and_then(|v| read.variant(v)) {
        Some("top") => Side::Top,
        _ => Side::Bottom,
    }
}

fn bend(read: &Read<'_, '_>, at: usize, fact: &Fact, name: &str) -> Option<Bend> {
    let field = |of| fact.value.field(of);
    Some(Bend {
        name: name.to_owned(),
        from: read.point(at, field("from"))?,
        to: read.point(at, field("to"))?,
        radius: read.length(at, field("radius"))?,
        angle: read.angle(at, field("angle"))?,
        usage: match field("usage").and_then(|v| read.variant(v)) {
            Some("dynamic") => BendUse::Dynamic,
            _ => BendUse::Static,
        },
    })
}

/// A value of `std::layers::Stackup` with materials and presses.
fn layer_stack(read: &Read<'_, '_>, at: usize, of: &Struct) -> Option<LayerStack> {
    let layers = of.field("layers").and_then(Value::elements)?;
    let layers: Vec<_> = layers.iter().filter_map(|(_, l)| read.data(l)).collect();
    let flex = matches!(of.field("flex").map(Value::plain), Some(Value::Bool(true)));
    let build_up = match of.field("build_up").map(Value::plain) {
        Some(Value::Int(n)) => usize::try_from(*n).unwrap_or(0),
        _ => 0,
    };
    let kind = if flex { StackKind::Flex } else { StackKind::Rigid };
    let copper = layers.iter().filter(|(name, _)| *name == "copper").count();
    let name = read
        .constant_name(of, false)
        .or_else(|| read.constant_name(of, true))
        .unwrap_or_else(|| format!("{}{copper}", if flex { "Flex" } else { "Rigid" }));
    let mask = |b: StackBuilder| {
        let green = library::material("Green").unwrap_or_else(|| Material::new("Green", Vec::new(), None));
        b.cover(SheetKind::Mask, green, MASK)
    };
    let covers = |layer: Option<&(&str, &Fields)>| layer.is_some_and(|(name, _)| *name == "coverlay");
    let mut b = StackBuilder::new(name, kind);
    if !covers(layers.first()) {
        b = mask(b);
    }
    let mut copper_seen = 0;
    for (layer, data) in &layers {
        let field = |name: &str| {
            data.iter()
                .find(|(n, _)| n.as_deref() == Some(name))
                .map(|(_, v)| v)
        };
        let thickness = field(if *layer == "copper" { "weight" } else { "thickness" });
        let thickness = thickness.and_then(nanometres)?;
        if *layer == "copper" {
            copper_seen += 1;
            let outer = copper_seen == 1 || copper_seen == copper;
            let use_ = if outer {
                CopperUse::Signal
            } else {
                CopperUse::Mixed
            };
            b = b.copper(weight(thickness), use_, thickness);
            continue;
        }
        let er = field("er").and_then(|v| read.quantity(at, v)?.single());
        let er_milli = er.and_then(|er| round_f64_to_i64(er.to_f64() * 1e3));
        let er_milli = er_milli.and_then(|er| u32::try_from(er).ok());
        let stated = field("name").and_then(to_text);
        let material = material(stated.as_deref().unwrap_or("Coverlay"), er_milli);
        b = match *layer {
            "coverlay" => b.cover(SheetKind::Coverlay, material, thickness),
            "prepreg" => b.sheet(SheetKind::Prepreg, material, thickness),
            "build_up" => b.sheet(SheetKind::BuildUp, material, thickness),
            "bondply" => b.sheet(SheetKind::Bondply, material, thickness),
            "core" if !flex => b.sheet(SheetKind::Core, material, thickness),
            _ => b.sheet(SheetKind::FlexCore, material, thickness),
        };
    }
    if !covers(layers.last()) {
        b = mask(b);
    }
    Some(b.sequential(build_up))
}

/// The foil a finished thickness comes from: that of the common weights, else by 35 µm for an ounce.
fn weight(thickness: Nm) -> CopperWeight {
    match thickness.0 {
        11_000..=13_000 => CopperWeight(333),
        15_000..=18_000 => CopperWeight::HALF_OZ,
        30_000..=36_000 => CopperWeight::ONE_OZ,
        65_000..=72_000 => CopperWeight::TWO_OZ,
        t => CopperWeight(u32::try_from(t.max(0) / 35).unwrap_or(u32::MAX)),
    }
}

/// The material of the kernel's library where the stated permittivity is its own, with the source of its values.
fn material(name: &str, er_milli: Option<u32>) -> Material {
    let known = [name.to_owned(), format!("Pp{name}")]
        .iter()
        .find_map(|n| library::material(n))
        .or_else(|| {
            let mut names = library::material_names().into_iter();
            names
                .find(|n| n.eq_ignore_ascii_case(name))
                .and_then(library::material)
        });
    let Some(er_milli) = er_milli else {
        return known.unwrap_or_else(|| Material::new(name, Vec::new(), None));
    };
    known
        .filter(|m| m.points().iter().any(|p| p.er_milli == er_milli))
        .unwrap_or_else(|| {
            let point = MaterialPoint {
                hz: ER_HZ,
                er_milli,
                loss_ppm: None,
            };
            Material::new(name, vec![point], None)
        })
}
