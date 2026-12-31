//! A board of regions, each with its own stackup, and the lines it is bent along.

use std::collections::{BTreeMap, BTreeSet};

use crate::layers::Side;
use crate::poly::{PolyError, Shape, clearance_violation};
use zap_base::diag::Diagnostic;
use zap_base::num::{Angle, Nm, Point2, math};

use super::check::{describe, error, limited, mm, ratio, warning};
use super::{
    FoldState, LayerStack, PlacedVia, Span, StackFab, StackKind, TOLERANCE, check_stack, check_vias, codes,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StiffenerMaterial {
    Polyimide,
    Fr4,
    Steel,
}

impl StiffenerMaterial {
    pub fn name(self) -> &'static str {
        match self {
            StiffenerMaterial::Polyimide => "polyimide",
            StiffenerMaterial::Fr4 => "FR4",
            StiffenerMaterial::Steel => "steel",
        }
    }
}

/// A plate glued to one face of a flexible region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stiffener {
    pub side: Side,
    pub area: Shape,
    pub material: StiffenerMaterial,
    pub thickness: Nm,
}

/// A part of the board with one stackup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub name: String,
    pub stack: LayerStack,
    pub area: Shape,
    /// Which copper of the board (a position in the first region's stackup) each copper position of this
    /// one continues. Empty: the same positions, which needs as many layers. Not read for the first region.
    pub layers: BTreeMap<usize, usize>,
    pub stiffeners: Vec<Stiffener>,
}

impl Region {
    pub fn new(name: impl Into<String>, stack: LayerStack, area: Shape) -> Region {
        Region {
            name: name.into(),
            stack,
            area,
            layers: BTreeMap::new(),
            stiffeners: Vec::new(),
        }
    }

    /// Continues the board's copper `to` with this region's copper `from`, for each pair.
    #[must_use]
    pub fn continuing(mut self, pairs: impl IntoIterator<Item = (usize, usize)>) -> Region {
        self.layers.extend(pairs);
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BendUse {
    /// Bent when it is installed, then left alone.
    #[default]
    Static,
    /// Bent again and again in use.
    Dynamic,
}

/// A bend across a flexible region. The line is the middle of the bent strip.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Bend {
    pub name: String,
    pub from: Point2,
    pub to: Point2,
    /// Of the inner face.
    pub radius: Nm,
    /// How far the side away from the first region turns: positive towards the top, at most half a turn
    /// either way.
    pub angle: Angle,
    pub usage: BendUse,
}

/// Something with copper on one layer of the board (a position in the first region's stackup).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub layer: usize,
    pub shape: Shape,
}

/// The regions of a board and its bends. The first region is the root: its copper positions name the
/// board's layers, and it stays in place when the board is folded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardStack {
    pub regions: Vec<Region>,
    pub bends: Vec<Bend>,
    /// The positions the board is folded into, by name.
    pub states: Vec<(String, FoldState)>,
}

/// The flat strip a bend curves.
#[derive(Clone, Debug)]
pub(super) struct BendStrip {
    /// Index in [`BoardStack::bends`].
    pub bend: usize,
    /// Index in [`BoardStack::regions`].
    pub region: usize,
    pub shape: Shape,
    /// A point of the line, in nanometres.
    pub origin: [f64; 2],
    /// Along the line and across it (to its left).
    pub along: [f64; 2],
    pub across: [f64; 2],
    pub line: f64,
    /// Across the line: the length of the neutral fibre.
    pub length: f64,
}

impl BendStrip {
    /// The rectangle between two distances across the line, a little longer than the line.
    pub fn band(&self, near: f64, far: f64) -> Result<Shape, PolyError> {
        let slack = TOLERANCE.0 as f64;
        let corner = |along: f64, across: f64| {
            let at = |i: usize| self.origin[i] + self.along[i] * along + self.across[i] * across;
            Point2::new(round(at(0)), round(at(1)))
        };
        Shape::polygon(&[
            corner(-slack, near),
            corner(self.line + slack, near),
            corner(self.line + slack, far),
            corner(-slack, far),
        ])
    }
}

