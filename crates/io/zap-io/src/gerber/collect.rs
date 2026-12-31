//! From a design and a board to the fabrication model ([`FabData`]): every part's footprint resolved
//! and placed (as `zap_geom::board` draws it), its roles bound to the stackup, pads as flashes on copper, mask
//! and paste, holes into drill sets, silkscreen as strokes, the outline as the profile; then the copper
//! the caller constructed (tracks, areas, vias).

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::{Angle, Nm, Point2, Vec2};
use zap_base::units::DisplayOptions;
use zap_geom::board::zones::via_layers;
use zap_geom::board::{
    Board, Footprints, PACKAGE_PARAM, names_part, resolve, text_size, text_strokes, undecided,
};
use zap_geom::footprint::{Line, Pad, PadKind};
use zap_geom::layers::{Binding, LayerKind, Rel, Role, RoleRequest, Side, SideKind, Stackup, Target};
use zap_geom::sketch::Frame;
use zap_model::{BreakLineSpec, BreakUse, Design, Fill, Path, Tent};

use crate::gerber::codes;
use crate::gerber::jlcpcb::CPL_ROTATION_PARAM;
use crate::gerber::model::{
    AperFunction, DrillFunction, DrillProcess, DrillSet, FabData, FabLayer, Flash, Hole, LayerFunction,
    Object, ObjectAttrs, PadShape, PinRef, PlacedPart, PlacedPin, Region, Stroke,
};
use crate::gerber::value::{param_text, value_text};

#[cfg(test)]
mod tests;

/// The width of the profile (outline) lines.
pub const PROFILE_WIDTH: Nm = Nm(100_000);
/// What JLCPCB wants at each V-score.
const SCORE_TEXT: &str = "V-CUT";
const SCORE_HEIGHT: Nm = Nm(1_000_000);

pub use zap_geom::board::copper::{CopperGeometry, CopperItem, Via};

/// What a fabrication export reads.
#[derive(Clone, Copy, Debug)]
pub struct FabInput<'a> {
    /// The project name; files are named after it.
    pub name: &'a str,
    pub design: &'a Design,
    pub board: &'a Board,
    pub footprints: &'a Footprints,
    pub copper: &'a [CopperItem],
    pub vias: &'a [Via],
    /// How the BOM's lines are bought (the lock); `None` leaves the supply columns out.
    pub supply: Option<&'a dyn crate::gerber::bom::BomSupplier>,
    /// What is known of the life of the parts.
    pub markets: Option<&'a crate::gerber::bom::Markets>,
    /// Reference designators (`zap_model::refdes`); `None` names every part by its path.
    pub designators: Option<&'a zap_model::Designators>,
    /// Who puts which parts on the board; empty where nobody says. Parts of two stages are listed apart.
    pub stages: &'a [crate::gerber::StageParts],
    /// Where a panel is broken apart; its V-scores are written.
    pub breaks: &'a [BreakLineSpec],
    /// Whether the V-scores go into a file of their own instead of that of the outline.
    pub scores_apart: bool,
}

impl<'a> FabInput<'a> {
    /// A board with its parts and its own copper and vias (`board.copper`, `board.vias`: tracks, zones).
    pub fn new(name: &'a str, design: &'a Design, board: &'a Board, footprints: &'a Footprints) -> Self {
        FabInput {
            name,
            design,
            board,
            footprints,
            copper: &board.copper,
            vias: &board.vias,
            supply: None,
            markets: None,
            designators: None,
            stages: &[],
            breaks: &[],
            scores_apart: false,
        }
    }
}

