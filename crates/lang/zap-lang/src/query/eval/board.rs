//! What a `check` sees of the constructed board (spec section 12.6): the functions of `std::check` that measure it.
//!
//! The board itself is behind [`Measured`]; here its places become values that name statements, parts and nets of the
//! design, the one at fault first.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::CopperSource;
use zap_geom::board::measure::{
    AssemblyMeasure, Item, Measure, NearKind, Owner, PackageClass, PackageClasses, Slits, Spot, StackRule,
    StatedKind,
};
use zap_geom::board::signal::Surveyed;
use zap_geom::poly::Rect;
use zap_geom::value::Region;
use zap_model::Path as ModelPath;

use super::super::super::codes::KIND_BODY;
use super::super::super::facts::model_path;
use super::super::super::program::{DefId, Program, Space};
use super::super::design::Design;
use super::super::facts::Identity;
use super::super::geometry::{metres, nanometres};
use super::super::select::Element;
use super::super::sym::sym;
use super::super::value::{Geometry, Loc, Struct, Value};
use super::Eval;
use super::current::{self, is_about_currents};
use super::finished::plain_struct;
use super::signal::{self, is_about_signals};

/// The facts behind the lists of a [`zap_model::BoardLayout`], by position in them.
#[derive(Clone, Debug, Default)]
pub struct Statements {
    pub(in super::super::super) tracks: Vec<Element>,
    pub(in super::super::super) routes: Vec<Element>,
    pub(in super::super::super) zones: Vec<Element>,
    pub(in super::super::super) artwork: Vec<Element>,
    pub(in super::super::super) generated: Vec<Element>,
    pub(in super::super::super) bundles: Vec<Element>,
    pub(in super::super::super) regions: Vec<Element>,
    pub(in super::super::super) bends: Vec<Element>,
    pub(in super::super::super) signals: signal::Stated,
    pub(in super::super::super) currents: current::Stated,
    pub(in super::super::super) keepins: Vec<Element>,
    pub(in super::super::super) keepouts: Vec<Element>,
    pub(in super::super::super) outline: Option<Element>,
    pub(in super::super::super) body_gaps: Vec<Element>,
    /// The instance that is the board.
    pub(in super::super::super) board: Option<Element>,
}

/// A fact as an operation on the source names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatedFact {
    /// The instance whose module states it; empty for the root.
    pub instance: String,
    /// The name of that module.
    pub module: String,
    /// The name of its `let`, else its identity (`place@r1`, `keepout`).
    pub fact: String,
    pub span: Span,
}

impl Statements {
    fn stated(program: &Program, design: &Design, of: &Element) -> Option<StatedFact> {
        let Element::Fact(at, i) = of else { return None };
        let instance = design.instances.get(*at)?;
        let fact = instance.fragment.facts.iter().nth(*i as usize)?;
        Some(StatedFact {
            instance: instance.path.to_string(),
            module: program.def(instance.fragment.module).name.clone(),
            fact: fact.identity.to_string().trim_start_matches('#').to_owned(),
            span: fact.loc.span(program),
        })
    }

    /// What is known of the direct current through each net, in the order of the nets.
    pub fn rails(&self) -> &[current::Rail] {
        &self.currents.rails
    }

    /// How much warmer than its surroundings the design lets copper get, in millikelvin.
    pub fn copper_rise(&self) -> i64 {
        self.currents.rise_mk
    }
    /// The statement of the outline.
    pub fn outline(&self, program: &Program, design: &Design) -> Option<StatedFact> {
        Self::stated(program, design, self.outline.as_ref()?)
    }

    /// The statement of `BoardLayout::keepins[index]`.
    pub fn keepin(&self, program: &Program, design: &Design, index: usize) -> Option<StatedFact> {
        Self::stated(program, design, self.keepins.get(index)?)
    }

