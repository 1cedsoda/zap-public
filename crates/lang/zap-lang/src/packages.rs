//! The land patterns of the parts of a design (spec section 14.2): the `package` module behind each part, elaborated,
//! with its facts as a footprint and its pads given to the pins.
//!
//! `std::package::pattern` says which module stands behind a `Package`, so nothing here knows a family. A module is
//! elaborated once per set of arguments, like any other ([`World::fragment`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use zap_base::diag::{Diagnostic, Severity};
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::PartFootprint;
use zap_geom::cad::Pose;
use zap_geom::footprint::{
    Area, Bounds, Density, Drill, Footprint, Line, Material, Options, Pad, PadKind, PinOrder, assign,
    pad_copper, placeholder, polygon, solids,
};
use zap_geom::layers::{Rel, SideKind};
use zap_geom::mech::posed;
use zap_geom::poly::Shape;
use zap_geom::value::{GeomError, Motion, Turn};
use zap_model::Path as ModelPath;

use super::facts::{codes, given, model_path};
use super::program::{DefId, Space};
use super::query::codes::{ASSERT_FAILED, GEOM_INVALID};
use super::query::design::Design;
use super::query::eval::Args;
use super::query::facts::Fact;
use super::query::fragment::{Finding, Fragment, PointRole};
use super::query::geometry::curves_of;
use super::query::path::{Key, Path};
use super::query::value::{Geometry, Loc, ModuleValue, Struct, Value};
use super::query::world::World;
use super::ty::Ty;

/// What the parts of a design look like on a board.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Packages {
    /// By path of the part; none for a footprint by name, which the project has, and for a package left open.
    pub parts: BTreeMap<ModelPath, PartFootprint>,
    /// With the path of the part.
    pub findings: Vec<(Path, Finding)>,
}

/// The land pattern that one set of arguments gives.
#[derive(Clone, Debug)]
pub struct Pattern {
    pub footprint: Arc<Footprint>,
    /// What is wrong with the module, at its own statements.
    pub findings: Vec<Finding>,
    /// Why a generated pattern does not exist for these arguments.
    pub refused: Vec<String>,
}

/// The land pattern of every part. `options` are the density and the values of the board's manufacturer.
pub fn build(w: &World<'_>, design: &Design, options: &Options) -> Packages {
    let mut maker = Maker {
        w,
        options,
        chosen: HashMap::new(),
        made: HashMap::new(),
        beside: super::facts::mech::device::beside(w, design),
        out: Packages::default(),
    };
    for (at, instance) in design.instances.iter().enumerate() {
        if w.is_component(instance.fragment.module) && instance.fragment.member("package").is_some() {
            maker.part(design, at);
        }
    }
    maker.unused();
    maker.out
}

/// The `package` modules of a project without a design, which are only checked.
pub fn alone(w: &World<'_>, options: &Options) -> Vec<(Path, Finding)> {
    let mut maker = Maker {
        w,
        options,
        chosen: HashMap::new(),
        made: HashMap::new(),
        beside: BTreeSet::new(),
        out: Packages::default(),
    };
    maker.unused();
    maker.out.findings
}
/// The module that makes the land pattern of a `Package`; `None` where no module does or it is not decided.
pub fn module_of(
    w: &World<'_>,
    package: &Value,
    pins: usize,
    part: Option<&Fragment>,
    options: &Options,
) -> Option<Arc<ModuleValue>> {
    chosen(
        w,
        "package/pattern",
        "pattern",
        &arguments(w, package, pins, part, options)?,
    )
}

/// A module of a project (`Custom(..)`) with the density and the drawing rules that std hands its own: it takes them by
/// parameters of these names and types, and what the part states itself stays.
fn completed(w: &World<'_>, module: &Arc<ModuleValue>, arguments: &[Value]) -> Arc<ModuleValue> {
    let Some(sig) = w.signatures.modules.get(&module.def) else {
        return Arc::clone(module);
    };
    let mut out = Arc::clone(module);
    for (name, given) in [
        ("density", arguments.get(DENSITY)),
        ("style", arguments.get(STYLE)),
    ] {
        let Some(given) = given else { continue };
        let is_taken = match (sig.param(name).map(|p| &p.ty), given) {
            (Some(Ty::Enum(of, _)), Value::Variant { def, .. }) => of == def,
            (Some(Ty::Struct(of, _)), Value::Struct(s)) => *of == s.def,
            _ => false,
        };
        if is_taken && !module.args.iter().any(|(n, _)| &**n == name) {
            Arc::make_mut(&mut out).args.push((name.into(), given.clone()));
        }
    }
    out
}

