//! The production settings of the context a design was built in (spec sections 10.1 and 10.3 to 10.6), as plain data.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Limits, Nm};
use zap_base::world::Date;
use zap_geom::layers::{FabProfile, Side, fab};
use zap_model::Path;

use super::super::program::{DefKind, Space};
use super::super::query::context::{self, Context};
use super::super::query::design::{self, Design};
use super::super::query::quantity::Quantity;
use super::super::query::select::Element;
use super::super::query::value::{Query, Struct, Value};
use super::super::query::world::World;
use super::assembly::{Assembly, Service};
use super::model;
use super::read::{Fields, Read};
use super::shape::given;
use super::target;

/// An amount in USD, from the least to the most.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Money {
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageKind {
    Fab,
    Smt,
    Tht,
    Hand,
    Test,
    Ship,
}

impl StageKind {
    pub fn name(self) -> &'static str {
        match self {
            StageKind::Fab => "fab",
            StageKind::Smt => "smt",
            StageKind::Tht => "tht",
            StageKind::Hand => "hand",
            StageKind::Test => "test",
            StageKind::Ship => "ship",
        }
    }

    /// Whether parts are put on the board in it.
    pub fn assembles(self) -> bool {
        matches!(self, StageKind::Smt | StageKind::Tht | StageKind::Hand)
    }
}

/// Where the parts of a stage come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stock {
    Provider,
    Consigned,
    Layers(Vec<SupplyLayer>),
}

/// One step of making the board (spec section 10.4).
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub kind: StageKind,
    /// `Jlcpcb`, `InHouse`, or the name of a `Custom` one; where to for `ship`.
    pub by: String,
    /// The provider is a `Custom` one: a `quote` module has its prices.
    pub custom: bool,
    pub target: Option<FabProfile>,
    /// What the stage states; one that states none gets the usual one of its provider ([`Production::assemblies`]).
    pub service: Option<Service>,
    /// The provider makes the panel.
    pub panel: bool,
    pub side: Side,
    /// The fitted components it handles, in path order; empty where the stage assembles nothing.
    pub parts: Vec<Path>,
    pub stock: Stock,
    pub per_joint: Money,
    /// What a `test` stage asks for.
    pub test: Option<TestSetup>,
}

/// How the board is touched in a `test` stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestSetup {
    /// The paths of the pins that needles may touch although their part stands on them.
    pub probes: Vec<Path>,
    /// The only side with needles.
    pub side: Option<Side>,
    pub min_pad: Nm,
    pub pitch: Nm,
}