    /// The statement of `BoardLayout::keepouts[index]`.
    pub fn keepout(&self, program: &Program, design: &Design, index: usize) -> Option<StatedFact> {
        Self::stated(program, design, self.keepouts.get(index)?)
    }
}

/// A constructed board beside the design it was made from.
pub(in super::super::super) struct Board<'w> {
    port: &'w dyn Surveyed,
    statements: &'w Statements,
    /// The stackup indices of the copper layers, from the top.
    copper: Vec<usize>,
    parts: BTreeMap<String, usize>,
    nets: BTreeMap<String, usize>,
}

impl<'w> Board<'w> {
    pub fn new(
        design: &Design,
        port: &'w dyn Surveyed,
        statements: &'w Statements,
        copper: Vec<usize>,
    ) -> Board<'w> {
        let parts = design.instances.iter().enumerate();
        let nets = design.nets.iter().enumerate();
        Board {
            port,
            statements,
            copper,
            parts: parts.map(|(i, of)| (of.path.to_string(), i)).collect(),
            nets: nets.map(|(i, net)| (net.name.to_string(), i)).collect(),
        }
    }

    pub(super) fn port(&self) -> &'w dyn Surveyed {
        self.port
    }

    pub(super) fn stated(&self) -> &'w Statements {
        self.statements
    }

    /// Whether a copper layer lies between others.
    pub(super) fn is_inside(&self, layer: usize) -> bool {
        let position = self.copper.iter().position(|c| *c == layer);
        position.is_some_and(|p| p > 0 && p + 1 < self.copper.len())
    }
    fn net(&self, name: Option<&String>) -> Option<Element> {
        self.nets.get(name?).copied().map(Element::Net)
    }

    /// What the user stated of something on the board: a part, or the statement that made it. Copper that a tool laid by
    /// itself is its net's.
    fn element(&self, item: &Item) -> Option<Element> {
        let of = match &item.owner {
            Owner::Pad { part, .. } | Owner::Part { part } | Owner::Body { path: part } => {
                return self.parts.get(&part.to_string()).copied().map(Element::Instance);
            }
            Owner::Marking { index } => self.statements.artwork.get(*index),
            Owner::Bundle { index } => self.statements.bundles.get(*index),
            Owner::Region { index } => self.statements.regions.get(*index),
            Owner::Bend { index } => self.statements.bends.get(*index),
            Owner::Board => self.statements.board.as_ref(),
            Owner::Keepin { index } => self.statements.keepins.get(*index),
            Owner::BodyGap { index } => self.statements.body_gaps.get(*index),
            Owner::Copper { .. } | Owner::Via { .. } | Owner::Statement(_) => {
                item.source.and_then(|source| match source {
                    CopperSource::Track(i) => self.statements.tracks.get(i),
                    CopperSource::Route(i) => self.statements.routes.get(i),
                    CopperSource::Zone(i) => self.statements.zones.get(i),
                    CopperSource::Artwork(i) => self.statements.artwork.get(i),
                    CopperSource::Generated(i) => self.statements.generated.get(i),
                })
            }
        };
        of.copied().or_else(|| self.net(item.net.as_ref()))
    }
}

/// The order in which statements are at fault: the one nearer to the root first, of equals the later one.
type Fault = (usize, Reverse<(String, Option<Loc>)>);

fn fault(design: &Design, element: Element) -> Fault {
    match element {
        Element::Instance(at) | Element::Port(at, _) => {
            let of = design.instances.get(at);
            let depth = of.map_or(usize::MAX, |i| i.depth.saturating_sub(1));
            (
                depth,
                Reverse((of.map(|i| i.path.to_string()).unwrap_or_default(), None)),
            )
        }
        Element::Fact(at, i) => {
            let of = design.instances.get(at);
            let fact = of.and_then(|of| of.fragment.facts.iter().nth(i as usize));
            let path = of.zip(fact).map(|(of, fact)| match &fact.identity {
                Identity::Named(name) => of.path.join(name).to_string(),
                Identity::Site(_) => of.path.to_string(),
            });
            let depth = of.map_or(usize::MAX, |i| i.depth);
            (depth, Reverse((path.unwrap_or_default(), fact.map(|f| f.loc))))
        }
        // Nobody stated it: whatever else is there is at fault.
        Element::Net(net) => {
            let name = design.nets.get(net).map(|n| n.name.to_string());
            (usize::MAX, Reverse((name.unwrap_or_default(), None)))
        }
    }
}