/// The fabrication model of `input` and what building it found: unplaced parts, geometry out of range,
/// roles the stackup lacks.
pub fn collect(input: &FabInput) -> (FabData, Vec<Diagnostic>) {
    let stackup = &input.board.stackup;
    let mut c = Collector::new(stackup);
    c.parts(input);
    c.copper(input);
    c.markings(input);
    c.vias(input);
    c.profile(input);
    let extent = extent(&input.board.outline.outer);
    let copper_count = stackup.copper_count();
    let scores = scores(input);
    let mut layers: Vec<FabLayer> = c.layers.into_values().collect();
    match input.scores_apart {
        false => c.profile_layer.objects.extend(scores),
        true if scores.is_empty() => {}
        true => layers.push(FabLayer {
            name: "scores".to_owned(),
            function: LayerFunction::Score,
            objects: scores,
        }),
    }
    layers.push(c.profile_layer);
    let mut drills: Vec<DrillSet> = c.drills.into_values().filter(|d| !d.holes.is_empty()).collect();
    drills.sort_by_key(|d| (d.process, !d.plated, d.from, d.to));
    let data = FabData {
        name: input.name.to_owned(),
        layers,
        drills,
        parts: c.parts,
        unfitted: c.unfitted,
        test_points: c.test_points,
        extent,
        thickness: stackup.thickness(),
        copper_count,
        stackup: stackup.clone(),
    };
    (data, c.diagnostics)
}

/// The V-scores, each with the words a fab looks for. They stand at its beginning on the panel: beside it they would make
/// the panel look larger than it is.
fn scores(input: &FabInput) -> Vec<Object> {
    let stroke = |points: Vec<Point2>| {
        Object::Stroke(Stroke {
            points,
            closed: false,
            width: PROFILE_WIDTH,
            function: Some(AperFunction::Score),
            attrs: ObjectAttrs::default(),
        })
    };
    let (length, _) = text_size(SCORE_TEXT, SCORE_HEIGHT);
    let mut out = Vec::new();
    for line in input.breaks.iter().filter(|l| l.by == BreakUse::Score) {
        let vertical = line.from.x == line.to.x;
        let start = Point2::new(line.from.x.min(line.to.x), line.from.y.min(line.to.y));
        let (along, beside) = (length.0 / 2 + SCORE_HEIGHT.0, SCORE_HEIGHT.0);
        let center = match vertical {
            true => Point2::new(Nm(start.x.0 - beside), Nm(start.y.0 + along)),
            false => Point2::new(Nm(start.x.0 + along), Nm(start.y.0 + beside)),
        };
        out.push(stroke(vec![line.from, line.to]));
        out.extend(
            text_strokes(SCORE_TEXT, center, SCORE_HEIGHT, vertical, false)
                .into_iter()
                .map(stroke),
        );
    }
    out
}
fn extent(points: &[Point2]) -> (Point2, Point2) {
    let mut it = points.iter();
    let Some(first) = it.next() else {
        return (Point2::ORIGIN, Point2::ORIGIN);
    };
    it.fold((*first, *first), |(lo, hi), p| {
        (
            Point2::new(lo.x.min(p.x), lo.y.min(p.y)),
            Point2::new(hi.x.max(p.x), hi.y.max(p.y)),
        )
    })
}

/// The file a physical layer of the stackup goes to, if any.
fn function_of(stackup: &Stackup, index: usize) -> Option<LayerFunction> {
    let layer = stackup.layer(index)?;
    let side = stackup.side_of(index).unwrap_or(Side::Top);
    Some(match layer.kind {
        LayerKind::Copper => LayerFunction::Copper {
            position: stackup.copper_position(index)? + 1,
            count: stackup.copper_count(),
        },
        LayerKind::Mask => LayerFunction::Soldermask(side),
        LayerKind::Paste => LayerFunction::Paste(side),
        LayerKind::Silk => LayerFunction::Legend(side),
        LayerKind::Dielectric => return None,
    })
}

/// The name of the component that is a test point.
const TEST_POINT: &str = "TestPoint";