/// The module that a function of std chooses.
pub(super) fn chosen(
    w: &World<'_>,
    file: &str,
    function: &str,
    arguments: &[Value],
) -> Option<Arc<ModuleValue>> {
    let function = w.program.std_def(file, Space::Value, function)?;
    match given(Some(&w.apply(function, arguments)))? {
        Value::Module(m) => Some(Arc::clone(m)),
        _ => None,
    }
}

/// The places of the density and the style in [`arguments`].
const DENSITY: usize = 2;
const STYLE: usize = 5;

/// What `std::package::pattern` is called with for a part.
fn arguments(
    w: &World<'_>,
    package: &Value,
    pins: usize,
    part: Option<&Fragment>,
    options: &Options,
) -> Option<Vec<Value>> {
    let std = |name| w.program.std_def("package", Space::Value, name);
    let stated = |name| part.and_then(|p| p.member(name)).map(known);
    let density = match options.density {
        Density::Most => 0,
        Density::Nominal => 1,
        Density::Least => 2,
    };
    let density = Value::Variant {
        def: std("Density")?,
        index: density,
        data: Arc::from([]),
    };
    let millimetres = |v: Nm| Value::from(super::query::quantity::Quantity::nanometres(v));
    let style = Value::Struct(Arc::new(Struct {
        def: std("Style")?,
        fields: vec![
            ("silk_width".into(), millimetres(options.silk_width)),
            ("silk_clearance".into(), millimetres(options.silk_clearance)),
        ],
        site: None,
        call: None,
    }));
    Some(vec![
        known(package),
        Value::Int(i64::try_from(pins).ok()?),
        stated("density").unwrap_or(density),
        stated("land").unwrap_or(Value::None),
        stated("height").unwrap_or(Value::None),
        style,
    ])
}

/// A value with the phase-1 value of a parameter in its place.
pub(super) fn known(value: &Value) -> Value {
    match value.plain() {
        Value::Sym(s) => s.known().map_or(Value::None, Value::from),
        v => v.clone(),
    }
}

pub(super) fn length(value: Option<&Value>) -> Option<Nm> {
    // A quantity parameter of the module is a field, whose argument is its phase-1 value.
    match given(value)? {
        Value::Quantity(q) => coordinate(&q.single()?),
        Value::Sym(s) => coordinate(&s.known()?.single()?),
        _ => None,
    }
}

fn coordinate(metres: &zap_base::num::Bound) -> Option<Nm> {
    Nm::round_metres(metres).map(|(nm, _)| nm)
}

fn degrees(value: Option<&Value>) -> Option<zap_base::num::Bound> {
    match given(value)? {
        Value::Quantity(q) => q.single(),
        Value::Sym(s) => s.known()?.single(),
        _ => None,
    }
}

fn pair(value: Option<&Value>) -> Option<(Nm, Nm)> {
    match given(value)? {
        Value::Tuple(items) if items.len() == 2 => Some((length(items.first())?, length(items.get(1))?)),
        _ => None,
    }
}

pub(super) fn text(value: Option<&Value>) -> Option<&str> {
    match given(value)? {
        Value::Str(text) => Some(text),
        _ => None,
    }
}

pub(super) fn geometry(value: Option<&Value>) -> Option<&Geometry> {
    match given(value)? {
        Value::Geometry(g) => Some(g),
        _ => None,
    }
}

/// The pins of a part by path, in path order.
pub(super) fn pins(part: &Fragment) -> Vec<(u32, Path)> {
    let ports = (0..).zip(&part.points).filter(|(_, p)| p.role == PointRole::Port);
    let mut pins: Vec<(u32, Path)> = ports.map(|(i, p)| (i, p.path.clone())).collect();
    pins.sort_by(|a, b| a.1.cmp(&b.1));
    pins
}

struct Maker<'m, 'a> {
    w: &'m World<'a>,
    options: &'m Options,
    /// Parts mostly repeat a few packages.
    chosen: HashMap<Vec<Value>, Option<Arc<ModuleValue>>>,
    made: HashMap<(DefId, Args), Arc<Pattern>>,
    out: Packages,
    /// The parts that no pads are asked for: they stand beside the boards.
    beside: BTreeSet<usize>,
}