impl Default for TestSetup {
    /// As `std::production` has it.
    fn default() -> TestSetup {
        TestSetup {
            probes: Vec::new(),
            side: None,
            min_pad: Nm(600_000),
            pitch: Nm(1_270_000),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryLayer {
    Project,
    Generic,
    Package(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SupplyLayer {
    Shelf(String),
    JlcpcbPrivate(String),
    Jlcpcb,
    Distributors(Vec<String>),
}

/// How part selection weighs offers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weights {
    /// By the names of `std::supply::Distributor`.
    pub distributors: Vec<String>,
    /// USD per distinct part whose offer has the attribute.
    pub fees: BTreeMap<String, f64>,
    /// USD for one full point of preference score.
    pub rate: f64,
    /// The components that may be chosen although they do not state what the part they stand for does.
    pub unrated: Vec<String>,
}

/// What a design is made with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Production {
    /// The name of the context; `None` for the unnamed one.
    pub context: Option<String>,
    /// The profile whose limits hold: the field `target`, else the one of the first `fab` stage, else the standard service of
    /// who makes the boards there.
    pub target: Option<FabProfile>,
    pub stages: Vec<Stage>,
    /// Everybody who puts parts on the board, with the service that does it.
    pub assemblies: Vec<Assembly>,
    /// The numbers of boards to quote, ascending.
    pub quantity: Vec<u64>,
    /// The number of boards parts are selected for.
    pub plan_quantity: u64,
    pub libraries: Vec<LibraryLayer>,
    pub supply: Vec<SupplyLayer>,
    /// Where the context states them.
    pub supply_at: Option<Span>,
    pub selection: Weights,
    /// The language of generated outputs.
    pub language: String,
    /// The release the build is compared with.
    pub base: Option<Base>,
    /// The change class allowed against it.
    pub allow: ChangeClass,
    /// What the design allows of its parts.
    pub allowances: Vec<Allowance>,
    /// What is made is a release.
    pub release: bool,
    /// What the design says of the market of its parts.
    pub markets: Vec<super::release::Market>,
    /// Where the parts and their land patterns come from, as the design says it.
    pub origins: Vec<super::release::Origin>,
    /// Where the limits of parts come from, as the design says it.
    pub limits: Vec<super::release::Limits>,
    /// The date waivers and offers are compared with, instead of the day of the build.
    pub date: Option<Date>,
    /// USD for one unit of each currency the context names.
    pub rates: BTreeMap<String, f64>,
    /// The finish of the first stackup the layout states, as `std::layers::Finish` names it; `None` without one.
    pub finish: Option<String>,
}

/// How much may change against a release, from least to most (spec section 10.6), as `std::design::ChangeClass`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChangeClass {
    Frozen,
    Sourcing,
    Value,
    Geometry,
    #[default]
    Structural,
}

impl ChangeClass {
    fn of(name: &str) -> Option<ChangeClass> {
        Some(match name {
            "Frozen" => ChangeClass::Frozen,
            "Sourcing" => ChangeClass::Sourcing,
            "Value" => ChangeClass::Value,
            "Geometry" => ChangeClass::Geometry,
            "Structural" => ChangeClass::Structural,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            ChangeClass::Frozen => "Frozen",
            ChangeClass::Sourcing => "Sourcing",
            ChangeClass::Value => "Value",
            ChangeClass::Geometry => "Geometry",
            ChangeClass::Structural => "Structural",
        }
    }
}

/// The release a build is compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub tag: String,
    /// The field of the context that states it.
    pub span: Span,
}

/// An `allow(x, class)`: what may change of `subject` and everything in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allowance {
    pub subject: Path,
    pub class: ChangeClass,
    pub span: Span,
}

/// Several contexts ordered together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Campaign {
    pub name: String,
    pub contexts: Vec<String>,
    pub span: Span,
}

/// The campaigns a project states as constants, in source order.
pub fn campaigns(w: &World<'_>) -> Vec<Campaign> {
    let of = w.program.std_def("build", Space::Value, "Campaign");
    let own = |def: &_| {
        let def = w.program.def(*def);
        def.kind == DefKind::Let && !w.program.is_std(def.file)
    };
    let campaign = |def| {
        let Value::Struct(s) = w.constant(def).plain().clone() else {
            return None;
        };
        let contexts = s.field("contexts").filter(|_| Some(s.def) == of)?.elements()?;
        let contexts = contexts.iter().filter_map(|(_, c)| match c.plain() {
            Value::Module(m) => Some(w.name(m.def).to_owned()),
            _ => None,
        });
        Some(Campaign {
            name: w.name(def).to_owned(),
            contexts: contexts.collect(),
            span: w.program.def(def).span,
        })
    };
    w.program.def_ids().filter(own).filter_map(campaign).collect()
}

/// The date of a context, for whoever judges the design by it.
pub(super) fn date_of(context: &Context) -> Option<Date> {
    match given(context.value("date"))? {
        Value::Date(text) => Date::parse(text).ok(),
        _ => None,
    }
}

/// The settings of the context `design` was built in. They need nothing of what its facts state, so a caller can know the
/// target before it lowers the design.
pub fn of(w: &World<'_>, design: &Design) -> Production {
    w.set_rates(design.context.value("rates"));
    build(&Read::new(w, design))
}

/// The stages of the context, in order.
pub(super) fn stages(read: &Read<'_, '_>) -> Vec<Stage> {
    let stated = items(given(read.design.context.value("stages")));
    stated.iter().filter_map(|s| read.stage(s)).collect()
}

/// The numbers of boards the context states.
pub(super) fn quantities(read: &Read<'_, '_>) -> Vec<u64> {
    given(read.design.context.value("quantity")).map_or_else(Vec::new, |q| read.counts(q))
}

/// The number of boards parts are selected for: the largest of `quantity` where the context states none.
fn boards(read: &Read<'_, '_>) -> u64 {
    let stated = given(read.design.context.value("plan_quantity")).and_then(|q| read.count(q));
    stated.unwrap_or_else(|| quantities(read).into_iter().max().unwrap_or(1))
}