/// Holes of one file: how they are made, plated or not, from and to (copper layers, 1-based).
type DrillKey = (DrillProcess, bool, usize, usize);
struct Collector<'s> {
    stackup: &'s Stackup,
    /// By stackup index, so files come out top to bottom.
    layers: BTreeMap<usize, FabLayer>,
    profile_layer: FabLayer,
    drills: BTreeMap<DrillKey, DrillSet>,
    parts: Vec<PlacedPart>,
    unfitted: Vec<PlacedPart>,
    test_points: BTreeSet<String>,
    diagnostics: Vec<Diagnostic>,
    bindings: [Binding; 2],
    /// Roles bound per side, so a missing role is reported once.
    bound: [BTreeMap<RoleRequest, Option<Vec<Target>>>; 2],
}

impl<'s> Collector<'s> {
    fn new(stackup: &'s Stackup) -> Self {
        let layers = (0..stackup.layers().len())
            .filter_map(|i| {
                let function = function_of(stackup, i)?;
                let name = stackup.layer(i)?.name.clone();
                Some((
                    i,
                    FabLayer {
                        name,
                        function,
                        objects: Vec::new(),
                    },
                ))
            })
            .collect();
        Collector {
            stackup,
            layers,
            profile_layer: FabLayer {
                name: "profile".to_owned(),
                function: LayerFunction::Profile,
                objects: Vec::new(),
            },
            drills: BTreeMap::new(),
            parts: Vec::new(),
            unfitted: Vec::new(),
            test_points: BTreeSet::new(),
            diagnostics: Vec::new(),
            bindings: [
                Binding::standard(stackup, Side::Top),
                Binding::standard(stackup, Side::Bottom),
            ],
            bound: [BTreeMap::new(), BTreeMap::new()],
        }
    }

    fn push(&mut self, targets: &[usize], object: Object) {
        for t in targets {
            if let Some(layer) = self.layers.get_mut(t) {
                layer.objects.push(object.clone());
            }
        }
    }

    fn hole(&mut self, key: DrillKey, hole: Hole) {
        let (process, plated, from, to) = key;
        let copper_count = self.stackup.copper_count();
        let set = self.drills.entry(key).or_insert_with(|| DrillSet {
            plated,
            process,
            from,
            to,
            copper_count,
            holes: Vec::new(),
        });
        set.holes.push(hole);
    }

    /// The first and the last of `layers` as copper positions, 1-based.
    fn ends(&self, layers: &[usize]) -> Option<(usize, usize)> {
        let position = |layer: Option<&usize>| Some(self.stackup.copper_position(*layer?)? + 1);
        Some((position(layers.first())?, position(layers.last())?))
    }

    fn overflow(&mut self, what: &str) {
        self.diagnostics.push(Diagnostic::error(
            codes::OVERFLOW,
            Span::DETACHED,
            format!("{what} lies outside the coordinate range; it is left out of the fabrication data"),
        ));
    }

    /// The stackup indices `role` binds to for a part on `side`.
    fn targets(&mut self, side: Side, request: RoleRequest, path: &Path) -> Vec<usize> {
        let s = usize::from(side.is_bottom());
        let targets = match self.bound[s].get(&request) {
            Some(t) => t.clone(),
            None => {
                let bound = self.bindings[s].require(self.stackup, std::slice::from_ref(&request), path);
                self.diagnostics.extend(bound.diagnostics);
                let t = bound.targets.get(&request.role).cloned();
                self.bound[s].insert(request, t.clone());
                t
            }
        };
        targets
            .unwrap_or_default()
            .iter()
            .filter_map(|t| match t {
                Target::Physical(i) => Some(*i),
                _ => None,
            })
            .collect()
    }