impl Maker<'_, '_> {
    fn part(&mut self, design: &Design, at: usize) {
        let instance = &design.instances[at];
        let part = &*instance.fragment;
        let pins = pins(part);
        let Some(package) = part.member("package") else {
            return;
        };
        let Some(arguments) = arguments(self.w, package, pins.len(), Some(part), self.options) else {
            return;
        };
        let w = self.w;
        let module = self.chosen.entry(arguments);
        let module = module.or_insert_with_key(|a| {
            let module = chosen(w, "package/pattern", "pattern", a)?;
            Some(completed(w, &module, a))
        });
        let Some(module) = module.clone() else {
            return;
        };
        let here = &instance.path;
        let pattern = self.pattern(&module);
        // The `let` that placed the part chose its package.
        let place = design
            .written_at(self.w, at)
            .unwrap_or_else(|| header(self.w, part.module, "package"));
        for why in &pattern.refused {
            let finding = Finding::error(ASSERT_FAILED, place, format!("no land pattern: {why}"));
            self.out.findings.push((here.clone(), finding));
        }
        if !pattern.refused.is_empty() {
            // The finding is made; without an entry the footprint library would find the same mistake again.
            let missing = PartFootprint {
                footprint: Arc::new(placeholder(pins.len())),
                placeholder: true,
                pins: vec![None; pins.len()],
                joined: Vec::new(),
                diagnostics: Vec::new(),
            };
            self.out.parts.insert(model_path(here), missing);
            return;
        }
        let paths: Vec<ModelPath> = pins.iter().map(|(_, p)| model_path(&here.join(p))).collect();
        let is_placeholder = self
            .w
            .is_std(module.def, "package/placeholder", "PlaceholderPackage");
        // The map is for the package that is still to be chosen; the numbers of the stand-in mean nothing.
        let stated = part.member("pads").filter(|_| !is_placeholder);
        let assignment = match stated.and_then(|v| v.elements()) {
            Some(map) => self.mapped(part, here, &pattern.footprint, &pins, &paths, &map),
            None => {
                let found = assign(&pattern.footprint, &paths);
                if !found.unassigned.is_empty() && !self.beside.contains(&at) {
                    let names: Vec<String> = found.unassigned.iter().map(|p| format!("`{p}`")).collect();
                    let message = format!(
                        "the land pattern `{}` has no pad for {}",
                        pattern.footprint.name,
                        names.join(", ")
                    );
                    let at = header(self.w, part.module, "package");
                    let finding = Finding::error(codes::PACKAGE_PAD, at, message);
                    self.out.findings.push((here.clone(), finding));
                }
                found.pads
            }
        };
        let joined = self.joined(part, here, &pins, &paths);
        self.out.parts.insert(
            model_path(here),
            PartFootprint {
                joined,
                footprint: Arc::clone(&pattern.footprint),
                placeholder: is_placeholder,
                pins: assignment,
                diagnostics: Vec::<Diagnostic>::new(),
            },
        );
    }