/// Rounded to a nanometre; what no coordinate can hold goes to the end of the range, where the polygon
/// kernel refuses it.
pub(super) fn round(x: f64) -> Nm {
    Nm(zap_base::num::round::round_f64_to_i64(x).unwrap_or(if x < 0.0 { i64::MIN } else { i64::MAX }))
}

/// In radians, with its sign (`Angle::to_radians_f64` maps into one positive turn).
pub(super) fn radians(angle: Angle) -> f64 {
    angle.0 as f64 * (core::f64::consts::PI / 180_000_000.0)
}

impl BoardStack {
    /// The state called `name`: a stated one, or `flat` or `bent`.
    pub fn state(&self, name: &str) -> Option<FoldState> {
        let stated = self
            .states
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| s.clone());
        stated.or(match name {
            "flat" => Some(FoldState::Flat),
            "bent" => Some(FoldState::Bent),
            _ => None,
        })
    }
    /// The board's copper position that copper of a region continues.
    pub fn board_layer(&self, region: usize, position: usize) -> Option<usize> {
        let r = self.regions.get(region)?;
        if position >= r.stack.copper_count() {
            return None;
        }
        if region == 0 || r.layers.is_empty() {
            return Some(position);
        }
        r.layers.get(&position).copied()
    }

    /// The copper position of a region that continues the board's copper `layer`; `None` if the region does
    /// not have that layer.
    pub fn region_layer(&self, region: usize, layer: usize) -> Option<usize> {
        (0..self.regions.get(region)?.stack.copper_count())
            .find(|p| self.board_layer(region, *p) == Some(layer))
    }

    /// The pairs of copper positions of two regions between which copper runs on.
    pub fn continuous(&self, a: usize, b: usize) -> Vec<(usize, usize)> {
        let copper = self.regions.get(a).map_or(0, |r| r.stack.copper_count());
        (0..copper)
            .filter_map(|p| Some((p, self.region_layer(b, self.board_layer(a, p)?)?)))
            .collect()
    }

    /// The region at a point; of two that touch there the first.
    pub fn region_at(&self, p: Point2) -> Option<usize> {
        self.regions.iter().position(|r| r.area.contains(p))
    }

    /// How far the bottom face of a region lies above that of the first one, so that the copper they share
    /// is level.
    pub fn offset(&self, region: usize) -> Nm {
        let level = || {
            let r = self.regions.get(region)?;
            let root = self.regions.first()?;
            let position = (0..r.stack.copper_count()).find(|p| self.board_layer(region, *p).is_some())?;
            let here = elevation(&r.stack, position)?;
            elevation(&root.stack, self.board_layer(region, position)?)?.checked_sub(here)
        };
        level().unwrap_or(Nm::ZERO)
    }

    /// The strip of a bend; `None` if its middle is in no flexible region or the line has no length.
    pub(super) fn strip(&self, index: usize) -> Result<Option<BendStrip>, PolyError> {
        let Some(bend) = self.bends.get(index) else {
            return Ok(None);
        };
        let middle = bend.from.midpoint(bend.to);
        let region = self
            .regions
            .iter()
            .position(|r| r.stack.kind == StackKind::Flex && r.area.contains(middle));
        let Some(region) = region else {
            return Ok(None);
        };
        let from = [bend.from.x.0 as f64, bend.from.y.0 as f64];
        let d = [bend.to.x.0 as f64 - from[0], bend.to.y.0 as f64 - from[1]];
        let line = math::hypot(d[0], d[1]);
        if line < 1.0 {
            return Ok(None);
        }
        let along = [d[0] / line, d[1] / line];
        let thickness = self.regions[region].stack.body_thickness().0 as f64;
        let mut strip = BendStrip {
            bend: index,
            region,
            shape: Shape::empty(),
            origin: from,
            along,
            across: [-along[1], along[0]],
            line,
            length: radians(bend.angle).abs() * (bend.radius.0 as f64 + thickness / 2.0),
        };
        strip.shape = strip.band(-strip.length / 2.0, strip.length / 2.0)?;
        Ok(Some(strip))
    }

    /// Where no hole goes: the bends, and the strip of the rigid part beside a flexible one, each with the distance
    /// `fab` keeps ([`BoardStack::check_vias`]).
    pub fn closed_to_holes(&self, fab: Option<&StackFab>) -> Result<Vec<Shape>, PolyError> {
        let flex = fab.and_then(|f| f.flex.as_ref());
        let mut out = Vec::new();
        for (i, bend) in self.bends.iter().enumerate() {
            let Some(strip) = self.strip(i)? else { continue };
            let distance = flex.map_or(Nm::ZERO, |f| f.hole_to(bend.usage).value);
            out.push(strip.shape.grow(distance, TOLERANCE)?);
        }
        if let Some(limit) = flex.and_then(|f| f.hole_to_flex) {
            for region in self.regions.iter().filter(|r| r.stack.kind == StackKind::Flex) {
                out.push(region.area.grow(limit.value, TOLERANCE)?.difference(&region.area));
            }
        }
        Ok(out)
    }

    /// Findings about the regions, their layer maps, stiffeners and bends, and about each stackup against
    /// what `fab` makes.
    pub fn check(&self, fab: Option<&StackFab>) -> Result<Vec<Diagnostic>, PolyError> {
        let mut out = Vec::new();
        for (i, region) in self.regions.iter().enumerate() {
            out.extend(
                check_stack(&region.stack, fab)
                    .into_iter()
                    .map(|d| d.with_path(region.name.clone())),
            );
            self.check_map(i, &mut out);
            for other in &self.regions[..i] {
                if region.area.overlaps(&other.area) {
                    out.push(error(
                        codes::REGION_OVERLAP,
                        &region.name,
                        format!("the regions `{}` and `{}` overlap", other.name, region.name),
                    ));
                }
            }
        }
        if let Some(fab) = fab {
            self.check_flex_offer(fab, &mut out);
        }
        self.check_bends(fab, &mut out)?;
        Ok(out)
    }

    fn check_map(&self, index: usize, out: &mut Vec<Diagnostic>) {
        let (Some(region), Some(root)) = (self.regions.get(index), self.regions.first()) else {
            return;
        };
        if index == 0 {
            return;
        }
        let (here, there) = (region.stack.copper_count(), root.stack.copper_count());
        let mut faults = Vec::new();
        let mut fault = |text: String| faults.push(error(codes::LAYER_MAP, &region.name, text));
        if region.layers.is_empty() && here != there {
            fault(format!(
                "`{}` has {here} copper layers and `{}` has {there}; a layer map has to say which continue",
                region.name, root.name
            ));
        }
        let mut last = None;
        for (&from, &to) in &region.layers {
            if from >= here || to >= there {
                fault(format!(
                    "the layer map of `{}` joins copper {} to copper {}, but there are {here} and {there} layers",
                    region.name,
                    from + 1,
                    to + 1
                ));
            } else if last.is_some_and(|l| l >= to) {
                fault(format!(
                    "the layer map of `{}` puts {} on {}, which is not below the layer before it",
                    region.name,
                    region.stack.copper_name(from),
                    root.stack.copper_name(to)
                ));
            }
            last = Some(to);
        }
        if !faults.is_empty() {
            out.append(&mut faults);
            return;
        }
        // A flexible part is the flexible core of the rigid one, laid bare.
        if region.stack.kind == StackKind::Flex && root.stack.kind == StackKind::Rigid {
            for gap in 0..here.saturating_sub(1) {
                let (Some(a), Some(b)) = (self.board_layer(index, gap), self.board_layer(index, gap + 1))
                else {
                    continue;
                };
                let shared = b == a + 1
                    && region
                        .stack
                        .gap(gap)
                        .iter()
                        .map(|s| (s.kind, &s.material))
                        .collect::<Vec<_>>()
                        == root
                            .stack
                            .gap(a)
                            .iter()
                            .map(|s| (s.kind, &s.material))
                            .collect::<Vec<_>>();
                if !shared && a < there && b < there {
                    out.push(warning(
                        codes::FLEX_CORE,
                        &region.name,
                        format!(
                            "`{}` continues {} of `{}`, but the sheet between them there is not the one of the flexible part",
                            region.name,
                            root.stack.span_name(Span::new(a, b)),
                            root.name
                        ),
                    ));
                }
            }
        }
    }

    fn check_flex_offer(&self, fab: &StackFab, out: &mut Vec<Diagnostic>) {
        let kinds: BTreeSet<StackKind> = self.regions.iter().map(|r| r.stack.kind).collect();
        let Some(flex) = &fab.flex else {
            return;
        };
        if kinds.len() > 1 && !flex.rigid_flex.value {
            let name = self.regions.first().map_or("", |r| r.name.as_str());
            out.push(limited(
                error(
                    codes::FAB_STACKUP,
                    name,
                    "the board has rigid and flexible regions, which this process does not combine"
                        .to_owned(),
                ),
                fab,
                flex.rigid_flex.source,
            ));
        }
        for region in &self.regions {
            for s in &region.stiffeners {
                let option = flex.stiffeners.iter().find(|o| o.material == s.material);
                let text = format!("a {} stiffener of {}", s.material.name(), mm(s.thickness));
                match option {
                    None => out.push(limited(
                        error(
                            codes::FAB_STIFFENER,
                            &region.name,
                            format!("{text}: the fab has none of this material"),
                        ),
                        fab,
                        flex.layers.source,
                    )),
                    Some(o) if !o.thickness.value.offers(s.thickness) => out.push(limited(
                        error(
                            codes::FAB_STIFFENER,
                            &region.name,
                            format!("{text}: the fab does not have this thickness"),
                        ),
                        fab,
                        o.thickness.source,
                    )),
                    Some(_) => {}
                }
            }
        }
    }

    fn check_bends(&self, fab: Option<&StackFab>, out: &mut Vec<Diagnostic>) -> Result<(), PolyError> {
        let mut strips: Vec<BendStrip> = Vec::new();
        for (i, bend) in self.bends.iter().enumerate() {
            if bend.angle.0 == 0 || bend.angle.0.unsigned_abs() > 180_000_000 {
                out.push(error(
                    codes::BEND_RADIUS,
                    &bend.name,
                    "a bend turns by more than 0 and at most 180 degrees".to_owned(),
                ));
                continue;
            }
            if bend.radius.0 < 0 {
                out.push(error(
                    codes::BEND_RADIUS,
                    &bend.name,
                    "a bend radius is not negative".to_owned(),
                ));
                continue;
            }
            let Some(strip) = self.strip(i)? else {
                out.push(error(
                    codes::BEND_REGION,
                    &bend.name,
                    "the middle of the bend line is in no flexible region".to_owned(),
                ));
                continue;
            };
            let region = &self.regions[strip.region];
            check_radius(fab, bend, region, out);
            let own = region.area.grow(TOLERANCE, TOLERANCE)?;
            for other in self
                .regions
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != strip.region)
            {
                if strip
                    .shape
                    .intersection(&other.1.area)
                    .difference(&own)
                    .is_empty()
                {
                    continue;
                }
                out.push(error(
                    codes::BEND_REGION,
                    &bend.name,
                    format!(
                        "the bent strip, {} wide, reaches into the region `{}`",
                        mm(round(strip.length)),
                        other.1.name
                    ),
                ));
            }
            for s in region.stiffeners.iter().filter(|s| s.area.overlaps(&strip.shape)) {
                out.push(error(
                    codes::BEND_KEEPOUT,
                    &bend.name,
                    format!("a {} stiffener lies in the bend", s.material.name()),
                ));
            }
            for other in strips.iter().filter(|o| o.shape.overlaps(&strip.shape)) {
                out.push(error(
                    codes::BEND_REGION,
                    &bend.name,
                    format!(
                        "the bent strip overlaps that of `{}`",
                        self.bends[other.bend].name
                    ),
                ));
            }
            strips.push(strip);
        }
        // Overlapping strips make no parts to fold; they are reported already.
        if out.iter().all(|d| d.code != codes::BEND_REGION) {
            out.extend(self.fold(&super::FoldState::Bent)?.faults);
        }
        Ok(())
    }

    /// Findings about copper on layers its region does not have.
    pub fn check_copper(&self, copper: &[Named]) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        for c in copper {
            for (i, region) in self.regions.iter().enumerate() {
                if self.region_layer(i, c.layer).is_none() && c.shape.overlaps(&region.area) {
                    out.push(self.missing_layer(&c.name, "copper", c.layer, region));
                }
            }
        }
        out
    }

    fn missing_layer(&self, name: &str, what: &str, layer: usize, region: &Region) -> Diagnostic {
        let root = self
            .regions
            .first()
            .map_or_else(String::new, |r| r.stack.copper_name(layer));
        error(
            codes::LAYER_REGION,
            name,
            format!(
                "{what} on {root}, a layer the region `{}` does not have",
                region.name
            ),
        )
    }

    /// Findings about vias, whose spans are positions of the board: that their region has the layers, that
    /// its stackup and `fab` can make them, and that they keep out of bends and off the flexible part's edge.
    pub fn check_vias(
        &self,
        fab: Option<&StackFab>,
        vias: &[PlacedVia],
    ) -> Result<Vec<Diagnostic>, PolyError> {
        let mut out = Vec::new();
        let mut by_region: BTreeMap<usize, Vec<PlacedVia>> = BTreeMap::new();
        for via in vias {
            let Some(index) = self.region_at(via.at) else {
                out.push(error(
                    codes::LAYER_REGION,
                    &via.name,
                    "the via lies outside every region".to_owned(),
                ));
                continue;
            };
            let region = &self.regions[index];
            let mut local = via.clone();
            let mut missing = None;
            let mut map = |layer: &mut usize| match self.region_layer(index, *layer) {
                Some(p) => *layer = p,
                None => missing = missing.or(Some(*layer)),
            };
            map(&mut local.style.span.top);
            map(&mut local.style.span.bottom);
            for b in &mut local.style.backdrill {
                map(&mut b.to);
            }
            if let Some(layer) = missing {
                out.push(self.missing_layer(&via.name, "a via", layer, region));
                continue;
            }
            by_region.entry(index).or_default().push(local);
        }
        for (index, vias) in &by_region {
            out.extend(check_vias(&self.regions[*index].stack, fab, vias));
        }
        let holes = vias
            .iter()
            .map(|v| {
                Ok((
                    v.name.as_str(),
                    Shape::circle_covering(v.at, Nm(v.style.diameter.0.max(2) / 2), TOLERANCE)?,
                ))
            })
            .collect::<Result<Vec<_>, PolyError>>()?;
        self.keep_out_of_bends(fab, "a via", &holes, &mut out)?;
        self.keep_off_flex(fab, vias, &mut out)?;
        Ok(out)
    }

    /// Findings about pads in or too close to a bend, with the distances of [`BoardStack::check_vias`].
    pub fn check_pads(&self, fab: Option<&StackFab>, pads: &[Named]) -> Result<Vec<Diagnostic>, PolyError> {
        let mut out = self.check_copper(pads);
        let shapes: Vec<(&str, Shape)> = pads.iter().map(|p| (p.name.as_str(), p.shape.clone())).collect();
        self.keep_out_of_bends(fab, "a pad", &shapes, &mut out)?;
        Ok(out)
    }

    fn keep_out_of_bends(
        &self,
        fab: Option<&StackFab>,
        what: &str,
        items: &[(&str, Shape)],
        out: &mut Vec<Diagnostic>,
    ) -> Result<(), PolyError> {
        for (i, bend) in self.bends.iter().enumerate() {
            let Some(strip) = self.strip(i)? else {
                continue;
            };
            let limit = fab.and_then(|f| f.flex.as_ref()).map(|f| f.hole_to(bend.usage));
            let distance = limit.map_or(Nm::ZERO, |l| l.value);
            for (name, shape) in items {
                if clearance_violation(&strip.shape, shape, distance, TOLERANCE)?.is_empty() {
                    continue;
                }
                let inside = strip.shape.overlaps(shape);
                let place = if inside {
                    format!("{what} lies in the bend `{}`", bend.name)
                } else {
                    format!(
                        "{what} is closer than {} to the bend `{}`",
                        mm(distance),
                        bend.name
                    )
                };
                let finding = error(codes::BEND_KEEPOUT, name, place);
                out.push(match (fab, limit) {
                    (Some(fab), Some(limit)) if !inside => limited(finding, fab, limit.source),
                    _ => finding,
                });
            }
        }
        Ok(())
    }

    /// Holes of the rigid part keep a distance from where the flexible part leaves it.
    fn keep_off_flex(
        &self,
        fab: Option<&StackFab>,
        vias: &[PlacedVia],
        out: &mut Vec<Diagnostic>,
    ) -> Result<(), PolyError> {
        let Some((fab, limit)) = fab.and_then(|f| Some((f, f.flex.as_ref()?.hole_to_flex?))) else {
            return Ok(());
        };
        for via in vias {
            let rigid = self
                .region_at(via.at)
                .is_some_and(|i| self.regions[i].stack.kind == StackKind::Rigid);
            if !rigid {
                continue;
            }
            let hole = Shape::circle_covering(via.at, Nm(via.style.drill.0.max(2) / 2), TOLERANCE)?;
            for region in self.regions.iter().filter(|r| r.stack.kind == StackKind::Flex) {
                if !clearance_violation(&region.area, &hole, limit.value, TOLERANCE)?.is_empty() {
                    let text = format!(
                        "the hole is closer than {} to the flexible region `{}`",
                        mm(limit.value),
                        region.name
                    );
                    out.push(limited(
                        error(codes::VIA_SPACING, &via.name, text),
                        fab,
                        limit.source,
                    ));
                }
            }
        }
        Ok(())
    }
}