/// [`boards`] where the context says how many.
pub(super) fn stated_boards(read: &Read<'_, '_>) -> Option<u64> {
    let is_stated = |name| read.design.context.field(name).is_some_and(|f| f.loc.is_some());
    (is_stated("quantity") || is_stated("plan_quantity")).then(|| boards(read))
}
fn build(read: &Read<'_, '_>) -> Production {
    let context = &read.design.context;
    let value = |name: &str| given(context.value(name));
    let stages = stages(read);
    let mut quantity: Vec<u64> = value("quantity").map_or_else(Vec::new, |q| read.counts(q));
    quantity.sort_unstable();
    quantity.dedup();
    let plan_quantity = boards(read);
    let word = |name: &str| value(name).and_then(|v| read.variant(v)).map(str::to_owned);
    Production {
        context: context.def().map(|d| read.w.name(d).to_owned()),
        target: read.target(&stages),
        plan_quantity,
        assemblies: read.assemblies(&stages, stated_boards(read)),
        quantity,
        libraries: items(value("libraries"))
            .iter()
            .filter_map(|l| read.library(l))
            .collect(),
        supply: read.layers(value("supply")),
        supply_at: context
            .field("supply")
            .and_then(|f| f.loc)
            .map(|loc| loc.span(read.w.program)),
        selection: read.weights(value("selection")),
        language: word("language").unwrap_or_else(|| "en".to_owned()),
        base: value("base").and_then(|v| match read.data(v)? {
            ("release", data) => Some(Base {
                tag: data.first().and_then(|(_, tag)| model::text(tag))?,
                span: context
                    .field("base")
                    .and_then(|f| f.loc)
                    .map_or(Span::DETACHED, |loc| loc.span(read.w.program)),
            }),
            _ => None,
        }),
        allow: word("allow")
            .and_then(|name| ChangeClass::of(&name))
            .unwrap_or_default(),
        allowances: read.allowances(),
        release: matches!(value("release"), Some(Value::Bool(true))),
        markets: super::release::markets(read),
        origins: super::release::origins(read),
        limits: super::release::limits(read),
        date: date_of(context),
        rates: read.rates(),
        finish: read.finish(),
        stages,
    }
}

fn items(value: Option<&Value>) -> Vec<Value> {
    let all = value.and_then(Value::elements).unwrap_or_default();
    all.into_iter().map(|(_, v)| v).collect()
}

fn part<'v>(data: &'v Fields, name: &str) -> Option<&'v Value> {
    given(
        data.iter()
            .find(|(n, _)| n.as_deref() == Some(name))
            .map(|(_, v)| v),
    )
}

fn first_text(data: &Fields) -> Option<String> {
    data.first().and_then(|(_, v)| model::text(v))
}

impl Read<'_, '_> {
    /// The profile the board is checked against.
    pub(super) fn target(&self, stages: &[Stage]) -> Option<FabProfile> {
        let of_context = given(self.design.context.value("target")).and_then(|v| self.profile(v));
        let fabs = || stages.iter().filter(|s| s.kind == StageKind::Fab);
        of_context
            .or_else(|| fabs().find_map(|s| s.target.clone()))
            .or_else(|| fabs().find_map(|s| fab::standard_of(&s.by).cloned()))
    }
    fn count(&self, value: &Value) -> Option<u64> {
        match self.counts(value)[..] {
            [one] => Some(one),
            _ => None,
        }
    }

    /// Every `allow(x, class)` in force.
    fn allowances(&self) -> Vec<Allowance> {
        let all = self.facts("design", "Allowance").filter_map(|(at, fact)| {
            let subject = self.instance(at, fact.value.field("subject")?)?;
            let class = self.variant(fact.value.field("class")?)?;
            Some(Allowance {
                subject: self.path_of(subject),
                class: ChangeClass::of(class)?,
                span: fact.loc.span(self.w.program),
            })
        });
        all.collect()
    }
    /// The whole numbers a value allows, one by one: `10 | 30`.
    fn counts(&self, value: &Value) -> Vec<u64> {
        if let Value::Choice(of) = value.plain() {
            return of.iter().flat_map(|one| self.counts(one)).collect();
        }
        let whole = |limits: &Limits| {
            let n = limits.point_value()?.exact().filter(|n| n.is_whole())?;
            u64::try_from(n.numerator()).ok()
        };
        let of = self.quantity(0, value);
        of.map_or_else(Vec::new, |q| q.parts().iter().filter_map(whole).collect())
    }