    /// The pads by the map that the part states.
    fn mapped(
        &mut self,
        part: &Fragment,
        here: &Path,
        footprint: &Footprint,
        pins: &[(u32, Path)],
        paths: &[ModelPath],
        map: &[(Key, Value)],
    ) -> Vec<Option<ModelPath>> {
        let mut out = vec![None; footprint.pads.len()];
        let mut wrong = Vec::new();
        let mut named = BTreeSet::new();
        for (key, pads) in map {
            let pin = key.to_string();
            let Some(at) = pins.iter().position(|(_, p)| key_is(key, p)) else {
                wrong.push(format!("`{pin}` is no pin of this part"));
                continue;
            };
            named.insert(at);
            for name in names(pads) {
                let mut found = false;
                for (slot, pad) in out.iter_mut().zip(&footprint.pads) {
                    if pad.number == name {
                        *slot = Some(paths[at].clone());
                        found = true;
                    }
                }
                if !found {
                    wrong.push(format!(
                        "`{pin}` is on the pad `{name}`, which the land pattern `{}` does not have",
                        footprint.name
                    ));
                }
            }
        }
        let open = (0..pins.len()).filter(|i| !named.contains(i));
        let open: Vec<String> = open.map(|i| format!("`{}`", pins[i].1)).collect();
        if !open.is_empty() {
            wrong.push(format!("no pad for {}", open.join(", ")));
        }
        if !wrong.is_empty() {
            let at = header(self.w, part.module, "pads");
            let finding = Finding::error(codes::PACKAGE_PAD, at, wrong.join("; "));
            self.out.findings.push((here.clone(), finding));
        }
        // A supply or an exposed pad left out of the map would stay open on the board without a word.
        let unconnected = part.member("unconnected").map(names).unwrap_or_default();
        let is_unnamed = |pad: &Pad| {
            let is_copper = !matches!(pad.kind, PadKind::Hole(_)) && !pad.number.is_empty();
            is_copper && !unconnected.contains(&pad.number)
        };
        let pads = out.iter().zip(&footprint.pads);
        let unnamed: BTreeSet<&str> = pads
            .filter(|(pin, pad)| pin.is_none() && is_unnamed(pad))
            .map(|(_, pad)| pad.number.as_str())
            .collect();
        if wrong.is_empty() && !unnamed.is_empty() {
            let unnamed: Vec<String> = unnamed.iter().map(|n| format!("`{n}`")).collect();
            let message = format!("no pin is on the pad {}", unnamed.join(", "));
            let finding = Finding::error(
                codes::PACKAGE_PAD_UNNAMED,
                header(self.w, part.module, "pads"),
                message,
            )
            .with_severity(Severity::Warning)
            .with_hint(
                "add it to its pin, or name it in `unconnected: PadId` if the datasheet leaves it open",
            );
            self.out.findings.push((here.clone(), finding));
        }
        out
    }

    /// The pins whose pads the part says it joins inside: `joined: {Pin: Bool}`.
    fn joined(
        &mut self,
        part: &Fragment,
        here: &Path,
        pins: &[(u32, Path)],
        paths: &[ModelPath],
    ) -> Vec<ModelPath> {
        let mut out = Vec::new();
        for (key, value) in part
            .member("joined")
            .and_then(|v| v.elements())
            .unwrap_or_default()
        {
            match pins.iter().position(|(_, p)| key_is(&key, p)) {
                Some(at) if flag(Some(&value), false) => out.push(paths[at].clone()),
                Some(_) => {}
                None => {
                    let at = header(self.w, part.module, "joined");
                    let finding =
                        Finding::error(codes::PACKAGE_PAD, at, format!("`{key}` is no pin of this part"));
                    self.out.findings.push((here.clone(), finding));
                }
            }
        }
        out
    }
    fn pattern(&mut self, module: &ModuleValue) -> Arc<Pattern> {
        let args = Args {
            values: module.args.clone(),
            ..Args::default()
        };
        let key = (module.def, args);
        if let Some(found) = self.made.get(&key) {
            return Arc::clone(found);
        }
        let fragment = self.w.fragment(key.0, key.1.clone());
        let made = Arc::new(read(self.w, &fragment, self.options));
        for finding in &made.findings {
            self.out.findings.push((Path::root(), finding.clone()));
        }
        self.made.insert(key, Arc::clone(&made));
        made
    }

    /// `package` modules of the project that no part uses are checked with their defaults.
    fn unused(&mut self) {
        let used: BTreeSet<DefId> = self.made.keys().map(|(def, _)| *def).collect();
        for def in self
            .w
            .modules_of("package")
            .filter(|def| !used.contains(def))
            .collect::<Vec<_>>()
        {
            self.pattern(&ModuleValue {
                def,
                args: Vec::new(),
            });
        }
    }
}

/// Whether a key of a `{Pin: T}` map is the pin at `path`.
pub(super) fn key_is(key: &Key, path: &Path) -> bool {
    match key {
        Key::Name(name) => **name == *path.to_string(),
        _ => false,
    }
}

pub(super) fn point(value: Option<&Value>) -> Option<Point2> {
    pair(value).map(|(x, y)| Point2::new(x, y))
}

pub(super) fn flag(value: Option<&Value>, otherwise: bool) -> bool {
    match given(value) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Cond(c)) => c.known().unwrap_or(otherwise),
        _ => otherwise,
    }
}

pub(super) fn variant<'a>(w: &World<'a>, value: Option<&Value>) -> Option<&'a str> {
    match given(value)? {
        Value::Variant { def, index, .. } => w.variant(*def, *index),
        _ => None,
    }
}