    fn parts(&mut self, input: &FabInput) {
        let design = input.design;
        let netlist = design.netlist();
        let net_of: BTreeMap<&Path, &str> = netlist
            .nets()
            .iter()
            .flat_map(|net| net.pins.iter().map(move |pin| (pin, net.name.as_str())))
            .collect();
        let options = DisplayOptions::ascii();
        for (path, instance) in design.instances() {
            if !design.is_on_board(path) {
                continue;
            }
            let Some(world) = input.board.placements.world(path) else {
                self.diagnostics.push(
                    Diagnostic::warning(
                        codes::UNPLACED,
                        instance.span,
                        format!("part `{path}` has no placement; it is left out of the fabrication data"),
                    )
                    .with_path(path.to_string()),
                );
                continue;
            };
            let part = resolve(design, path, input.footprints);
            self.diagnostics.extend(part.diagnostics.iter().cloned());
            if part.placeholder {
                if part.diagnostics.is_empty() {
                    self.diagnostics.push(undecided(design, path));
                }
                continue;
            }
            let fp = &part.footprint;
            let side = world.side;
            let frame = world.frame;
            let reference = input
                .designators
                .map_or_else(|| path.to_string(), |d| d.reference(path));
            let near = self.targets(side, RoleRequest::required(Role::Near), path);
            let all = self.targets(side, RoleRequest::required(Role::AllCopper), path);
            let mask_near = self.targets(side, RoleRequest::optional(SideKind::Mask.near()), path);
            let mask_far = self.targets(
                side,
                RoleRequest::optional(Role::side(SideKind::Mask, Rel::Far)),
                path,
            );
            let paste = self.targets(side, RoleRequest::optional(SideKind::Paste.near()), path);
            let far = self.targets(side, RoleRequest::required(Role::Far), path);
            let paste_far = self.targets(
                side,
                RoleRequest::optional(Role::side(SideKind::Paste, Rel::Far)),
                path,
            );
            let silk = self.targets(side, RoleRequest::optional(SideKind::Silk.near()), path);
            let mut ok = true;
            let mut pins = Vec::new();
            for (pad, pin) in fp.pads.iter().zip(&part.pins) {
                let Some(center) = frame.apply_point(pad.center) else {
                    ok = false;
                    continue;
                };
                let pin_name = pin.as_ref().map(|p| inner(p, path));
                if !matches!(pad.kind, PadKind::Hole(_)) {
                    let net = pin.as_ref().and_then(|p| net_of.get(p).copied());
                    pins.push(PlacedPin {
                        pad: pad.number.clone(),
                        pin: pin_name.clone(),
                        net: net.unwrap_or_default().to_owned(),
                        at: center,
                        own: pad.center,
                        shape: pad_shape(pad),
                        rotation: pad.rotation,
                        through: matches!(pad.kind, PadKind::Plated(_)),
                        land: match &pad.polygon {
                            Some(_) => pad.outline(Nm::ZERO),
                            None => Vec::new(),
                        },
                    });
                }
                let attrs = ObjectAttrs {
                    net: Some(
                        pin.as_ref()
                            .and_then(|p| net_of.get(p).copied())
                            .unwrap_or_default()
                            .to_owned(),
                    ),
                    pin: Some(PinRef {
                        reference: reference.clone(),
                        pad: pad.number.clone(),
                        pin: pin_name,
                    }),
                    component: Some(reference.clone()),
                };
                // A region may have other outer layers than the board.
                let divided = input.board.is_divided();
                let own = divided.then(|| input.board.pad_layers(pad.kind, side, center));
                let shape = pad_shape(pad);
                let pad_rotation = frame.apply_angle(pad.rotation);
                // The pad grown by `expansion`: a flash of its aperture, or for a custom outline a region.
                let object = |expansion: Option<Nm>,
                              function: Option<AperFunction>,
                              attrs: ObjectAttrs|
                 -> Option<Object> {
                    match &pad.polygon {
                        Some(_) => {
                            let outline = pad.outline(expansion.unwrap_or(Nm::ZERO));
                            let outer = outline
                                .iter()
                                .map(|p| frame.apply_point(*p))
                                .collect::<Option<Vec<_>>>()?;
                            (outer.len() >= 3).then(|| {
                                Object::Region(Region {
                                    outer,
                                    holes: Vec::new(),
                                    function,
                                    attrs,
                                })
                            })
                        }
                        None => {
                            let shape = match expansion {
                                None => Some(shape),
                                Some(e) => crate::gerber::rs274x::grown(shape, e),
                            }?;
                            Some(Object::Flash(Flash {
                                at: center,
                                shape,
                                rotation: pad_rotation,
                                function,
                                attrs,
                            }))
                        }
                    }
                };
                match pad.kind {
                    PadKind::Smd | PadKind::SmdFar => {
                        let (copper, mask, paste) = if pad.kind == PadKind::Smd {
                            (&near, &mask_near, &paste)
                        } else {
                            (&far, &mask_far, &paste_far)
                        };
                        let f = Some(match fp.is_fiducial() {
                            true => AperFunction::Fiducial,
                            false => AperFunction::SmdPad,
                        });
                        if let Some(o) = object(None, f, attrs) {
                            self.push(own.as_ref().unwrap_or(copper), o);
                        }
                        if let Some(o) = object(Some(pad.mask), f, ObjectAttrs::default()) {
                            self.push(mask, o);
                        }
                        if let Some(o) = pad.paste.and_then(|e| object(Some(e), f, ObjectAttrs::default())) {
                            self.push(paste, o);
                        }
                    }
                    PadKind::Plated(_) => {
                        let f = Some(AperFunction::ComponentPad);
                        if let Some(o) = object(None, f, attrs.clone()) {
                            self.push(own.as_ref().unwrap_or(&all), o);
                        }
                        if let Some(o) = object(Some(pad.mask), f, ObjectAttrs::default()) {
                            self.push(&mask_near, o.clone());
                            self.push(&mask_far, o);
                        }
                        match drilled(&frame, center, pad, DrillFunction::ComponentDrill, attrs) {
                            Some(hole) => {
                                let ends = own.as_ref().and_then(|own| self.ends(own));
                                let (from, to) = ends.unwrap_or((1, self.stackup.copper_count()));
                                self.hole((DrillProcess::Mechanical, true, from, to), hole);
                            }
                            None => ok = false,
                        }
                    }
                    PadKind::Hole(_) => {
                        let attrs = ObjectAttrs {
                            component: Some(reference.clone()),
                            ..ObjectAttrs::default()
                        };
                        match drilled(&frame, center, pad, DrillFunction::MechanicalDrill, attrs) {
                            Some(hole) => {
                                let to = self.stackup.copper_count();
                                self.hole((DrillProcess::Mechanical, false, 1, to), hole);
                            }
                            None => ok = false,
                        }
                    }
                }
            }
            match input.board.printed(path, &frame, &fp.silk) {
                Some(lines) => {
                    for line in lines {
                        self.push(&silk, Object::Stroke(stroke(line, &reference)));
                    }
                }
                None => ok = false,
            }
            for area in &fp.areas {
                let Some(pieces) = input.board.filled(path, &frame, area) else {
                    ok = false;
                    continue;
                };
                let on = self.targets(side, RoleRequest::optional(area.role()), path);
                for piece in pieces {
                    let region = Region {
                        outer: piece.outer,
                        holes: piece.holes,
                        function: None,
                        attrs: ObjectAttrs::default(),
                    };
                    self.push(&on, Object::Region(region));
                }
            }
            for legend in input.board.legends.iter().filter(|l| &l.part == path) {
                for points in &legend.strokes {
                    let s = Stroke {
                        points: points.clone(),
                        closed: false,
                        width: legend.width,
                        function: None,
                        attrs: ObjectAttrs {
                            component: Some(reference.clone()),
                            ..ObjectAttrs::default()
                        },
                    };
                    self.push(&silk, Object::Stroke(s));
                }
            }
            if !ok {
                self.overflow(&format!("geometry of part `{path}`"));
            }
            let is_fitted = design.is_fitted(path);
            if is_fitted && instance.type_name() == TEST_POINT {
                self.test_points.insert(reference.clone());
            }
            if part.is_made_with_board(names_part(design, path)) {
                continue;
            }
            let parts = match is_fitted {
                true => &mut self.parts,
                false => &mut self.unfitted,
            };
            parts.push(PlacedPart {
                reference: reference.clone(),
                path: path.to_string(),
                part: instance.type_name().to_owned(),
                value: param_text(design, path, crate::gerber::bom::VALUE_PARAM, &options)
                    .unwrap_or_else(|| instance.type_name().to_owned()),
                package: instance
                    .params
                    .get(PACKAGE_PARAM)
                    .map(value_text)
                    .unwrap_or_default(),
                footprint: fp.name.clone(),
                position: Point2::new(frame.translation.x, frame.translation.y),
                rotation: frame.rotation,
                cpl_rotation: match instance.params.get(CPL_ROTATION_PARAM) {
                    Some(zap_model::Value::Int(n)) => Some(*n),
                    _ => None,
                },
                side,
                smd: fp.pads.iter().any(|p| p.kind == PadKind::Smd),
                tht: fp.pads.iter().any(|p| p.kind != PadKind::Smd),
                pins,
                courtyard: fp
                    .courtyard
                    .iter()
                    .filter_map(|p| frame.apply_point(*p))
                    .collect(),
                outline: fp.courtyard.clone(),
                height: fp.body.height(),
            });
        }
    }