    pub(super) fn money(&self, value: Option<&Value>) -> Money {
        let of = |q: Quantity| {
            let parts = q.parts();
            let min = parts.first()?.lower()?.to_f64();
            let max = parts.last()?.upper()?.to_f64();
            Some(Money { min, max })
        };
        value
            .and_then(|v| self.quantity(0, v))
            .and_then(of)
            .unwrap_or_default()
    }

    fn finish(&self) -> Option<String> {
        let board = self.main_board();
        let regions = self
            .facts("layout", "StackupRegion")
            .filter(|(at, _)| *at == board);
        let first = regions.map(|(_, fact)| fact).min_by_key(|fact| {
            let span = fact.loc.span(self.w.program);
            (span.file, span.start)
        })?;
        let Value::Struct(stack) = first.value.field("stack")?.plain() else {
            return None;
        };
        self.variant(stack.field("finish")?).map(str::to_owned)
    }

    fn rates(&self) -> BTreeMap<String, f64> {
        let stated = self.design.context.value("rates").and_then(Value::elements);
        let rate = |(key, rate): (_, Value)| {
            let key: super::super::query::path::Key = key;
            let value = self.quantity(0, &rate)?.single()?.to_f64();
            Some((key.to_string().trim_matches('"').to_owned(), value))
        };
        stated.unwrap_or_default().into_iter().filter_map(rate).collect()
    }
    /// The name of a provider or distributor; a `Custom` one has it as data.
    pub(super) fn provider(&self, value: Option<&Value>) -> String {
        match value.and_then(|v| self.data(v)) {
            Some(("Custom", data)) => first_text(data).unwrap_or_default(),
            Some((name, _)) => name.to_owned(),
            None => String::new(),
        }
    }

    fn stage(&self, value: &Value) -> Option<Stage> {
        let (name, data) = self.data(value)?;
        let kind = match name {
            "fab" => StageKind::Fab,
            "smt" => StageKind::Smt,
            "tht" => StageKind::Tht,
            "hand" => StageKind::Hand,
            "test" => StageKind::Test,
            "ship" => StageKind::Ship,
            _ => return None,
        };
        let word = |name| part(data, name).and_then(|v| self.variant(v));
        let by = match kind {
            StageKind::Ship => first_text(data).unwrap_or_default(),
            _ => self.provider(part(data, "by")),
        };
        Some(Stage {
            kind,
            custom: part(data, "by").and_then(|v| self.variant(v)) == Some("Custom"),
            by,
            target: part(data, "target").and_then(|v| self.profile(v)),
            service: part(data, "service").and_then(|v| self.service(v)),
            panel: word("panel") == Some("provider"),
            side: match word("side") {
                Some("bottom") => Side::Bottom,
                _ => Side::Top,
            },
            parts: part(data, "parts").map_or_else(Vec::new, |v| self.fitted_parts(v)),
            stock: match part(data, "stock").and_then(|v| self.data(v)) {
                Some(("consigned", _)) => Stock::Consigned,
                Some(("layers", data)) => Stock::Layers(self.layers(data.first().map(|(_, v)| v))),
                _ => Stock::Provider,
            },
            per_joint: self.money(part(data, "per_joint")),
            test: (kind == StageKind::Test).then(|| self.test_setup(data)),
        })
    }

    fn test_setup(&self, data: &Fields) -> TestSetup {
        let usual = TestSetup::default();
        let length = |name: &str, usual: Nm| {
            let of = part(data, name).and_then(|v| self.quantity(0, v)?.single());
            of.and_then(|m| round_f64_to_i64(m.to_f64() * 1e9))
                .map_or(usual, Nm)
        };
        let mut probes: Vec<Path> = Vec::new();
        for element in part(data, "probes").map_or_else(Vec::new, |v| self.elements(0, v)) {
            match element {
                Element::Port(at, point) => probes.push(self.point_path(at, point)),
                Element::Net(net) => {
                    let pins = self.pins(Some(net));
                    probes.extend(pins.into_iter().map(|(at, point)| self.point_path(at, point)));
                }
                _ => {}
            }
        }
        probes.sort();
        probes.dedup();
        TestSetup {
            probes,
            side: match part(data, "side").and_then(|v| self.variant(v)) {
                Some("top") => Some(Side::Top),
                Some("bottom") => Some(Side::Bottom),
                _ => None,
            },
            min_pad: length("min_pad", usual.min_pad),
            pitch: length("pitch", usual.pitch),
        }
    }