/// The rectangle around a place. A single point gets the size of a grain, as a region has to have an area.
pub(super) fn region(at: &Rect) -> Option<Value> {
    let grain = |a: Nm, b: Nm| {
        if a == b {
            (Nm(a.0 - 1), Nm(b.0 + 1))
        } else {
            (a, b)
        }
    };
    let (x0, x1) = grain(at.min.x, at.max.x);
    let (y0, y1) = grain(at.min.y, at.max.y);
    let region = Region::between(Point2::new(x0, y0), Point2::new(x1, y1)).ok()?;
    Some(Value::Geometry(Arc::new(Geometry::Region(region))))
}

pub(super) fn optional(value: Option<Value>) -> Value {
    value.map_or(Value::None, |v| Value::Some(Arc::new(v)))
}

/// The functions whose first argument is a set of parts: they answer about nothing else.
const ABOUT_PARTS: [&str; 9] = [
    "fine_pitch",
    "small_chips",
    "part_gaps",
    "parts_at_edge",
    "parts_on",
    "thin_apertures",
    "unlike_lands",
    "solid_holes",
    "open_vias",
];

/// A share in thousandths.
fn thousandths(of: Option<&(Arc<str>, Value)>) -> Option<u32> {
    let share = sym(&of?.1)?.known()?.single()?.to_f64();
    round_f64_to_i64(share * 1000.0).and_then(|n| u32::try_from(n).ok())
}
impl<'a, 'w> Eval<'a, 'w> {
    /// The answer of a function of `std::check` that measures the board; `None` for every other function.
    pub(super) fn ask_board(&mut self, def: DefId, args: &[(Arc<str>, Value)], call: Span) -> Option<Value> {
        let length = |i: usize| args.get(i).and_then(|(_, v)| nanometres(v));
        let (first, second, third) = (length(0), length(1), length(2));
        let slits = |of| first.map(|below| Measure::Slits { of, below });
        let measure = match self.w.name(def) {
            "copper_gaps" => first.map(|below| Measure::CopperGaps { below }),
            "narrow_copper" => first.map(|below| Measure::NarrowCopper { below }),
            "small_holes" => first
                .zip(second)
                .map(|(pad, via)| Measure::SmallHoles { pad, via }),
            "thin_rings" => first
                .zip(second)
                .map(|(pad, via)| Measure::ThinRings { pad, via }),
            "ringless_vias" => Some(Measure::RinglessVias),
            "one_layer_vias" => Some(Measure::OneLayerVias),
            "hole_gaps" => first
                .zip(second)
                .map(|(below, vias)| Measure::HoleGaps { below, vias }),
            "edge_gaps" => first.map(|below| Measure::EdgeGaps { below }),
            "hole_copper" => first.map(|below| Measure::HoleCopper { below }),
            "pour_gaps" => first.map(|beyond| Measure::PourGaps { beyond }),
            "outside_board" => Some(Measure::OutsideBoard),
            "mask_gaps" => first.map(|below| Measure::MaskGaps { below }),
            "thin_silk" => first.map(|below| Measure::ThinSilk { below }),
            "copper_slits" => slits(Slits::Copper),
            "mask_slits" => slits(Slits::Mask),
            "silk_slits" => slits(Slits::Silk),
            "silk_on_mask" => first.map(|below| Measure::SilkOnMask { below }),
            "courtyard_overlaps" => Some(Measure::CourtyardOverlaps),
            "open_nets" => Some(Measure::OpenNets),
            "islands" => Some(Measure::Islands),
            "loose_ends" => Some(Measure::LooseEnds),
            "empty_zones" => Some(Measure::EmptyZones),
            "body_collisions" => Some(Measure::BodyCollisions),
            "body_gaps" => Some(Measure::BodyGaps),
            "tall_parts" => Some(Measure::TallParts),
            "too_close" => Some(Measure::TooClose),
            "stack_faults" => args.first().and_then(|(_, rule)| {
                let Value::Variant { def, index, .. } = rule.plain() else {
                    return None;
                };
                let name = self.w.variant(*def, *index)?;
                let mut rules = StackRule::NAMES.iter();
                rules.find(|(n, _)| *n == name).map(|(_, r)| Measure::Stack(*r))
            }),
            "fine_pitch" => second
                .zip(third)
                .map(|(leads, balls)| Measure::Assembly(AssemblyMeasure::FinePitch { leads, balls })),
            "small_chips" => second.map(|below| Measure::Assembly(AssemblyMeasure::SmallChips { below })),
            "part_gaps" => length(3).map(|below| {
                let (of, to) = (
                    self.package_classes(args.get(1)),
                    self.package_classes(args.get(2)),
                );
                Measure::Assembly(AssemblyMeasure::PartGaps { of, to, below })
            }),
            "parts_at_edge" => second.map(|below| Measure::Assembly(AssemblyMeasure::PartsAtEdge { below })),
            "copper_at_edge" => first.map(|below| Measure::Assembly(AssemblyMeasure::CopperAtEdge { below })),
            "parts_on" => self
                .is_bottom(args.get(1))
                .map(|bottom| Measure::Assembly(AssemblyMeasure::PartsOn { bottom })),
            "fiducials" => self
                .is_bottom(args.first())
                .map(|bottom| Measure::Assembly(AssemblyMeasure::Fiducials { bottom })),
            "thin_apertures" => second
                .zip(thousandths(args.get(2)))
                .map(|(stencil, ratio)| Measure::Assembly(AssemblyMeasure::ThinApertures { stencil, ratio })),
            "unlike_lands" => second
                .zip(thousandths(args.get(2)))
                .map(|(up_to, solid)| Measure::Assembly(AssemblyMeasure::UnlikeLands { up_to, solid })),
            "solid_holes" => second
                .zip(thousandths(args.get(2)))
                .map(|(plane, solid)| Measure::Assembly(AssemblyMeasure::SolidHoles { plane, solid })),
            "open_vias" => second.map(|drill| Measure::Assembly(AssemblyMeasure::OpenVias { drill })),
            "finished_board" => None,
            "stated_below" => {
                first
                    .zip(second)
                    .zip(third)
                    .map(|((width, clearance), drill)| Measure::Stated {
                        width,
                        clearance,
                        drill,
                    })
            }
            "copper_pairs" => None,
            name if is_about_signals(name) || is_about_currents(name) => None,
            _ => return None,
        };
        let Some(board) = self.board() else {
            let message = "only a check with a parameter `target: FabProfile` runs over the finished board";
            self.report(KIND_BODY, call, message);
            return Some(Value::List(Arc::from([])));
        };
        if is_about_currents(self.w.name(def)) {
            return Some(self.ask_currents(def, args, &board).unwrap_or(Value::Error));
        }
        if is_about_signals(self.w.name(def)) {
            let answer = self.ask_signals(def, args, &board, call);
            return Some(answer.unwrap_or(Value::Error));
        }
        if self.w.name(def) == "copper_pairs" {
            return Some(first.map_or(Value::Error, |within| self.close_pieces(def, &board, within)));
        }
        if self.w.name(def) == "finished_board" {
            return Some(self.finished_board(def, &board));
        }
        let Some(measure) = measure else {
            return Some(Value::Error);
        };
        let of_parts = match ABOUT_PARTS.contains(&self.w.name(def)) {
            true => args.first().map(|(_, parts)| self.parts_in(parts)),
            false => None,
        };
        let mut out = Vec::new();
        for mut spot in board.port.spots(measure) {
            if !self.step(call) {
                return Some(Value::Error);
            }
            if let Some(parts) = &of_parts {
                let is_other = |i: &Item| i.owner.part().is_some_and(|p| !parts.contains(p));
                match measure {
                    Measure::Assembly(AssemblyMeasure::PartsOn { .. }) => spot.items.retain(|i| !is_other(i)),
                    _ if spot.items.iter().any(is_other) => continue,
                    _ => {}
                }
                if spot.items.is_empty() {
                    continue;
                }
            }
            let near = spot.apart;
            let spot = self.spot(def, &board, spot);
            out.push(match near {
                Some((need, kind)) => self.near(def, spot, need, kind).unwrap_or(Value::Error),
                None => spot,
            });
        }
        Some(Value::List(out.into()))
    }