    fn copper(&mut self, input: &FabInput) {
        for item in input.copper {
            let function = Some(if item.net.is_some() {
                AperFunction::Conductor
            } else {
                AperFunction::NonConductor
            });
            let attrs = ObjectAttrs {
                net: item.net.clone(),
                ..ObjectAttrs::default()
            };
            match &item.geometry {
                CopperGeometry::Track { points, width } => self.push(
                    &[item.layer],
                    Object::Stroke(Stroke {
                        points: points.clone(),
                        closed: false,
                        width: *width,
                        function,
                        attrs,
                    }),
                ),
                CopperGeometry::Area(shape) => {
                    for polygon in shape.polygons() {
                        self.push(
                            &[item.layer],
                            Object::Region(Region {
                                outer: polygon.outer().points().to_vec(),
                                holes: polygon.holes().iter().map(|h| h.points().to_vec()).collect(),
                                function,
                                attrs: attrs.clone(),
                            }),
                        );
                    }
                }
            }
        }
    }

    fn markings(&mut self, input: &FabInput) {
        for marking in &input.board.markings {
            // Courtyards and the fab drawing are no files of the fab.
            let Target::Physical(layer) = marking.target else {
                continue;
            };
            for polygon in marking.shape.polygons() {
                self.push(
                    &[layer],
                    Object::Region(Region {
                        outer: polygon.outer().points().to_vec(),
                        holes: polygon.holes().iter().map(|h| h.points().to_vec()).collect(),
                        function: None,
                        attrs: ObjectAttrs::default(),
                    }),
                );
            }
        }
    }
    fn vias(&mut self, input: &FabInput) {
        let copper = self.stackup.copper();
        for via in input.vias {
            let (a, b) = (via.from.min(via.to), via.from.max(via.to));
            let span: Vec<usize> = copper.iter().copied().filter(|i| (a..=b).contains(i)).collect();
            let Some((from, to)) = self.ends(&span) else {
                continue;
            };
            let attrs = ObjectAttrs {
                net: Some(via.net.clone().unwrap_or_default()),
                ..ObjectAttrs::default()
            };
            let pad = |attrs| {
                Object::Flash(Flash {
                    at: via.at,
                    shape: PadShape::Circle {
                        diameter: via.diameter,
                    },
                    rotation: Angle::ZERO,
                    function: Some(AperFunction::ViaPad),
                    attrs,
                })
            };
            let joined = via_layers(via, &copper);
            self.push(&joined, pad(attrs.clone()));
            if via.make.tent == Tent::Open {
                for side in [Side::Top, Side::Bottom] {
                    let outer = input.board.outer_copper_at(via.at, side);
                    if outer.is_some_and(|outer| joined.contains(&outer)) {
                        let mask = self.masks(side);
                        self.push(&mask, pad(ObjectAttrs::default()));
                    }
                }
            }
            let process = if via.make.micro {
                DrillProcess::Laser
            } else {
                DrillProcess::Mechanical
            };
            let hole = Hole {
                at: via.at,
                end: None,
                diameter: via.drill,
                function: DrillFunction::ViaDrill,
                protection: protection(via.make.fill, via.make.tent),
                attrs,
            };
            for back in &via.make.backdrill {
                let (from, to) = match back.from {
                    Side::Top => (from, back.to + 1),
                    Side::Bottom => (back.to + 1, to),
                };
                // The diameter is that of the via: how much wider the second drill is, is the fab's (Gerber layer
                // format 2026.05, "Backdrilling").
                let second = Hole {
                    function: DrillFunction::BackDrill,
                    protection: None,
                    ..hole.clone()
                };
                self.hole((DrillProcess::Back, false, from, to), second);
            }
            self.hole((process, true, from, to), hole);
        }
    }