/// The layer of a drawing by its name in `std::layers`, and the side of the part it is on.
fn drawing_layer<'a>(w: &World<'a>, value: Option<&Value>) -> Option<(&'a str, Rel)> {
    let name = variant(w, value)?;
    let Value::Variant { data, .. } = given(value)? else {
        return None;
    };
    let side = data.first().and_then(|(_, side)| variant(w, Some(side)));
    let rel = if side == Some("far") { Rel::Far } else { Rel::Near };
    Some((name, rel))
}

/// The default of a parameter in the header of a module, or its name.
pub(super) fn header(w: &World<'_>, module: DefId, param: &str) -> Loc {
    let file = w.program.def(module).file;
    let sig = w.signatures.modules.get(&module);
    let span = sig.and_then(|s| s.param(param)).map(|p| p.span);
    w.loc(file, span.unwrap_or(w.program.def(module).span))
}

/// Why an elaborated module does not exist for its arguments: its assertions that fail.
pub(super) fn refusals(fragment: &Fragment) -> Vec<String> {
    let assertions = fragment.assertions.iter().filter(|a| a.guard.is_none());
    let failing = assertions.filter(|a| a.condition.known() == Some(false));
    let why = failing.map(|a| a.because.as_deref().unwrap_or("an assertion of its module fails"));
    why.map(str::to_owned).collect()
}

/// Facts of a module that are stated twice under one name.
pub(super) fn repeated(fragment: &Fragment) -> impl Iterator<Item = Finding> {
    fragment.repeated.iter().map(|(later, first)| {
        let message = "this is stated twice under one name";
        Finding::error(codes::FACT_DUPLICATE, *later, message)
            .with_label(*first, "first here")
            .with_hint("bind one of them with `let` to give it a name")
    })
}
/// The names of a `PadId`.
fn names(pads: &Value) -> Vec<String> {
    let one = |v: &Value| match v.plain() {
        Value::Str(s) => Some(s.to_string()),
        Value::Int(i) => Some(i.to_string()),
        _ => None,
    };
    match pads.plain() {
        Value::Struct(s) => s.field("names").map(names).unwrap_or_default(),
        Value::List(items) => items.iter().flat_map(names).collect(),
        v => one(v).into_iter().collect(),
    }
}

/// The facts of an elaborated `package` module as a footprint.
pub fn read(w: &World<'_>, fragment: &Fragment, options: &Options) -> Pattern {
    let mut reader = Reader {
        w,
        options,
        footprint: Footprint {
            name: w.name(fragment.module).to_owned(),
            pads: Vec::new(),
            courtyard: Vec::new(),
            silk: Vec::new(),
            fab: Vec::new(),
            areas: Vec::new(),
            body: zap_geom::footprint::Body3d::default(),
            pin_order: PinOrder::Sequential,
        },
        findings: fragment.findings.clone(),
    };
    reader.findings.extend(repeated(fragment));
    // A statement that states several facts gives them in the order of their names.
    let mut facts: Vec<&Fact> = fragment.facts.iter().filter(|f| f.guard.is_none()).collect();
    facts.sort_by_key(|f| f.loc);
    for fact in facts {
        reader.fact(fact);
    }
    reader.finish(refusals(fragment))
}

/// The layers on which the shape itself is what is made.
fn filled(layer: &str) -> Option<SideKind> {
    match layer {
        "silk" => Some(SideKind::Silk),
        "mask" => Some(SideKind::Mask),
        "paste" => Some(SideKind::Paste),
        _ => None,
    }
}

struct Reader<'r, 'a> {
    w: &'r World<'a>,
    options: &'r Options,
    footprint: Footprint,
    findings: Vec<Finding>,
}