    /// The fitted components among and inside the instances a value selects.
    fn fitted_parts(&self, value: &Value) -> Vec<Path> {
        self.components(value).into_iter().collect()
    }

    /// The set operations compare components: `all` has the modules too, and one of them would bring back a part inside it
    /// that `all - [ch[0].j]` takes out.
    fn components(&self, value: &Value) -> BTreeSet<Path> {
        let Value::Query(query) = value.plain() else {
            return self.inside(value);
        };
        let of = |q: &Arc<Query>| self.components(&Value::Query(q.clone()));
        match &**query {
            Query::Union(a, b) => &of(a) | &of(b),
            Query::Minus(a, b) => &of(a) - &of(b),
            Query::Common(a, b) => &of(a) & &of(b),
            _ => self.inside(value),
        }
    }

    fn inside(&self, value: &Value) -> BTreeSet<Path> {
        let mut out = BTreeSet::new();
        for element in self.elements(0, value) {
            let Element::Instance(at) = element else { continue };
            for i in self.design.subtree(at) {
                if self.is_component(i) && self.design.instances.get(i).is_some_and(|i| i.fitted) {
                    out.insert(self.path_of(i));
                }
            }
        }
        out
    }
    fn library(&self, value: &Value) -> Option<LibraryLayer> {
        Some(match self.data(value)? {
            ("project", _) => LibraryLayer::Project,
            ("generic", _) => LibraryLayer::Generic,
            ("package", data) => LibraryLayer::Package(first_text(data)?),
            _ => return None,
        })
    }

    fn layers(&self, value: Option<&Value>) -> Vec<SupplyLayer> {
        let layer = |v: &Value| {
            Some(match self.data(v)? {
                ("shelf", data) => SupplyLayer::Shelf(first_text(data)?),
                ("jlcpcb_private", data) => SupplyLayer::JlcpcbPrivate(first_text(data)?),
                ("jlcpcb", _) => SupplyLayer::Jlcpcb,
                ("distributors", data) => {
                    let all = items(data.first().map(|(_, v)| v));
                    SupplyLayer::Distributors(all.iter().map(|d| self.provider(Some(d))).collect())
                }
                _ => return None,
            })
        };
        items(value).iter().filter_map(layer).collect()
    }

    fn weights(&self, value: Option<&Value>) -> Weights {
        let Some(Value::Struct(s)) = value else {
            return Weights::default();
        };
        let fees = s.field("fees").and_then(Value::elements).unwrap_or_default();
        Weights {
            distributors: items(s.field("distributors"))
                .iter()
                .map(|d| self.provider(Some(d)))
                .collect(),
            fees: fees
                .into_iter()
                .map(|(key, fee)| {
                    (
                        key.to_string().trim_matches('"').to_owned(),
                        self.money(Some(&fee)).max,
                    )
                })
                .collect(),
            rate: self.money(s.field("rate")).max,
            unrated: items(s.field("unrated"))
                .iter()
                .filter_map(|of| match of.plain() {
                    Value::Module(m) => Some(self.w.name(m.def).to_owned()),
                    _ => None,
                })
                .collect(),
        }
    }