    /// The solder mask layers of a side.
    fn masks(&self, side: Side) -> Vec<usize> {
        let of_side = LayerFunction::Soldermask(side);
        let layers = self.layers.iter().filter(|(_, l)| l.function == of_side);
        layers.map(|(i, _)| *i).collect()
    }

    fn profile(&mut self, input: &FabInput) {
        let outline = &input.board.outline;
        for ring in std::iter::once(&outline.outer).chain(&outline.holes) {
            if ring.len() < 2 {
                continue;
            }
            self.profile_layer.objects.push(Object::Stroke(Stroke {
                points: ring.clone(),
                closed: true,
                width: PROFILE_WIDTH,
                function: Some(AperFunction::Profile),
                attrs: ObjectAttrs::default(),
            }));
        }
    }
}

/// The IPC-4761 type of a via that is made in more steps than a plain one under solder mask.
fn protection(fill: Fill, tent: Tent) -> Option<&'static str> {
    match (fill, tent) {
        (Fill::Capped, _) => Some("VII"),
        (Fill::Filled, Tent::Open) => Some("V"),
        (Fill::Filled, _) => Some("VI"),
        (Fill::None, Tent::Plugged) => Some("IIIb"),
        (Fill::None, Tent::Open) => Some("None"),
        (Fill::None, Tent::Tented) => None,
    }
}
/// The pin's path inside its part (`anode`, `pin[Vbus]`).
fn inner(pin: &Path, part: &Path) -> String {
    pin.segments()
        .get(part.segments().len()..)
        .map(|s| Path::from_segments(s.to_vec()).to_string())
        .unwrap_or_else(|| pin.to_string())
}