    fn near(&self, def: DefId, spot: Value, need: usize, kind: NearKind) -> Option<Value> {
        let of = self.w.beside(def, Space::Value, "Near")?;
        let fields = vec![
            ("spot".into(), spot),
            ("need".into(), Value::Int(i64::try_from(need).ok()?)),
            ("kind".into(), self.enum_value(def, "NearKind", kind.name())?),
        ];
        Some(plain_struct(of, fields))
    }

    /// The parts among and inside the instances of a set.
    fn parts_in(&mut self, of: &Value) -> BTreeSet<ModelPath> {
        let elements = self.elements_of(of);
        let Some(design) = self.finished.as_ref().map(|f| f.design()) else {
            return BTreeSet::new();
        };
        let instances = elements.into_iter().filter_map(|e| match e {
            Element::Instance(at) => Some(at),
            _ => None,
        });
        let inside = instances.flat_map(|at| design.subtree(at));
        inside
            .filter_map(|at| design.instances.get(at))
            .map(|i| model_path(&i.path))
            .collect()
    }

    fn package_classes(&self, of: Option<&(Arc<str>, Value)>) -> PackageClasses {
        let classes = of.and_then(|(_, v)| v.elements()).unwrap_or_default();
        let class = |(_, v): &(_, Value)| {
            let Value::Variant { def, index, .. } = v.plain() else {
                return None;
            };
            let name = self.w.variant(*def, *index)?;
            let found = PackageClass::NAMES.iter().find(|(n, _)| *n == name);
            found.map(|(_, class)| *class)
        };
        classes.iter().filter_map(class).collect()
    }