fn check_radius(fab: Option<&StackFab>, bend: &Bend, region: &Region, out: &mut Vec<Diagnostic>) {
    let Some((fab, flex)) = fab.and_then(|f| Some((f, f.flex.as_ref()?))) else {
        return;
    };
    let copper = region.stack.copper_count();
    let (limit, how) = match bend.usage {
        BendUse::Static => (flex.bend_static, "a static"),
        BendUse::Dynamic => (flex.bend_dynamic, "a dynamic"),
    };
    let Some(tenths) = limit.value.of(copper) else {
        out.push(limited(
            error(
                codes::BEND_RADIUS,
                &bend.name,
                format!(
                    "the fab advises against {how} bend with {}",
                    describe(copper, "copper layer")
                ),
            ),
            fab,
            limit.source,
        ));
        return;
    };
    let thickness = region.stack.body_thickness();
    let least = i128::from(thickness.0) * i128::from(tenths);
    if i128::from(bend.radius.0) * 10 < least {
        let least = Nm(i64::try_from((least + 9) / 10).unwrap_or(i64::MAX));
        out.push(limited(
            error(
                codes::BEND_RADIUS,
                &bend.name,
                format!(
                    "a radius of {} is below {}, {} times the thickness of {} for {how} bend with {}",
                    mm(bend.radius),
                    mm(least),
                    ratio(tenths),
                    mm(thickness),
                    describe(copper, "copper layer")
                ),
            ),
            fab,
            limit.source,
        ));
    }
}

/// The middle of a copper layer above the bottom face.
fn elevation(stack: &LayerStack, position: usize) -> Option<Nm> {
    stack
        .stackup()
        .elevation(*stack.stackup().copper().get(position)?)
}