impl<'a> Reader<'_, 'a> {
    fn wrong(&mut self, fact: &Fact, message: &str) {
        let finding = Finding::error(codes::PACKAGE_PAD, fact.loc, message);
        self.findings.push(finding);
    }

    fn fact(&mut self, fact: &Fact) {
        let def = self.w.program.def(fact.value.def);
        if !self.w.program.is_std(def.file) {
            return;
        }
        if let Some(finding) = super::facts::of_board_in_part(self.w, fact) {
            self.findings.push(finding);
            return;
        }
        let done = match def.name.as_str() {
            "Pad" => self.pad(fact),
            "Marking" => self.marking(fact),
            "Line" => self.line(fact),
            "Body" => self.body(fact),
            "Footprint" => {
                if let Some(name) = text(fact.value.field("name")) {
                    name.clone_into(&mut self.footprint.name);
                }
                if let Some(Value::Int(rows @ 2..)) = given(fact.value.field("rows")) {
                    let rows = u32::try_from(*rows).unwrap_or(u32::MAX);
                    self.footprint.pin_order = PinOrder::Interleaved { rows };
                }
                Some(Ok(()))
            }
            name => {
                if self.w.program.std_def("layout", Space::Value, name) == Some(fact.value.def) {
                    self.without_effect(fact, "this statement");
                }
                Some(Ok(()))
            }
        };
        if let Some(Err(error)) = done {
            let finding = Finding::error(GEOM_INVALID, fact.loc, error.description());
            self.findings.push(finding);
        }
    }

    /// Without a finding the author takes what a pattern cannot hold for stated: an area without copper, an opening.
    fn without_effect(&mut self, fact: &Fact, what: &str) {
        let message = format!("a land pattern does not hold {what}, and here it has no effect");
        let finding = Finding::error(codes::PACKAGE_STATEMENT, fact.loc, message)
            .with_hint("state it in the layout of the board, or of a module around the part");
        self.findings.push(finding);
    }

    /// `None` where a value has an error that is already reported.
    fn pad(&mut self, fact: &Fact) -> Option<Result<(), GeomError>> {
        let field = |name| fact.value.field(name);
        let (x, y) = pair(field("at"))?;
        let Geometry::Region(area) = geometry(field("shape"))? else {
            return None;
        };
        let center = Point2::new(x, y);
        let layers = variant(self.w, field("layers"))?;
        let through = layers == "through";
        let flag = |name| flag(field(name), true);
        let drill = length(field("drill")).map(Drill::round);
        let drill = drill.or(pair(field("slot")).map(|size| Drill { size }));
        let kind = match (through, drill) {
            (false, None) if layers == "far" => PadKind::SmdFar,
            (false, None) => PadKind::Smd,
            (true, Some(drill)) if flag("plated") => PadKind::Plated(drill),
            (true, Some(drill)) => PadKind::Hole(drill),
            (true, None) => {
                self.wrong(fact, "a pad through the board needs a `drill` or a `slot`");
                return None;
            }
            (false, Some(_)) => {
                self.wrong(fact, "a pad on one side has no hole; write `layers: through`");
                return None;
            }
        };
        let copper = match pad_copper(area) {
            Ok(copper) => copper,
            Err(e) => return Some(Err(e)),
        };
        let outline = copper.outline.map(|points| {
            let moved = |p: Point2| Point2::new(Nm(p.x.0 + center.x.0), Nm(p.y.0 + center.y.0));
            points.into_iter().map(moved).collect()
        });
        let paste = length(field("paste")).unwrap_or(self.options.paste);
        self.footprint.pads.push(Pad {
            number: text(field("id"))?.to_owned(),
            signal: text(field("pin")).map(str::to_owned),
            center,
            size: copper.size,
            shape: copper.shape,
            kind,
            mask: length(field("mask")).unwrap_or(self.options.mask),
            paste: (!through && flag("pasted")).then_some(paste),
            rotation: Angle::round_degrees(&degrees(field("rot"))?).map(|(a, _)| a)?,
            polygon: outline,
        });
        Some(Ok(()))
    }

    fn marking(&mut self, fact: &Fact) -> Option<Result<(), GeomError>> {
        let Geometry::Region(area) = geometry(fact.value.field("shape"))? else {
            return None;
        };
        let (layer, rel) = self.layer(fact)?;
        if let Some(kind) = filled(layer) {
            return Some(area.shape().map(|shape| self.area(kind, rel, &shape)));
        }
        let points = match polygon(area) {
            Ok(points) => points,
            // An area with holes is drawn by its edges.
            Err(_) if layer != "courtyard" => {
                for outline in area.outlines() {
                    match outline.flatten() {
                        Ok(points) => self.stroke(layer, points, self.options.fab_width, true),
                        Err(e) => return Some(Err(e)),
                    }
                }
                return Some(Ok(()));
            }
            Err(e) => return Some(Err(e)),
        };
        if layer == "courtyard" {
            self.footprint.courtyard = points;
        } else {
            self.stroke(layer, points, self.options.fab_width, true);
        }
        Some(Ok(()))
    }

    fn line(&mut self, fact: &Fact) -> Option<Result<(), GeomError>> {
        let curves = curves_of(given(fact.value.field("shape"))?)?;
        let (layer, rel) = self.layer(fact)?;
        let width = length(fact.value.field("width"))?;
        // The silkscreen of the part's own side has lines of its own, with the width that a fab has a minimum for.
        if let Some(kind) = filled(layer).filter(|kind| (*kind, rel) != (SideKind::Silk, Rel::Near)) {
            for curve in curves {
                match curve.drawn(width) {
                    Ok(shape) => self.area(kind, rel, &shape),
                    Err(e) => return Some(Err(e)),
                }
            }
            return Some(Ok(()));
        }
        for curve in curves {
            match curve.flatten() {
                Ok(points) => self.stroke(layer, points, width, curve.is_closed()),
                Err(e) => return Some(Err(e)),
            }
        }
        Some(Ok(()))
    }

    /// The layer of a drawing; one on a layer that a part does not draw on is reported.
    fn layer(&mut self, fact: &Fact) -> Option<(&'a str, Rel)> {
        let layer = drawing_layer(self.w, fact.value.field("layer"))?;
        if matches!(
            layer.0,
            "silk" | "mask" | "paste" | "courtyard" | "fab" | "assembly"
        ) {
            return Some(layer);
        }
        self.without_effect(fact, &format!("a shape on `{}`", layer.0));
        None
    }

    fn area(&mut self, kind: SideKind, rel: Rel, shape: &Shape) {
        self.footprint.areas.extend(Area::of(kind, rel, shape));
    }

    fn stroke(&mut self, layer: &str, mut points: Vec<Point2>, width: Nm, closed: bool) {
        if closed && points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        let line = Line {
            points,
            width,
            closed,
        };
        match layer {
            "silk" => self.footprint.silk.push(line),
            "fab" | "assembly" => self.footprint.fab.push(line),
            _ => {}
        }
    }

    fn body(&mut self, fact: &Fact) -> Option<Result<(), GeomError>> {
        let field = |name| fact.value.field(name);
        let Geometry::Solid(solid) = geometry(field("solid"))? else {
            return None;
        };
        let Some(Value::Tuple(at)) = given(field("at")) else {
            return None;
        };
        let (x, y, z) = (length(at.first())?, length(at.get(1))?, length(at.get(2))?);
        let turn = Turn::degrees(&degrees(field("rot"))?);
        let material = Material::named(variant(self.w, field("material"))?);
        let Some(Value::Tuple(tilt)) = given(field("tilt")) else {
            return None;
        };
        let rot = [tilt.first(), tilt.get(1), field("rot")];
        let [Some(a), Some(b), Some(c)] = rot.map(|v| Some(Angle::round_degrees(&degrees(v)?)?.0)) else {
            return None;
        };
        if a != Angle::ZERO || b != Angle::ZERO {
            let pose = Pose {
                at: [x, y, z],
                rot: [a, b, c],
            };
            return Some(posed(solid, material, &pose).map(|of| self.footprint.body.parts.extend(of.parts)));
        }
        let placed = || {
            let turned = solid.map(&Motion::Rotate {
                turn,
                about: Point2::ORIGIN,
            })?;
            let moved = turned.map(&Motion::Translate(zap_base::num::Vec2::new(x, y)))?;
            solids(&moved.raised(z)?)
        };
        match placed() {
            Ok(parts) => {
                for solid in parts {
                    self.footprint.body.push(material, solid);
                }
                Some(Ok(()))
            }
            Err(e) => Some(Err(e)),
        }
    }

    fn finish(mut self, refused: Vec<String>) -> Pattern {
        let footprint = &mut self.footprint;
        footprint.silk.sort();
        footprint.silk.dedup();
        footprint.areas.sort();
        footprint.areas.dedup();
        if footprint.courtyard.is_empty() {
            // Without a stated one the courtyard is the box around the pads: a part takes the room of its copper.
            let boxes = footprint.pads.iter().map(Pad::bounds).reduce(Bounds::union);
            footprint.courtyard = boxes.map(|b| b.corners()).unwrap_or_default();
        }
        Pattern {
            footprint: Arc::new(self.footprint),
            findings: self.findings,
            refused,
        }
    }
}