fn pad_shape(pad: &Pad) -> PadShape {
    let (w, h) = pad.size;
    match pad.shape {
        zap_geom::footprint::PadShape::Rect => PadShape::Rect { w, h },
        zap_geom::footprint::PadShape::Oval if w == h => PadShape::Circle { diameter: w },
        zap_geom::footprint::PadShape::Oval => PadShape::Obround { w, h },
        shape => PadShape::RoundRect {
            w,
            h,
            r: shape.radius(w.min(h)),
        },
    }
}

/// The hole of a pad: round, or a slot.
fn drilled(
    frame: &Frame,
    center: Point2,
    pad: &Pad,
    function: DrillFunction,
    attrs: ObjectAttrs,
) -> Option<Hole> {
    let (from, to, diameter) = pad.bore()?;
    let (at, end) = if from == to {
        (center, None)
    } else {
        let half = Vec2::new(Nm(to.x.0 - pad.center.x.0), Nm(to.y.0 - pad.center.y.0));
        let half = frame.apply_vec(half)?;
        let back = Vec2::new(Nm(-half.x.0), Nm(-half.y.0));
        (center.checked_add(back)?, Some(center.checked_add(half)?))
    };
    Some(Hole {
        at,
        end,
        diameter,
        function,
        protection: None,
        attrs,
    })
}

fn stroke(line: Line, reference: &str) -> Stroke {
    Stroke {
        points: line.points,
        closed: line.closed,
        width: line.width,
        function: None,
        attrs: ObjectAttrs {
            component: Some(reference.to_owned()),
            ..ObjectAttrs::default()
        },
    }
}