    fn is_bottom(&self, side: Option<&(Arc<str>, Value)>) -> Option<bool> {
        let Value::Variant { def, index, .. } = side?.1.plain() else {
            return None;
        };
        Some(self.w.variant(*def, *index)? == "bottom")
    }

    /// `finished_board`: the board as a whole.
    fn finished_board(&mut self, def: DefId, board: &Board<'_>) -> Value {
        let Some(of) = self.w.beside(def, Space::Value, "FinishedBoard") else {
            return Value::Error;
        };
        let extent = board.port.extent();
        let subject = self.guest(board.statements.board.unwrap_or(Element::Instance(0)));
        let layers = i64::try_from(extent.copper_layers).unwrap_or(i64::MAX);
        let fields = vec![
            ("of".into(), subject),
            ("width".into(), self.length(extent.width)),
            ("height".into(), self.length(extent.height)),
            ("thickness".into(), self.length(extent.thickness)),
            ("copper_layers".into(), Value::Int(layers)),
            (
                "break_lines".into(),
                Value::Int(i64::try_from(extent.break_lines).unwrap_or(i64::MAX)),
            ),
            (
                "scores".into(),
                Value::Int(i64::try_from(extent.scores).unwrap_or(i64::MAX)),
            ),
        ];
        plain_struct(of, fields)
    }
    fn board(&self) -> Option<Rc<Board<'w>>> {
        self.finished.as_ref()?.board.clone()
    }

    pub(super) fn enum_value(&self, beside: DefId, name: &str, variant: &str) -> Option<Value> {
        let def = self.w.beside(beside, Space::Value, name)?;
        self.variant_of(def, variant, Vec::new())
    }

    fn variant_of(&self, def: DefId, variant: &str, data: Vec<(Option<Arc<str>>, Value)>) -> Option<Value> {
        let (_, variants) = self.w.signatures.enums.get(&def)?;
        let index = variants.iter().position(|v| v.name == variant)?;
        Some(Value::Variant {
            def,
            index: u32::try_from(index).ok()?,
            data: data.into(),
        })
    }

    /// A copper layer of the stackup by its role.
    pub(super) fn layer(&self, board: &Board<'_>, index: usize) -> Option<Value> {
        let def = self.w.program.std_def("layers", Space::Value, "Layer")?;
        let position = board.copper.iter().position(|c| *c == index)?;
        if position == 0 {
            self.variant_of(def, "top", Vec::new())
        } else if position + 1 == board.copper.len() {
            self.variant_of(def, "bottom", Vec::new())
        } else {
            let n = Value::Int(i64::try_from(position).ok()?);
            self.variant_of(def, "inner", vec![(None, n)])
        }
    }

    pub(super) fn item(&mut self, def: DefId, board: &Board<'_>, item: &Item) -> Value {
        let Some(of) = self.w.beside(def, Space::Value, "Item") else {
            return Value::Error;
        };
        let (kind, name) = match &item.owner {
            Owner::Pad { number, .. } => ("pad", number.as_str()),
            Owner::Copper { track: true, .. } => ("track", ""),
            Owner::Copper { track: false, .. } => ("area", ""),
            Owner::Via { .. } => ("via", ""),
            Owner::Part { .. } => ("part", ""),
            Owner::Marking { .. } => ("marking", ""),
            Owner::Region { .. } => ("region", ""),
            Owner::Bend { .. } => ("bend", ""),
            Owner::Body { .. } => ("body", ""),
            Owner::Board => ("board", ""),
            Owner::Statement(_) | Owner::Bundle { .. } | Owner::Keepin { .. } | Owner::BodyGap { .. } => {
                ("statement", "")
            }
        };
        let subject = board
            .element(item)
            .map_or(Value::None, |element| self.guest(element));
        let net = board.net(item.net.as_ref()).map(|element| self.guest(element));
        let on = item.net.as_deref().unwrap_or("–");
        plain_struct(
            of,
            vec![
                ("of".into(), subject),
                (
                    "kind".into(),
                    self.enum_value(def, "ItemKind", kind).unwrap_or(Value::Error),
                ),
                ("name".into(), Value::text(name)),
                ("net".into(), optional(net)),
                ("on".into(), Value::text(on)),
            ],
        )
    }

    pub(super) fn spot(&mut self, def: DefId, board: &Board<'_>, mut spot: Spot) -> Value {
        let (Some(of), Some(place)) = (
            self.w.beside(def, Space::Value, "Spot"),
            self.w.beside(def, Space::Value, "Place"),
        ) else {
            return Value::Error;
        };
        // Silkscreen is at fault for where it lies, whatever is under it.
        let leads = matches!(
            spot.items.first().map(|i| &i.owner),
            Some(Owner::Part { .. } | Owner::Marking { .. })
        ) && !spot.overlap;
        // A part gives way to an enclosure, and either to the board.
        let is_ranked = spot.items.iter().any(|i| {
            matches!(
                i.owner,
                Owner::Body { .. } | Owner::Board | Owner::Keepin { .. } | Owner::BodyGap { .. }
            )
        });
        if !leads
            && !is_ranked
            && let Some(design) = self.finished.as_ref().map(|f| f.design())
        {
            spot.items
                .sort_by_cached_key(|i| board.element(i).map(|e| fault(design, e)));
        }
        let items: Vec<Value> = spot.items.iter().map(|i| self.item(def, board, i)).collect();
        let what = spot.stated.as_ref().map(|(kind, ..)| match kind {
            StatedKind::TrackWidth => "track_width",
            StatedKind::Clearance => "clearance",
            StatedKind::BundleSpacing => "bundle_spacing",
            StatedKind::ZoneClearance => "zone_clearance",
            StatedKind::Drill => "drill",
        });
        let what = what.and_then(|w| self.enum_value(def, "StatedKind", w));
        let said = spot.said.as_ref();
        let detail = Value::text(said.map_or("", |s| s.detail.as_str()));
        let source = optional(said.and_then(|s| s.limit.as_deref()).map(Value::text));
        let area = spot.at.as_ref().and_then(region);
        let layer = spot.layer.and_then(|l| self.layer(board, l));
        let gap = spot.measured.then(|| metres(spot.size));
        let place = (area.is_some() || gap.is_some()).then(|| {
            let fields = vec![
                ("layer".into(), optional(layer)),
                ("area".into(), optional(area)),
                ("gap".into(), optional(gap)),
            ];
            Arc::new(Struct {
                def: place,
                fields,
                site: None,
                call: None,
            })
        });
        let fields = vec![
            ("items".into(), Value::List(items.into())),
            ("size".into(), self.length(spot.size)),
            ("limit".into(), self.length(spot.limit)),
            ("overlap".into(), Value::Bool(spot.overlap)),
            (
                "count".into(),
                Value::Int(i64::try_from(spot.count).unwrap_or(i64::MAX)),
            ),
            ("what".into(), optional(what)),
            ("place".into(), optional(place.clone().map(Value::Struct))),
            ("detail".into(), detail),
            ("source".into(), source),
            ("states".into(), Value::text(spot.states.join(", ").as_str())),
        ];
        if let (Some(place), Some(finished)) = (place, &mut self.finished) {
            finished.places.push((place, spot));
        }
        plain_struct(of, fields)
    }

    /// `copper_pairs`: the pieces with their areas, for the rules of a project.
    fn close_pieces(&mut self, def: DefId, board: &Board<'_>, within: Nm) -> Value {
        let Some(of) = self.w.beside(def, Space::Value, "CopperPiece") else {
            return Value::Error;
        };
        let mut out = Vec::new();
        for (a, b) in board.port.close_pieces(within) {
            let mut piece = |p: zap_geom::board::measure::Piece| {
                let shape = Region::from_shape(&p.shape, zap_geom::board::zones::TOLERANCE);
                let shape = shape.map_or(Value::Error, |r| Value::Geometry(Arc::new(Geometry::Region(r))));
                let net = board
                    .net(p.item.net.as_ref())
                    .map_or(Value::None, |e| self.guest(e));
                let subject = board.element(&p.item).map_or(Value::None, |e| self.guest(e));
                let layer = self.layer(board, p.layer).unwrap_or(Value::Error);
                plain_struct(
                    of,
                    vec![
                        ("net".into(), net),
                        ("layer".into(), layer),
                        ("shape".into(), shape),
                        ("of".into(), subject),
                    ],
                )
            };
            let pair = [piece(a), piece(b)];
            out.push(Value::Tuple(pair.into()));
        }
        Value::List(out.into())
    }

    /// The place of a finding as the board gave it: exact, with everything that is involved.
    pub(in super::super::super) fn spot_at(&self, place: &Value) -> Option<&Spot> {
        let Value::Struct(place) = place.plain() else {
            return None;
        };
        let places = &self.finished.as_ref()?.places;
        let found = places.iter().find(|(p, _)| Arc::ptr_eq(p, place));
        found.map(|(_, spot)| spot)
    }
}
