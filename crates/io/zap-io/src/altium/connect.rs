//! Connectivity of a project as Altium computes it (`docs/altium-format.md` of universal-netlist, Apache-2.0, and Altium's
//! guide on connectivity). On a sheet, things join that touch, and what has one name: net labels with power ports, ports
//! with ports. Across sheets a port joins the entry of its name on the symbol that placed the sheet, power ports join
//! everywhere (not in a strict hierarchy), ports and net labels as far as the project's scope lets them. A sheet placed
//! more than once, or by `Repeat(..)`, is there once per channel, with parts and nets of its own.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Angle, Nm};

use crate::altium::error::AltiumError;
use crate::altium::project::{Project, Scope};
use crate::altium::record::Units;
use crate::altium::sch::{At, Component, Entry, Line, NEAR, Pin, Sheet, Symbol};
use crate::kicad::sch::{Orient, Pt};
use crate::kicad::symbol::{LibPin, LibSymbol, PinType};
use crate::kicad::{Bundle, Called, Loss, Net, Netlist, Part};

mod bundle;
mod name;
#[cfg(test)]
mod tests;

use bundle::{BundleKey, Bundles};
use name::{Range, designator_key};

/// One placed copy of a sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    /// Index into [`Design::sheets`].
    pub sheet: usize,
    pub parent: Option<usize>,
    /// The symbol of the parent that placed it, and the channel where the symbol repeats.
    pub symbol: usize,
    pub channel: Option<i64>,
    /// The channels from the top.
    pub path: Vec<String>,
}

/// A project with the sheets it has, placed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Design {
    pub project: Project,
    /// By path relative to the project.
    pub sheets: Vec<(String, Sheet)>,
    pub instances: Vec<Instance>,
    pub losses: Vec<Loss>,
}

const MAX_INSTANCES: usize = 10_000;
/// More channels than any board has: a range past it is a typing error.
const MAX_CHANNELS: i64 = 1_024;

/// The name of a sheet's file, by which symbols and the project agree: a symbol can leave out folder and ending.
fn sheet_name(path: &str) -> String {
    let name = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .trim()
        .to_ascii_lowercase();
    name.strip_suffix(SHEET).map_or(name.clone(), str::to_owned)
}

const SHEET: &str = ".schdoc";

impl Symbol {
    /// The channels it places: `None` for the one of a plain symbol.
    fn channels(&self) -> Vec<(Option<i64>, String)> {
        match repeat(&self.designator) {
            Some((name, Some((from, to)))) if from != to && (to - from).abs() < MAX_CHANNELS => {
                let (from, to) = (from.min(to), from.max(to));
                (from..=to).map(|n| (Some(n), format!("{name}{n}"))).collect()
            }
            Some((name, _)) => vec![(None, name.to_owned())],
            None => vec![(None, self.designator.clone())],
        }
    }
}

/// `Repeat(NAME,1,4)` or `Repeat(NAME)`.
fn repeat(text: &str) -> Option<(&str, Option<(i64, i64)>)> {
    let text = text.trim();
    let head = text.get(..7).filter(|h| h.eq_ignore_ascii_case("repeat("))?;
    let inside = text[head.len()..].strip_suffix(')')?;
    let mut parts = inside.split(',').map(str::trim);
    let name = parts.next()?;
    let range = parts
        .next()
        .and_then(|a| a.parse().ok())
        .zip(parts.next().and_then(|b| b.parse().ok()));
    Some((name, range))
}