    /// A `FabProfile` of std as the engines read it. One of the known fabs has its name and its record of what was
    /// checked against the fab's table; another one is named after the constant that holds it.
    fn profile(&self, value: &Value) -> Option<FabProfile> {
        let Value::Struct(s) = value else { return None };
        let length = |name: &str| self.length(0, s.field(name)).unwrap_or(Nm::ZERO);
        let layers = s.field("copper_layers").and_then(|v| self.count(v))?;
        let mut out = FabProfile {
            name: Cow::Borrowed(""),
            copper_layers: usize::try_from(layers).ok()?,
            board_thickness: length("board_thickness"),
            min_track: length("min_track"),
            min_clearance: length("min_clearance"),
            min_drill: length("min_drill"),
            min_annular_ring: length("min_annular_ring"),
            min_via_drill: length("min_via_drill"),
            min_via_annular_ring: length("min_via_annular_ring"),
            min_hole_to_hole: length("min_hole_to_hole"),
            min_via_hole_to_hole: length("min_via_hole_to_hole"),
            min_hole_to_copper: length("min_hole_to_copper"),
            min_edge_clearance: length("min_edge_clearance"),
            mask_expansion: length("mask_expansion"),
            min_mask_sliver: length("min_mask_sliver"),
            min_silk_width: length("min_silk_width"),
            min_silk_to_pad: length("min_silk_to_pad"),
            min_silk_gap: length("min_silk_gap"),
            track: length("track"),
            clearance: length("clearance"),
            via_drill: length("via_drill"),
            via_diameter: length("via_diameter"),
            process: s
                .field("process")
                .and_then(|v| target::process(self.variant(v)?))
                .map(Cow::Borrowed),
            maker: s
                .field("maker")
                .map(|v| self.provider(Some(v)))
                .filter(|name| !name.is_empty())
                .map(Cow::Owned),
            checked: &[],
        };
        for known in fab::names().iter().filter_map(|n| fab::profile(n)) {
            out.name.clone_from(&known.name);
            out.checked = known.checked;
            if out == *known {
                return Some(out);
            }
        }
        out.checked = &[];
        out.name = Cow::Owned(
            self.constant_name(s, false)
                .unwrap_or_else(|| "custom".to_owned()),
        );
        Some(out)
    }

    /// The first constant of the project, or of std, with this value.
    pub(super) fn constant_name(&self, value: &Struct, of_std: bool) -> Option<String> {
        let p = self.w.program;
        let mut lets = p.def_ids().filter(|d| {
            let def = p.def(*d);
            def.kind == DefKind::Let && p.is_std(def.file) == of_std
        });
        let found =
            lets.find(|d| matches!(self.w.constant(*d).plain(), Value::Struct(s) if **s == *value))?;
        Some(self.w.name(found).to_owned())
    }
}

impl Production {
    /// The reference format of spec section 16.7.
    fn text(&self, out: &mut String) {
        let _ = writeln!(out, "context {}", self.context.as_deref().unwrap_or("(unnamed)"));
        if let Some(target) = &self.target {
            let _ = writeln!(out, "  target {}", target.name);
        }
        let quantity: Vec<String> = self.quantity.iter().map(u64::to_string).collect();
        let _ = writeln!(
            out,
            "  quantity {}, plan {}",
            quantity.join(" | "),
            self.plan_quantity
        );
        let _ = writeln!(out, "  language {}", self.language);
        if self.release {
            out.push_str("  release\n");
        }
        if let Some(base) = &self.base {
            let _ = writeln!(out, "  base {}, allow {}", base.tag, self.allow.name());
        }
        for stage in &self.stages {
            let _ = write!(out, "  {} {}", stage.kind.name(), stage.by);
            if !stage.parts.is_empty() {
                let parts: Vec<String> = stage.parts.iter().map(ToString::to_string).collect();
                let _ = write!(out, ": {}", parts.join(", "));
            }
            out.push('\n');
        }
    }
}

/// Every context of a program with the parts it leaves out, and the campaigns (spec section 16.7).
pub fn context_list(w: &World<'_>) -> String {
    let mut out = String::new();
    for def in context::all(w.program) {
        let Some(design) = design::build_in(w, Some(def)) else {
            continue;
        };
        of(w, &design).text(&mut out);
        let root = design.instances.first().map_or("", |i| w.name(i.fragment.module));
        let _ = writeln!(out, "  root {root}");
        let left_out = design.instances.iter().enumerate();
        let left_out = left_out.filter(|(i, of)| !of.fitted && w.is_component(of.fragment.module) && *i > 0);
        let paths: Vec<String> = left_out.map(|(_, of)| of.path.to_string()).collect();
        if !paths.is_empty() {
            let _ = writeln!(out, "  not fitted {}", paths.join(", "));
        }
    }
    for campaign in campaigns(w) {
        let _ = writeln!(
            out,
            "campaign {}: {}",
            campaign.name,
            campaign.contexts.join(", ")
        );
    }
    out
}