/// Reads a project and, through `read` (a path relative to the project), its sheets.
pub fn load(project: &[u8], read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Design, AltiumError> {
    let project = Project::parse(project);
    let mut paths: Vec<String> = Vec::new();
    for path in &project.documents {
        if path.to_ascii_lowercase().ends_with(SHEET) {
            paths.push(path.clone());
        }
    }
    Design::of(project, paths, read)
}

/// One sheet on its own, without a project.
pub fn load_sheet(path: &str, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Design, AltiumError> {
    Design::of(Project::default(), vec![path.to_owned()], read)
}

impl Design {
    fn of(
        project: Project,
        mut paths: Vec<String>,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<Design, AltiumError> {
        let mut out = Design {
            project,
            ..Design::default()
        };
        // A symbol can name a sheet that is not in the list of the project's documents.
        let mut next = 0;
        while next < paths.len() {
            let path = paths[next].clone();
            next += 1;
            let Some(bytes) = read(&path) else {
                out.losses.push(Loss::new(
                    "schematic.sheet",
                    format!("the sheet `{path}` was not found"),
                ));
                continue;
            };
            let sheet = Sheet::parse(&bytes)?;
            for symbol in &sheet.symbols {
                let known = |p: &String| sheet_name(p) == sheet_name(&symbol.file);
                if !symbol.file.is_empty() && !paths.iter().any(known) {
                    let ending = if symbol.file.to_ascii_lowercase().ends_with(SHEET) {
                        ""
                    } else {
                        ".SchDoc"
                    };
                    paths.push(format!("{}{ending}", symbol.file));
                }
            }
            out.sheets.push((path, sheet));
        }
        out.place();
        Ok(out)
    }

    fn find(&self, file: &str) -> Option<usize> {
        let wanted = sheet_name(file);
        self.sheets.iter().position(|(p, _)| sheet_name(p) == wanted)
    }

    /// The instances, tops first, each before what it places.
    fn place(&mut self) {
        let placed: BTreeSet<usize> = (self.sheets.iter())
            .flat_map(|(_, s)| &s.symbols)
            .filter_map(|s| self.find(&s.file))
            .collect();
        let all_placed = placed.len() == self.sheets.len();
        for sheet in 0..self.sheets.len() {
            if all_placed || !placed.contains(&sheet) {
                self.instances.push(Instance {
                    sheet,
                    parent: None,
                    symbol: 0,
                    channel: None,
                    path: Vec::new(),
                });
            }
        }
        let mut next = 0;
        while next < self.instances.len() {
            let instance = self.instances[next].clone();
            let mut above = vec![instance.sheet];
            let mut up = instance.parent;
            while let Some(i) = up {
                above.push(self.instances[i].sheet);
                up = self.instances[i].parent;
            }
            let symbols = &self.sheets[instance.sheet].1.symbols;
            if self.instances.len() < MAX_INSTANCES {
                for (k, symbol) in symbols.iter().enumerate() {
                    // A sheet that places itself, at whatever depth, would have no end.
                    let Some(sheet) = self.find(&symbol.file).filter(|s| !above.contains(s)) else {
                        continue;
                    };
                    for (channel, room) in symbol.channels() {
                        let mut path = instance.path.clone();
                        path.push(room);
                        self.instances.push(Instance {
                            sheet,
                            parent: Some(next),
                            symbol: k,
                            channel,
                            path,
                        });
                    }
                }
            }
            next += 1;
        }
    }

    /// The scope, with what `Automatic` stands for.
    fn scope(&self) -> Scope {
        match self.project.scope {
            Scope::Automatic => {
                let mut sheets = self.sheets.iter().map(|(_, s)| s);
                if sheets
                    .clone()
                    .any(|s| s.symbols.iter().any(|s| !s.entries.is_empty()))
                {
                    Scope::Hierarchical
                } else if sheets.any(|s| !s.ports.is_empty()) {
                    Scope::Flat
                } else {
                    Scope::Global
                }
            }
            scope => scope,
        }
    }

    /// For every instance its number among the instances of its sheet, from 1, and its room; `None` for the only one.
    fn channels(&self) -> Vec<Option<(usize, String)>> {
        let mut out = vec![None; self.instances.len()];
        for sheet in 0..self.sheets.len() {
            let mut of: Vec<usize> = (0..self.instances.len())
                .filter(|i| self.instances[*i].sheet == sheet)
                .collect();
            if of.len() < 2 {
                continue;
            }
            // Of symbols with one name the later comes first.
            of.sort_by_key(|i| {
                let instance = &self.instances[*i];
                let path: Vec<_> = instance.path.iter().map(|p| name::natural(p)).collect();
                (path, std::cmp::Reverse((instance.parent, instance.symbol)))
            });
            let mut rooms: BTreeMap<String, usize> = BTreeMap::new();
            for i in &of {
                *rooms.entry(self.room(*i)).or_default() += 1;
            }
            let mut seen: BTreeMap<String, usize> = BTreeMap::new();
            for (n, i) in of.into_iter().enumerate() {
                let mut room = self.room(i);
                if rooms.get(&room).is_some_and(|n| *n > 1) {
                    let nth = seen.entry(room.clone()).or_default();
                    *nth += 1;
                    room = format!("{room}{}", self.ordinal(*nth));
                }
                out[i] = Some((n + 1, room));
            }
        }
        out
    }

    fn ordinal(&self, n: usize) -> String {
        if self.project.rooms_in_letters {
            name::letter(n)
        } else {
            n.to_string()
        }
    }

    fn room(&self, instance: usize) -> String {
        let instance = &self.instances[instance];
        let last = instance
            .path
            .last()
            .map(|p| p.replace(' ', ""))
            .unwrap_or_default();
        match instance.channel {
            Some(n) if self.project.rooms_in_letters => {
                let name = last.strip_suffix(&n.to_string()).unwrap_or(&last);
                format!("{name}{}", name::letter(usize::try_from(n).unwrap_or(0)))
            }
            _ => last,
        }
    }

    /// The text `=Name` stands for: a parameter of the part, the sheet or the project.
    fn resolve(&self, text: &str, part: Option<&Component>, sheet: &Sheet) -> String {
        let mut text = text.to_owned();
        for _ in 0..8 {
            let Some(name) = text.strip_prefix('=') else { break };
            let same = |(n, _): &&(String, String)| n.eq_ignore_ascii_case(name);
            let own = part.and_then(|p| p.parameters.iter().find(same));
            let found = own.or_else(|| sheet.parameters.iter().find(same));
            let found = found.or_else(|| self.project.parameters.iter().find(same));
            text = found.map(|(_, v)| v.clone()).unwrap_or_default();
        }
        text
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Wire(usize, usize),
    /// Things drawn at a point, by their kind and number.
    Power(usize, usize),
    Label(usize, usize),
    Port(usize, usize),
    Entry(usize, usize, usize),
    Member(usize, usize, usize),
    Junction(usize, usize),
    NoConnect(usize, usize),
    Directive(usize, usize),
    Pin(String, String),
    /// Net labels and power ports of one name on one sheet.
    OnSheet(usize, String),
    /// The port of a sheet, which is also where the entries of its symbol go.
    PortOf(usize, String),
    BusMember(usize, usize, String),
    /// A member of a bundle.
    Harness(usize, String),
    AnyPort(String),
    Everywhere(String),
}

/// A set of groups that join.
#[derive(Clone, Debug)]
struct Union<K> {
    index: BTreeMap<K, usize>,
    parent: Vec<usize>,
}

impl<K> Default for Union<K> {
    fn default() -> Union<K> {
        Union {
            index: BTreeMap::new(),
            parent: Vec::new(),
        }
    }
}

impl<K: Ord> Union<K> {
    fn id(&mut self, key: K) -> usize {
        let new = self.parent.len();
        let id = *self.index.entry(key).or_insert(new);
        if id == new {
            self.parent.push(new);
        }
        id
    }

    fn root(&mut self, mut a: usize) -> usize {
        while self.parent[a] != a {
            self.parent[a] = self.parent[self.parent[a]];
            a = self.parent[a];
        }
        a
    }

    /// Whether they were apart.
    fn join(&mut self, a: K, b: K) -> bool {
        let (a, b) = (self.id(a), self.id(b));
        self.join_ids(a, b)
    }

    fn join_ids(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.root(a), self.root(b));
        self.parent[a.max(b)] = a.min(b);
        a != b
    }
}

fn near(a: At, b: At) -> bool {
    on_segment(a, b, b)
}

/// Whether `p` touches the line from `a` to `b`.
fn on_segment(p: At, a: At, b: At) -> bool {
    let Units(reach) = NEAR;
    let wide =
        |p: i64, a: i64, b: i64| p >= a.min(b).saturating_sub(reach) && p <= a.max(b).saturating_add(reach);
    if !wide(p.x, a.x, b.x) || !wide(p.y, a.y, b.y) {
        return false;
    }
    let sub = |a: i64, b: i64| i128::from(a) - i128::from(b);
    let (dx, dy) = (sub(b.x, a.x), sub(b.y, a.y));
    let (px, py) = (sub(p.x, a.x), sub(p.y, a.y));
    let length2 = dx * dx + dy * dy;
    let along = px * dx + py * dy;
    let reach2 = i128::from(reach) * i128::from(reach);
    let to = |x: i128, y: i128| x * x + y * y <= reach2;
    if along <= 0 {
        return to(px, py);
    }
    if along >= length2 {
        return to(px - dx, py - dy);
    }
    let cross = px * dy - py * dx;
    // Half a step off a line of any length: the box above bounds the numbers.
    cross
        .checked_mul(cross)
        .is_some_and(|c| c <= reach2.saturating_mul(length2))
}

fn on_line(p: At, line: &Line) -> bool {
    match line.as_slice() {
        [only] => near(p, *only),
        line => line.windows(2).any(|w| on_segment(p, w[0], w[1])),
    }
}

/// Whether a corner or an end of one line touches the other.
fn lines_touch(a: &Line, b: &Line) -> bool {
    a.iter().any(|p| on_line(*p, b)) || b.iter().any(|p| on_line(*p, a))
}

fn upper(name: &str) -> String {
    name.trim().to_ascii_uppercase()
}

/// A place in a schematic as KiCad has it: nanometers, +y down.
fn kicad(at: At) -> Pt {
    let nm = |v: i64| (i128::from(v) * 254 + 50).div_euclid(100);
    let nm = |v: i64| i64::try_from(nm(v)).unwrap_or(0);
    Pt {
        x: nm(at.x),
        y: -nm(at.y),
    }
}

fn pin_type(pin: &Pin) -> PinType {
    match pin.electrical {
        0 => PinType::Input,
        1 => PinType::Bidirectional,
        2 => PinType::Output,
        3 => PinType::OpenCollector,
        4 => PinType::Passive,
        5 => PinType::TriState,
        6 => PinType::OpenEmitter,
        7 => PinType::PowerIn,
        _ => PinType::Unspecified,
    }
}

/// `C\S\` has a bar over both letters, which KiCad writes `~{CS}`.
fn pin_name(name: &str) -> String {
    match name.replace('\\', "") {
        plain if plain.len() < name.len() => format!("~{{{plain}}}"),
        plain => plain,
    }
}

/// The pins of a component as they are in its library: the sheet has them turned and mirrored.
pub(super) fn library_symbol(id: &str, component: &Component) -> LibSymbol {
    let back = |p: At| -> (i64, i64) {
        let (x, y) = (p.x - component.at.x, p.y - component.at.y);
        let (x, y) = [(x, y), (y, -x), (-x, -y), (-y, x)][component.quarter.rem_euclid(4) as usize];
        if component.mirrored { (-x, y) } else { (x, y) }
    };
    let nm = |v: i64| Units(v).nm();
    let pins = component
        .pins
        .iter()
        .filter(|p| p.mode == component.mode)
        .map(|pin| {
            let ((tx, ty), (bx, by)) = (back(pin.tip), back(pin.body));
            let quarter = match ((bx - tx).signum(), (by - ty).signum()) {
                (0, 1) => 1,
                (-1, 0) => 2,
                (0, -1) => 3,
                _ => 0,
            };
            LibPin {
                number: pin.number.clone(),
                name: pin_name(&pin.name),
                kind: pin_type(pin),
                at: (nm(tx), nm(ty)),
                angle: Angle(quarter * 90_000_000),
                // Along one axis.
                length: nm((bx - tx).abs() + (by - ty).abs()),
                unit: u32::try_from(pin.part.max(0)).unwrap_or(0),
                style: 0,
                hidden: pin.hidden,
                shape: match (pin.inverted, pin.clock) {
                    (true, true) => "inverted_clock",
                    (true, false) => "inverted",
                    (false, true) => "clock",
                    (false, false) => "line",
                }
                .to_owned(),
            }
        });
    LibSymbol {
        id: id.to_owned(),
        power: false,
        pins: pins.collect(),
        description: component.description.clone(),
        reference: component
            .designator
            .trim_end_matches(|c: char| c.is_ascii_digit() || c == '?')
            .to_owned(),
        value: String::new(),
        footprint: component.footprint.clone(),
        extends: None,
    }
}

/// Two drawings of one part have the same pins, wherever they are.
fn same_pins(a: &LibSymbol, b: &LibSymbol) -> bool {
    let of = |s: &LibSymbol| {
        let pins = s
            .pins
            .iter()
            .map(|p| (p.number.clone(), p.name.clone(), p.kind, p.unit));
        pins.collect::<BTreeSet<_>>()
    };
    of(a) == of(b)
}

fn in_mask(at: At, sheet: &Sheet) -> bool {
    let inside = |v: i64, a: i64, b: i64| v >= a.min(b) && v <= a.max(b);
    sheet
        .masks
        .iter()
        .any(|[a, b]| inside(at.x, a.x, b.x) && inside(at.y, a.y, b.y))
}

/// Takes the pins, names and marks of one net together.
#[derive(Default)]
struct Group {
    pins: BTreeSet<(String, String)>,
    names: Vec<name::Candidate>,
    /// The instances it is on, and those it leaves by a port.
    on: BTreeSet<usize>,
    out_of: BTreeSet<usize>,
    /// A port, harness or name that reaches other sheets; the last two do so from everywhere.
    leaves: bool,
    is_shared: bool,
    power: bool,
    no_connect: bool,
    shape: Option<&'static str>,
    called: Vec<Called>,
    directives: Vec<(usize, usize)>,
}

struct Connector<'d> {
    design: &'d Design,
    scope: Scope,
    channels: Vec<Option<(usize, String)>>,
    /// The names of all power ports of the project.
    supplies: BTreeSet<String>,
    nets: Union<Key>,
    bundles: Bundles,
    /// (connector, member) of the entries that carry a signal, with where they are.
    members: Vec<(BundleKey, String, Key)>,
    /// The members of each bundle.
    harnessed: BTreeMap<usize, BTreeSet<String>>,
    out: Netlist,
    /// The parts by their sheet and record, to find who uses a designator twice.
    drawn: BTreeSet<(String, i64)>,
    unannotated: usize,
}

/// The nets of a design.
pub fn connect(design: &Design) -> Netlist {
    let mut c = Connector {
        design,
        scope: design.scope(),
        channels: design.channels(),
        supplies: (design.sheets.iter())
            .flat_map(|(_, s)| &s.power)
            .map(|p| upper(&p.text))
            .collect(),
        nets: Union::default(),
        bundles: Bundles::default(),
        members: Vec::new(),
        harnessed: BTreeMap::new(),
        out: Netlist::default(),
        drawn: BTreeSet::new(),
        unannotated: 0,
    };
    c.out.losses.extend(design.losses.iter().cloned());
    c.libraries();
    for i in 0..design.instances.len() {
        c.sheet(i);
    }
    c.bundles.settle();
    for (connector, member, key) in std::mem::take(&mut c.members) {
        let bundle = c.bundles.root(connector);
        c.harnessed.entry(bundle).or_default().insert(member.clone());
        c.nets.join(key, Key::Harness(bundle, member));
    }
    if c.unannotated > 0 {
        c.out.losses.push(Loss::new(
            "schematic.unannotated",
            format!(
                "{} parts have no designator (`R?`); they got numbers from 9001",
                c.unannotated
            ),
        ));
    }
    c.finish()
}

impl Connector<'_> {
    /// One library symbol per kind of part, from an instance that is drawn as it is in the library where there is one.
    fn libraries(&mut self) {
        let mut all: Vec<&Component> = self
            .design
            .sheets
            .iter()
            .flat_map(|(_, s)| &s.components)
            .collect();
        all.sort_by_key(|c| (c.quarter, c.mirrored));
        for component in all {
            let id = self.library_id(component);
            let symbol = library_symbol(&id, component);
            self.out.lib.entry(id).or_insert(symbol);
        }
    }

    /// The name of a component's library symbol: parts of one name with other pins get a number.
    fn library_id(&self, component: &Component) -> String {
        let base = if component.library.is_empty() {
            "Part"
        } else {
            &component.library
        };
        let mut id = base.to_owned();
        let mut n = 2;
        while let Some(found) = self.out.lib.get(&id) {
            if same_pins(found, &library_symbol(&id, component)) {
                break;
            }
            id = format!("{base}__{n}");
            n += 1;
        }
        id
    }

    /// What a part of the instance is called on the board.
    fn designator(&self, instance: usize, designator: &str) -> String {
        match &self.channels[instance] {
            Some((number, room)) => {
                name::in_channel(&self.design.project.channel_format, designator, *number, room)
            }
            None => designator.to_owned(),
        }
    }

    fn part(&mut self, i: usize, (record, component): (usize, &Component)) -> String {
        let sheet = &self.design.sheets[self.design.instances[i].sheet].1;
        let plain = component.designator.as_str();
        let reference = if plain.is_empty() || plain.contains('?') {
            self.unannotated += 1;
            format!("{}{}", plain.trim_end_matches('?'), 9000 + self.unannotated)
        } else {
            self.designator(i, plain)
        };
        if !self.drawn.insert((reference.clone(), component.part)) {
            self.out.losses.push(Loss::new(
                "schematic.duplicate",
                format!(
                    "`{reference}` is drawn more than once; its pins are joined to the nets of every drawing"
                ),
            ));
        }
        let unit = u32::try_from(component.part.max(1)).unwrap_or(1);
        let comment = component.parameter("Comment").unwrap_or("");
        let lib_id = self.library_id(component);
        let text = |t: &str| self.design.resolve(t, Some(component), sheet);
        let value = text(comment);
        let fields = component
            .parameters
            .iter()
            .filter(|(n, _)| !n.eq_ignore_ascii_case("Comment"));
        let fields = fields
            .map(|(n, v)| (n.clone(), text(v)))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        let part = self.out.parts.entry(reference.clone()).or_insert_with(|| Part {
            reference: reference.clone(),
            drawn: record.to_string(),
            local: component.designator.clone(),
            lib_id,
            value: if value.is_empty() {
                component.library.clone()
            } else {
                value
            },
            footprint: component.footprint.clone(),
            fields,
            sheet: i,
            orient: Orient {
                at: kicad(component.at),
                angle: Angle(component.quarter * 90_000_000),
                mirror_x: false,
                mirror_y: component.mirrored,
            },
            units: Vec::new(),
            on_board: component.kind != 2,
            in_bom: !matches!(component.kind, 2 | 4 | 5),
            dnp: false,
        });
        part.units.push(unit);
        part.units.sort_unstable();
        reference
    }

    /// Everything one instance joins.
    fn sheet(&mut self, i: usize) {
        let design = self.design;
        let instance = &design.instances[i];
        let (path, sheet) = &design.sheets[instance.sheet];
        let mut points: Vec<(At, Key)> = Vec::new();
        let mut pins: Vec<([At; 2], Key)> = Vec::new();
        let mut masked = 0;
        for (record, component) in sheet.components.iter().enumerate() {
            if in_mask(component.at, sheet) {
                masked += 1;
                continue;
            }
            let reference = self.part(i, (record, component));
            for pin in component.drawn() {
                let key = Key::Pin(reference.clone(), pin.number.clone());
                self.nets.id(key.clone());
                // A hidden pin joins the net it states, or the supply that is called what it is, and then no wire that
                // happens to end under it: the ground pins of a crystal lie on those of its other pins.
                let supply = if pin.hidden_net.is_empty() {
                    &pin.name
                } else {
                    &pin.hidden_net
                };
                let supply = upper(supply);
                if pin.hidden && (!pin.hidden_net.is_empty() || self.supplies.contains(&supply)) {
                    self.nets.join(key, Key::Everywhere(supply));
                    continue;
                }
                points.push((pin.tip, key.clone()));
                pins.push(([pin.body, pin.tip], key));
            }
        }
        if masked > 0 {
            self.out.losses.push(Loss::new(
                "schematic.mask",
                format!("{masked} parts of `{path}` are under a compile mask and left out, as Altium does"),
            ));
        }
        let global = self.scope == Scope::Global;
        for (k, mark) in sheet.power.iter().enumerate() {
            let name = upper(&mark.text);
            points.push((mark.at, Key::Power(i, k)));
            self.nets.join(Key::Power(i, k), Key::OnSheet(i, name.clone()));
            if self.scope != Scope::Strict {
                self.nets
                    .join(Key::OnSheet(i, name.clone()), Key::Everywhere(name));
            }
        }
        for (k, mark) in sheet.labels.iter().enumerate() {
            points.push((mark.at, Key::Label(i, k)));
            let name = upper(&mark.text);
            if Range::parse(&mark.text).is_some() {
                continue;
            }
            self.nets.join(Key::Label(i, k), Key::OnSheet(i, name.clone()));
            let supply = self.scope != Scope::Strict && self.supplies.contains(&name);
            if supply || global && self.channels[i].is_none() {
                self.nets
                    .join(Key::OnSheet(i, name.clone()), Key::Everywhere(name));
            }
        }
        for (k, at) in sheet.junctions.iter().enumerate() {
            points.push((*at, Key::Junction(i, k)));
        }
        for (k, at) in sheet.no_connects.iter().enumerate() {
            points.push((*at, Key::NoConnect(i, k)));
        }
        for (k, directive) in sheet.directives.iter().enumerate() {
            points.push((directive.at, Key::Directive(i, k)));
        }
        self.harnesses(i, sheet, &mut points);
        self.buses(i, sheet);
        for (k, port) in sheet.ports.iter().enumerate() {
            if Range::parse(&port.name).is_some() || self.is_bundle(sheet, port.ends, &port.harness) {
                continue;
            }
            let name = upper(&port.name);
            points.extend(port.ends.map(|at| (at, Key::Port(i, k))));
            self.nets.join(Key::Port(i, k), Key::PortOf(i, name.clone()));
            if matches!(self.scope, Scope::Flat | Scope::Global) {
                self.nets.join(Key::PortOf(i, name.clone()), Key::AnyPort(name));
            }
        }
        for (s, symbol) in sheet.symbols.iter().enumerate() {
            let below = self.below(i, s);
            for (e, entry) in symbol.entries.iter().enumerate() {
                let plain = Range::parse(&entry.name).is_none() && repeat(&entry.name).is_none();
                if !plain || self.is_bundle(sheet, [entry.at; 2], &entry.harness) {
                    continue;
                }
                points.push((entry.at, Key::Entry(i, s, e)));
                for child in &below {
                    self.nets
                        .join(Key::Entry(i, s, e), Key::PortOf(*child, upper(&entry.name)));
                }
            }
        }
        self.touch(i, sheet, &points, &pins);
        self.repeated(i, sheet);
    }

    /// The instances a symbol of an instance places.
    fn below(&self, i: usize, symbol: usize) -> Vec<usize> {
        let instances = self.design.instances.iter().enumerate();
        let placed = instances.filter(|(_, c)| c.parent == Some(i) && c.symbol == symbol);
        placed.map(|(k, _)| k).collect()
    }

    /// Joins what touches.
    fn touch(&mut self, i: usize, sheet: &Sheet, points: &[(At, Key)], pins: &[([At; 2], Key)]) {
        let mut sorted: Vec<&(At, Key)> = points.iter().collect();
        sorted.sort_by_key(|(at, _)| (at.x, at.y));
        let Units(reach) = NEAR;
        for (n, (at, key)) in sorted.iter().enumerate() {
            for (other, with) in sorted[n + 1..].iter().take_while(|(o, _)| o.x - at.x <= reach) {
                if near(*at, *other) {
                    self.nets.join(key.clone(), with.clone());
                }
            }
        }
        for (w, wire) in sheet.wires.iter().enumerate() {
            self.nets.id(Key::Wire(i, w));
            for (at, key) in points {
                if on_line(*at, wire) {
                    self.nets.join(Key::Wire(i, w), key.clone());
                }
            }
            for ([body, tip], key) in pins {
                if wire.iter().any(|p| on_segment(*p, *body, *tip)) {
                    self.nets.join(Key::Wire(i, w), key.clone());
                }
            }
            for (o, other) in sheet.wires.iter().enumerate().skip(w + 1) {
                if lines_touch(wire, other) {
                    self.nets.join(Key::Wire(i, w), Key::Wire(i, o));
                }
            }
        }
    }

    /// Whether a port or entry carries a bundle: it says so, or a harness meets it.
    fn is_bundle(&self, sheet: &Sheet, ends: [At; 2], kind: &str) -> bool {
        !kind.is_empty()
            || ends.iter().any(|at| {
                sheet.harnesses.iter().any(|l| on_line(*at, l))
                    || sheet.connectors.iter().any(|c| near(c.primary, *at))
            })
    }

    fn harnesses(&mut self, i: usize, sheet: &Sheet, points: &mut Vec<(At, Key)>) {
        // What can be the end of a bundle, by its place.
        let mut ends: Vec<(At, BundleKey)> = Vec::new();
        for (c, connector) in sheet.connectors.iter().enumerate() {
            let own = BundleKey::Connector(i, c);
            self.bundles.add(own.clone());
            ends.push((connector.primary, own.clone()));
            for (e, entry) in connector.entries.iter().enumerate() {
                if self.is_bundle(sheet, [entry.at; 2], &entry.harness) {
                    let inner = BundleKey::Nested(i, c, e);
                    self.bundles.nest(own.clone(), upper(&entry.name), inner.clone());
                    ends.push((entry.at, inner));
                } else if Range::parse(&entry.name).is_none() {
                    points.push((entry.at, Key::Member(i, c, e)));
                    self.members
                        .push((own.clone(), upper(&entry.name), Key::Member(i, c, e)));
                }
            }
        }
        for port in &sheet.ports {
            if self.is_bundle(sheet, port.ends, &port.harness) {
                let own = BundleKey::PortOf(i, upper(&port.name));
                self.bundles.add(own.clone());
                if matches!(self.scope, Scope::Flat | Scope::Global) {
                    self.bundles
                        .join(own.clone(), BundleKey::AnyPort(upper(&port.name)));
                }
                ends.extend(port.ends.map(|at| (at, own.clone())));
            }
        }
        for (s, symbol) in sheet.symbols.iter().enumerate() {
            let below = self.below(i, s);
            for (e, entry) in symbol.entries.iter().enumerate() {
                if self.is_bundle(sheet, [entry.at; 2], &entry.harness) {
                    let own = BundleKey::Entry(i, s, e);
                    ends.push((entry.at, own.clone()));
                    for child in &below {
                        self.bundles
                            .join(own.clone(), BundleKey::PortOf(*child, upper(&entry.name)));
                    }
                }
            }
        }
        for (n, (at, own)) in ends.iter().enumerate() {
            for (other, with) in &ends[n + 1..] {
                if near(*at, *other) {
                    self.bundles.join(own.clone(), with.clone());
                }
            }
        }
        for (l, line) in sheet.harnesses.iter().enumerate() {
            let own = BundleKey::Line(i, l);
            self.bundles.add(own.clone());
            for (at, end) in &ends {
                if on_line(*at, line) {
                    self.bundles.join(own.clone(), end.clone());
                }
            }
            for (o, other) in sheet.harnesses.iter().enumerate().skip(l + 1) {
                if lines_touch(line, other) {
                    self.bundles.join(own.clone(), BundleKey::Line(i, o));
                }
            }
            for label in sheet.labels.iter().filter(|label| on_line(label.at, line)) {
                self.bundles.name(own.clone(), &label.text);
            }
        }
    }

    /// The buses of a sheet: groups of lines that touch.
    fn bus_groups(sheet: &Sheet) -> Vec<usize> {
        let mut groups: Union<usize> = Union::default();
        for (b, bus) in sheet.buses.iter().enumerate() {
            groups.id(b);
            for (o, other) in sheet.buses.iter().enumerate().skip(b + 1) {
                if lines_touch(bus, other) {
                    groups.join(b, o);
                }
            }
        }
        (0..sheet.buses.len())
            .map(|b| groups.root(groups.index[&b]))
            .collect()
    }

    /// The bus at a place, of the groups in `of`.
    fn bus_at(sheet: &Sheet, of: &[usize], ends: &[At]) -> Option<usize> {
        let touches = |bus: &Line| ends.iter().any(|at| on_line(*at, bus));
        sheet.buses.iter().position(touches).map(|b| of[b])
    }

    /// The ranges on each bus.
    fn ranges(sheet: &Sheet, of: &[usize]) -> BTreeMap<usize, Vec<Range>> {
        let mut out: BTreeMap<usize, Vec<Range>> = BTreeMap::new();
        let labels = sheet.labels.iter().map(|l| (l.text.as_str(), [l.at; 2]));
        let ports = sheet.ports.iter().map(|p| (p.name.as_str(), p.ends));
        let entries = sheet.symbols.iter().flat_map(|s| &s.entries);
        let entries = entries.chain(sheet.connectors.iter().flat_map(|c| &c.entries));
        let entries = entries.map(|e: &Entry| (e.name.as_str(), [e.at; 2]));
        for (name, ends) in labels.chain(ports).chain(entries) {
            if let (Some(range), Some(bus)) = (Range::parse(name), Connector::bus_at(sheet, of, &ends)) {
                out.entry(bus).or_default().push(range);
            }
        }
        out
    }

    fn buses(&mut self, i: usize, sheet: &Sheet) {
        let of = Connector::bus_groups(sheet);
        let ranges = Connector::ranges(sheet, &of);
        // A net label of a member's name is on the bus wherever it is on the sheet.
        let mut named: BTreeSet<String> = sheet.labels.iter().map(|l| upper(&l.text)).collect();
        for label in &sheet.labels {
            named.extend(Range::parse(&label.text).iter().flat_map(Range::members));
        }
        for (bus, ranges) in &ranges {
            for member in ranges.iter().flat_map(Range::members) {
                let key = Key::BusMember(i, *bus, member.clone());
                self.nets.id(key.clone());
                if named.contains(&member) {
                    self.nets.join(key, Key::OnSheet(i, member));
                }
            }
            let prefixes: BTreeSet<&str> = ranges.iter().map(|r| r.prefix.as_str()).collect();
            if prefixes.len() > 1 {
                let names: Vec<String> = ranges.iter().map(|r| format!("`{}`", r.text)).collect();
                self.out.losses.push(Loss::new(
                    "schematic.bus",
                    format!(
                        "a bus of `{}` carries {}: only members of one name are joined",
                        self.design.sheets[self.design.instances[i].sheet].0,
                        names.join(", ")
                    ),
                ));
            }
        }
        // Without a bus, a range that is wired by labels alone still leaves by its members' names.
        for port in &sheet.ports {
            let Some(range) = Range::parse(&port.name) else {
                continue;
            };
            let bus = Connector::bus_at(sheet, &of, &port.ends);
            for member in range.members() {
                let out = Key::PortOf(i, member.clone());
                if matches!(self.scope, Scope::Flat | Scope::Global) {
                    self.nets.join(out.clone(), Key::AnyPort(member.clone()));
                }
                if let Some(bus) = bus {
                    self.nets.join(out, Key::BusMember(i, bus, member));
                }
            }
        }
        for (s, symbol) in sheet.symbols.iter().enumerate() {
            let below = self.below(i, s);
            for entry in &symbol.entries {
                let bus = Connector::bus_at(sheet, &of, &[entry.at]);
                let (Some(range), Some(bus)) = (Range::parse(&entry.name), bus) else {
                    continue;
                };
                for member in range.members() {
                    for child in &below {
                        self.nets.join(
                            Key::BusMember(i, bus, member.clone()),
                            Key::PortOf(*child, member.clone()),
                        );
                    }
                }
            }
        }
        for (c, connector) in sheet.connectors.iter().enumerate() {
            for entry in &connector.entries {
                let bus = Connector::bus_at(sheet, &of, &[entry.at]);
                let (Some(range), Some(bus)) = (Range::parse(&entry.name), bus) else {
                    continue;
                };
                for member in range.members() {
                    let key = Key::BusMember(i, bus, member.clone());
                    self.members.push((BundleKey::Connector(i, c), member, key));
                }
            }
        }
    }

    /// Entries `Repeat(NAME)`: each channel gets a net of its own.
    fn repeated(&mut self, i: usize, sheet: &Sheet) {
        let of = Connector::bus_groups(sheet);
        let ranges = Connector::ranges(sheet, &of);
        for (s, symbol) in sheet.symbols.iter().enumerate() {
            let below = self.below(i, s);
            for entry in &symbol.entries {
                let Some((port, _)) = repeat(&entry.name) else {
                    continue;
                };
                let bus = Connector::bus_at(sheet, &of, &[entry.at]);
                let on_wire = sheet.wires.iter().enumerate().find(|(_, w)| on_line(entry.at, w));
                let label = on_wire.and_then(|(w, _)| {
                    let id = self.nets.id(Key::Wire(i, w));
                    let wire = self.nets.root(id);
                    let mut labels = sheet.labels.iter().enumerate();
                    labels.find_map(|(k, label)| {
                        let id = self.nets.id(Key::Label(i, k));
                        (self.nets.root(id) == wire).then(|| upper(&label.text))
                    })
                });
                for child in &below {
                    let Some(n) = self.design.instances[*child].channel else {
                        continue;
                    };
                    let inside = Key::PortOf(*child, upper(port));
                    let outside = match (bus, &label) {
                        (Some(bus), _) => {
                            let of: BTreeSet<&str> = ranges
                                .get(&bus)
                                .into_iter()
                                .flatten()
                                .map(|r| r.prefix.as_str())
                                .collect();
                            let member = match of.iter().next() {
                                Some(prefix) if of.len() == 1 => format!("{prefix}{n}"),
                                _ => format!("{}{n}", upper(port)),
                            };
                            Key::BusMember(i, bus, member)
                        }
                        (None, Some(label)) => Key::OnSheet(i, format!("{label}{n}")),
                        (None, None) => continue,
                    };
                    self.nets.join(inside, outside);
                }
            }
        }
    }

    /// The groups of the joined keys.
    fn groups(&mut self) -> BTreeMap<usize, Group> {
        let design = self.design;
        let mut out: BTreeMap<usize, Group> = BTreeMap::new();
        let keys: Vec<(Key, usize)> = self.nets.index.iter().map(|(k, v)| (k.clone(), *v)).collect();
        for (key, id) in keys {
            let root = self.nets.root(id);
            let group = out.entry(root).or_default();
            let sheet = |i: usize| &design.sheets[design.instances[i].sheet].1;
            let called = |sheet: usize, rank: u8, name: &str| Called {
                sheet,
                rank,
                name: name.to_owned(),
                meaning: None,
            };
            let mut names = |i: usize, rank: name::Rank, text: &str| {
                group.names.push(name::Candidate {
                    rank,
                    text: text.to_owned(),
                    instance: i,
                });
            };
            match key {
                Key::Pin(part, pin) => {
                    group.pins.insert((part, pin));
                }
                Key::Power(i, k) => {
                    names(
                        i,
                        name::Rank::power(design.project.power_first),
                        &sheet(i).power[k].text,
                    );
                    group.called.push(called(i, 2, &sheet(i).power[k].text));
                    group.power = true;
                    group.on.insert(i);
                    group.leaves |= self.scope != Scope::Strict;
                }
                Key::Label(i, k) => {
                    let text = &sheet(i).labels[k].text;
                    if Range::parse(text).is_none() {
                        names(i, name::Rank::Label, text);
                        group.called.push(called(i, 1, text));
                    }
                    group.on.insert(i);
                }
                Key::Port(i, k) => {
                    let port = &sheet(i).ports[k];
                    group.out_of.insert(i);
                    if design.project.ports_name_nets {
                        names(i, name::Rank::Port, &port.name);
                    }
                    let meaning = match port.io {
                        1 => Some("Output"),
                        2 => Some("Input"),
                        3 => Some("Digital"),
                        _ => None,
                    };
                    group.called.push(Called {
                        meaning,
                        ..called(i, 0, &port.name)
                    });
                    group.shape = match port.io {
                        1 => Some("output"),
                        2 => Some("input"),
                        3 => Some("bidirectional"),
                        _ => group.shape,
                    };
                }
                Key::Member(i, c, e) => {
                    let entry = &sheet(i).connectors[c].entries[e];
                    group.called.push(called(i, 3, &entry.name));
                    if let Some(label) = self.bundles.name_of(BundleKey::Connector(i, c)) {
                        names(i, name::Rank::Harness, &format!("{label}.{}", entry.name));
                    }
                    group.leaves = true;
                }
                Key::Wire(i, _) => {
                    group.on.insert(i);
                }
                Key::PortOf(i, name) => {
                    group.called.push(called(i, 3, &name));
                    group.leaves = true;
                }
                Key::Harness(..) | Key::AnyPort(_) | Key::Everywhere(_) => {
                    group.leaves = true;
                    group.is_shared = true;
                }
                Key::NoConnect(..) => group.no_connect = true,
                Key::Directive(i, k) => group.directives.push((i, k)),
                Key::Entry(..) | Key::Junction(..) | Key::OnSheet(..) | Key::BusMember(..) => {}
            }
        }
        out
    }

    fn sheet_number(&self, instance: usize) -> &str {
        let sheet = &self.design.sheets[self.design.instances[instance].sheet].1;
        let mut found = sheet
            .parameters
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("SheetNumber"));
        found.next().map_or("*", |(_, v)| v.as_str())
    }

    /// A name with what the project adds to it.
    fn full_name(&self, group: &Group, candidate: &name::Candidate) -> String {
        let project = &self.design.project;
        let local = !group.leaves && group.on.len() <= 1;
        let mut text = candidate.text.clone();
        // A label that is wired into the entry of a sheet symbol is still the sheet's own.
        let own = !group.is_shared && !group.out_of.contains(&candidate.instance);
        if project.number_local_nets && own && candidate.rank == name::Rank::Label {
            text = name::with_suffix(&text, &format!("_{}", self.sheet_number(candidate.instance)));
        }
        match &self.channels[candidate.instance] {
            Some((number, room)) if local => {
                let (stem, pair) = name::pair_suffix(&text);
                format!(
                    "{}{pair}",
                    name::in_channel(&project.channel_format, stem, *number, room)
                )
            }
            _ => text,
        }
    }

    /// The buses and harnesses that leave sheets by one port, with the group each member is in.
    fn port_bundles(&mut self) -> Vec<(Bundle, Vec<usize>)> {
        let design = self.design;
        let mut kinds: BTreeMap<usize, String> = BTreeMap::new();
        for (i, instance) in design.instances.iter().enumerate() {
            for (c, connector) in design.sheets[instance.sheet].1.connectors.iter().enumerate() {
                let bundle = self.bundles.root(BundleKey::Connector(i, c));
                if !connector.kind.is_empty() {
                    kinds.entry(bundle).or_insert_with(|| connector.kind.clone());
                }
            }
        }
        let mut out = Vec::new();
        for (i, instance) in design.instances.iter().enumerate() {
            let sheet = &design.sheets[instance.sheet].1;
            for port in &sheet.ports {
                let (name, kind, members): (_, _, Vec<(String, Key)>) =
                    if let Some(range) = Range::parse(&port.name) {
                        let of = |m: String| (m.clone(), Key::PortOf(i, m));
                        (range.name(), None, range.members().map(of).collect())
                    } else if self.is_bundle(sheet, port.ends, &port.harness) {
                        let bundle = self.bundles.root(BundleKey::PortOf(i, upper(&port.name)));
                        let kind = kinds
                            .get(&bundle)
                            .cloned()
                            .unwrap_or_else(|| port.harness.clone());
                        // An interface in an interface has no members of its own to join.
                        if kind.is_empty() || self.bundles.has_inner(bundle) {
                            continue;
                        }
                        let members = self.harnessed.get(&bundle).into_iter().flatten();
                        let of = |m: &String| (m.clone(), Key::Harness(bundle, m.clone()));
                        (port.name.clone(), Some(kind), members.map(of).collect())
                    } else {
                        continue;
                    };
                let mut roots = Vec::new();
                for (_, key) in &members {
                    let id = self.nets.id(key.clone());
                    roots.push(self.nets.root(id));
                }
                let bundle = Bundle {
                    sheet: i,
                    name,
                    kind,
                    members: members.into_iter().map(|(m, _)| (m, None)).collect(),
                };
                if !out.iter().any(|(b, _)| *b == bundle) {
                    out.push((bundle, roots));
                }
            }
        }
        out
    }

    fn finish(mut self) -> Netlist {
        let bundles = self.port_bundles();
        let groups = self.groups();
        // One point of every group, by which its net is found again.
        let points: BTreeMap<usize, (String, String)> = (groups.iter())
            .filter_map(|(root, g)| Some((*root, g.pins.first()?.clone())))
            .collect();
        let mut nets: Vec<Net> = Vec::new();
        let mut notes: Vec<Loss> = Vec::new();
        // What each directive says, and the nets it is at.
        let mut directives: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for group in groups.into_values().filter(|g| !g.pins.is_empty()) {
            let best = group
                .names
                .iter()
                .min_by_key(|c| (c.rank, upper(&c.text), c.instance));
            if group.no_connect && group.pins.len() == 1 && best.is_none() {
                self.out.no_connect.extend(group.pins);
                continue;
            }
            let name = match best {
                Some(best) => self.full_name(&group, best),
                None => {
                    let first = group
                        .pins
                        .iter()
                        .min_by_key(|(r, p)| (designator_key(r), designator_key(p)));
                    first.map(|(r, p)| format!("Net{r}_{p}")).unwrap_or_default()
                }
            };
            for (i, k) in &group.directives {
                let directive = &self.design.sheets[self.design.instances[*i].sheet].1.directives[*k];
                let asks: Vec<String> = directive
                    .parameters
                    .iter()
                    .map(|(n, v)| format!("{n} = {v}"))
                    .collect();
                if !asks.is_empty() {
                    let says = format!("`{}`: {}", directive.name, asks.join("; "));
                    let nets: &mut BTreeSet<String> = directives.entry(says).or_default();
                    nets.insert(name.clone());
                }
            }
            if group.power {
                self.out.power_names.insert(name.clone());
            }
            if let (Some(shape), true) = (group.shape, best.is_some()) {
                self.out.label_shapes.insert(name.clone(), shape.to_owned());
            }
            let mut called = group.called;
            called.sort();
            called.dedup();
            nets.push(Net {
                name,
                labelled: best.is_some(),
                global: group.power,
                called,
                nodes: group.pins,
            });
        }
        nets.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.nodes.cmp(&b.nodes)));
        let mut taken: BTreeSet<String> = nets.iter().map(|n| upper(&n.name)).collect();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for net in &mut nets {
            if !seen.insert(upper(&net.name)) {
                let free = (2..)
                    .map(|n| format!("{}_{n}", net.name))
                    .find(|n| !taken.contains(&upper(n)));
                net.name = free.unwrap_or_default();
                taken.insert(upper(&net.name));
                seen.insert(upper(&net.name));
            }
        }
        notes.extend(directives.into_iter().map(|(says, nets)| {
            let nets: Vec<String> = nets.into_iter().collect();
            Loss::new(
                "schematic.directive",
                format!("the directive {says} is at {}", nets.join(", ")),
            )
        }));
        notes.sort();
        notes.dedup();
        self.out.losses.extend(notes);
        self.out.nets = nets;
        let names = self.out.net_of();
        let of = |(mut bundle, roots): (Bundle, Vec<usize>)| {
            for ((_, net), root) in bundle.members.iter_mut().zip(roots) {
                let point = points.get(&root);
                *net = point.and_then(|p| names.get(p)).map(|n| (*n).to_owned());
            }
            bundle
        };
        let bundles = bundles.into_iter().map(of).collect();
        self.out.bundles = bundles;
        self.out
    }
}

/// A length of the schematic, for the tests of what is drawn.
pub fn nanometers(units: i64) -> Nm {
    Units(units).nm()
}
