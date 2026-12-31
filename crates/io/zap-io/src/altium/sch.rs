//! One schematic sheet (`.SchDoc`): what it draws, with every place in Altium's units (+y up). A record of a kind that
//! neither connects nor says anything is left out.

use std::collections::BTreeMap;

use crate::altium::error::AltiumError;
use crate::altium::ole::Compound;
use crate::altium::record::{Reader, Record, Units};

#[cfg(test)]
pub(crate) mod tests;

/// Ten mil, the unit a schematic counts in.
pub const GRID: i64 = 100_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct At {
    pub x: i64,
    pub y: i64,
}

impl At {
    fn of(record: &Record, x: &str, y: &str) -> At {
        At {
            x: record.grid(x).0,
            y: record.grid(y).0,
        }
    }

    fn location(record: &Record) -> At {
        At::of(record, "LOCATION.X", "LOCATION.Y")
    }

    /// From here `length` in the direction of `quarter` turns counterclockwise from the right.
    fn toward(self, length: i64, quarter: i64) -> At {
        let (dx, dy) = [(length, 0), (0, length), (-length, 0), (0, -length)][quarter.rem_euclid(4) as usize];
        At {
            x: self.x.saturating_add(dx),
            y: self.y.saturating_add(dy),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub number: String,
    pub name: String,
    /// 0 input, 1 both, 2 output, 3 open collector, 4 passive, 5 high impedance, 6 open emitter, 7 power.
    pub electrical: i64,
    pub part: i64,
    pub mode: i64,
    /// At the body and at the tip, where wires go.
    pub body: At,
    pub tip: At,
    /// Quarter turns of the direction from the body to the tip.
    pub quarter: i64,
    /// Drawn with a circle for an inverted signal, or with the wedge of a clock.
    pub inverted: bool,
    pub clock: bool,
    pub hidden: bool,
    /// The net a hidden pin joins by name, empty for none.
    pub hidden_net: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Component {
    pub library: String,
    pub description: String,
    pub designator: String,
    /// The part drawn here, from 1, and the drawing chosen for it.
    pub part: i64,
    pub mode: i64,
    pub at: At,
    pub quarter: i64,
    pub mirrored: bool,
    /// 0 standard, 1 mechanical, 2 graphical, 3 and 4 net ties, 5 standard but not in the bill of materials, 6 jumper.
    pub kind: i64,
    pub pins: Vec<Pin>,
    /// In file order, without empty ones.
    pub parameters: Vec<(String, String)>,
    /// The model that is the current footprint.
    pub footprint: String,
}

impl Component {
    /// The pins of the drawing that is on the sheet: only these connect.
    pub fn drawn(&self) -> impl Iterator<Item = &Pin> {
        let shown = move |p: &&Pin| (p.part == self.part || p.part <= 0) && p.mode == self.mode;
        self.pins.iter().filter(shown)
    }

    pub fn parameter(&self, name: &str) -> Option<&str> {
        let mut found = self
            .parameters
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(name));
        found.next().map(|(_, v)| v.as_str())
    }
}

/// A net label, power port or no-connect mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub text: String,
    pub at: At,
    /// The place of its record in the file.
    pub order: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    pub ends: [At; 2],
    /// 0 unspecified, 1 output, 2 input, 3 both.
    pub io: i64,
    /// The type of the harness it carries, empty for a signal.
    pub harness: String,
}

/// What a sheet symbol or a harness connector has on its edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub at: At,
    pub harness: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Symbol {
    pub designator: String,
    pub file: String,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Connector {
    pub kind: String,
    /// Where the bundle leaves.
    pub primary: At,
    pub entries: Vec<Entry>,
}

/// A mark that asks for something on a net: a class, a rule, a differential pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Directive {
    pub at: At,
    pub name: String,
    pub parameters: Vec<(String, String)>,
}

pub type Line = Vec<At>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    pub components: Vec<Component>,
    pub wires: Vec<Line>,
    pub buses: Vec<Line>,
    pub harnesses: Vec<Line>,
    pub junctions: Vec<At>,
    pub labels: Vec<Mark>,
    pub power: Vec<Mark>,
    pub ports: Vec<Port>,
    pub no_connects: Vec<At>,
    pub symbols: Vec<Symbol>,
    pub connectors: Vec<Connector>,
    pub directives: Vec<Directive>,
    /// Corners of the areas the compiler leaves out.
    pub masks: Vec<[At; 2]>,
    /// The texts of the notes and text frames.
    pub notes: Vec<String>,
    pub parameters: Vec<(String, String)>,
}

fn line(record: &Record) -> Line {
    let count = record.int("LOCATIONCOUNT").clamp(0, 100_000);
    (1..=count)
        .map(|n| At::of(record, &format!("X{n}"), &format!("Y{n}")))
        .collect()
}

/// The place on the edge of a box from its top left corner. `side`: 0 left, 1 right, 2 top, 3 bottom.
fn on_edge(corner: At, size: (i64, i64), side: i64, along: i64) -> At {
    let (dx, dy) = match side {
        0 => (0, -along),
        1 => (size.0, -along),
        2 => (along, 0),
        _ => (along, -size.1),
    };
    At {
        x: corner.x.saturating_add(dx),
        y: corner.y.saturating_add(dy),
    }
}

struct Holder {
    corner: At,
    size: (i64, i64),
    /// Where entries are that do not say it.
    side: i64,
}

impl Holder {
    fn of(record: &Record, side: i64) -> Holder {
        Holder {
            corner: At::location(record),
            size: (record.grid("XSIZE").0, record.grid("YSIZE").0),
            side,
        }
    }

    fn entry(&self, record: &Record) -> Entry {
        let steps = record.int("DISTANCEFROMTOP").saturating_mul(1_000_000);
        let along = steps.saturating_add(record.int("DISTANCEFROMTOP_FRAC1"));
        let side = record
            .get("SIDE")
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(self.side);
        Entry {
            name: record.text("NAME").to_owned(),
            at: on_edge(self.corner, self.size, side, along),
            harness: record.text("HARNESSTYPE").to_owned(),
        }
    }
}

fn pin(record: &Record) -> Pin {
    let look = record.int("PINCONGLOMERATE");
    let body = At::location(record);
    let quarter = look & 3;
    Pin {
        number: record.text("DESIGNATOR").to_owned(),
        name: record.text("NAME").to_owned(),
        electrical: record.int("ELECTRICAL"),
        part: record.int("OWNERPARTID"),
        mode: record.int("OWNERPARTDISPLAYMODE"),
        body,
        tip: body.toward(record.grid("PINLENGTH").0, quarter),
        quarter,
        inverted: record.int("SYMBOL_OUTEREDGE") == 1,
        clock: record.int("SYMBOL_INNEREDGE") == 3,
        hidden: look & 4 != 0,
        hidden_net: record.text("HIDDENNETNAME").to_owned(),
    }
}

/// What a record is a child of.
#[derive(Clone, Copy, Debug)]
enum Owner {
    Component(usize),
    Symbol(usize),
    Directive(usize),
    /// A footprint, simulation or 3D model of a component.
    Model(usize),
}

impl Sheet {
    /// The records of a component of a library, as the only thing on a sheet. The component is the first of them.
    pub(super) fn of_library(records: &[Record]) -> Sheet {
        let mut out = Sheet::default();
        out.main(records);
        out
    }

    pub fn parse(bytes: &[u8]) -> Result<Sheet, AltiumError> {
        let records = if Compound::is_one(bytes) {
            let file = Compound::open(bytes)?;
            let main = file.stream(&["FileHeader"]);
            let main = main.ok_or_else(|| AltiumError::format("a schematic sheet".to_owned()))?;
            let more = file.stream(&["Additional"]).unwrap_or_default();
            let read = |name, bytes: &[u8]| Reader::new(name, bytes).records(0);
            (read("FileHeader", &main)?, read("Additional", &more)?)
        } else if bytes.trim_ascii_start().starts_with(b"|HEADER=") {
            // The ASCII form: a record is a line.
            let lines = bytes
                .split(|b| *b == b'\n')
                .filter(|l| !l.trim_ascii().is_empty());
            (lines.map(Record::parse).collect(), Vec::new())
        } else {
            return Err(AltiumError::format("a schematic sheet".to_owned()));
        };
        let mut out = Sheet::default();
        out.main(records.0.get(1..).unwrap_or(&[]));
        out.harness(&records.0);
        out.harness(&records.1);
        Ok(out)
    }

    fn main(&mut self, records: &[Record]) {
        let mut owners: BTreeMap<i64, Owner> = BTreeMap::new();
        let mut holders: Vec<Holder> = Vec::new();
        for (order, r) in records.iter().enumerate() {
            let index = order as i64;
            // An owner of zero is not written; whether that is the first record or none is the same: it is the sheet.
            let parent = r.int("OWNERINDEX");
            let owner = owners.get(&parent).copied();
            let mark = |text: &str| Mark {
                text: text.to_owned(),
                at: At::location(r),
                order,
            };
            match r.int("RECORD") {
                1 => {
                    owners.insert(index, Owner::Component(self.components.len()));
                    self.components.push(Component {
                        library: r.text("LIBREFERENCE").to_owned(),
                        description: r.text("COMPONENTDESCRIPTION").to_owned(),
                        part: r.int("CURRENTPARTID"),
                        mode: r.int("DISPLAYMODE"),
                        at: At::location(r),
                        quarter: r.int("ORIENTATION") & 3,
                        mirrored: r.is_set("ISMIRRORED"),
                        kind: r.int("COMPONENTKIND"),
                        ..Component::default()
                    });
                }
                2 => {
                    if let Some(Owner::Component(c)) = owner {
                        self.components[c].pins.push(pin(r));
                    }
                }
                // Free text, text frames and notes; those of a part are its drawing.
                4 | 28 | 209 if !matches!(owner, Some(Owner::Component(_))) => {
                    let text = r.text("TEXT").replace("~1", "\n");
                    if !text.trim().is_empty() && !text.starts_with('=') {
                        self.notes.push(text.trim().to_owned());
                    }
                }
                15 => {
                    owners.insert(index, Owner::Symbol(self.symbols.len()));
                    holders.push(Holder::of(r, 0));
                    self.symbols.push(Symbol::default());
                }
                16 => {
                    if let Some(Owner::Symbol(s)) = owner {
                        self.symbols[s].entries.push(holders[s].entry(r));
                    }
                }
                17 => self.power.push(mark(r.text("TEXT"))),
                18 => {
                    let at = At::location(r);
                    let quarter = i64::from(r.int("STYLE") >= 4);
                    self.ports.push(Port {
                        name: r.text("NAME").to_owned(),
                        ends: [at, at.toward(r.grid("WIDTH").0, quarter)],
                        io: r.int("IOTYPE"),
                        harness: r.text("HARNESSTYPE").to_owned(),
                    });
                }
                22 => self.no_connects.push(At::location(r)),
                25 => self.labels.push(mark(r.text("TEXT"))),
                26 => self.buses.push(line(r)),
                27 => self.wires.push(line(r)),
                29 => self.junctions.push(At::location(r)),
                32 => {
                    if let Some(Owner::Symbol(s)) = owner {
                        self.symbols[s].designator = r.text("TEXT").to_owned();
                    }
                }
                33 => {
                    if let Some(Owner::Symbol(s)) = owner {
                        self.symbols[s].file = r.text("TEXT").trim().replace('\\', "/");
                    }
                }
                34 => {
                    if let Some(Owner::Component(c)) = owner {
                        self.components[c].designator = r.text("TEXT").trim().to_owned();
                    }
                }
                41 => {
                    let of = match owner {
                        Some(Owner::Component(c)) => &mut self.components[c].parameters,
                        Some(Owner::Directive(d)) => &mut self.directives[d].parameters,
                        Some(Owner::Symbol(_) | Owner::Model(_)) => continue,
                        None => &mut self.parameters,
                    };
                    let (name, text) = (r.text("NAME"), r.text("TEXT"));
                    if !name.is_empty() && !text.is_empty() {
                        of.push((name.to_owned(), text.to_owned()));
                    }
                }
                43 => {
                    owners.insert(index, Owner::Directive(self.directives.len()));
                    self.directives.push(Directive {
                        at: At::location(r),
                        name: r.text("NAME").to_owned(),
                        parameters: Vec::new(),
                    });
                }
                44 => {
                    if let Some(Owner::Component(c)) = owner {
                        owners.insert(index, Owner::Model(c));
                    }
                }
                45 => {
                    if let Some(Owner::Model(c)) = owner {
                        let footprint = r.text("MODELTYPE").eq_ignore_ascii_case("PCBLIB");
                        let part = &mut self.components[c];
                        if footprint && (r.is_set("ISCURRENT") || part.footprint.is_empty()) {
                            r.text("MODELNAME").clone_into(&mut part.footprint);
                        }
                    }
                }
                211 if !r.is_set("COLLAPSED") => {
                    self.masks
                        .push([At::location(r), At::of(r, "CORNER.X", "CORNER.Y")]);
                }
                _ => {}
            }
        }
    }

    /// The records of the harnesses, which count their owners by themselves: an entry is of the connector before it.
    fn harness(&mut self, records: &[Record]) {
        let mut holder: Option<Holder> = None;
        for r in records {
            match r.int("RECORD") {
                215 => {
                    let side = r.int("HARNESSCONNECTORSIDE");
                    let from = Holder::of(r, [1, 0, 3, 2][side.rem_euclid(4) as usize]);
                    let primary = on_edge(
                        from.corner,
                        from.size,
                        side,
                        r.grid("PRIMARYCONNECTIONPOSITION").0,
                    );
                    self.connectors.push(Connector {
                        primary,
                        ..Connector::default()
                    });
                    holder = Some(from);
                }
                216 => {
                    if let (Some(holder), Some(connector)) = (&holder, self.connectors.last_mut()) {
                        connector.entries.push(holder.entry(r));
                    }
                }
                217 => {
                    if let Some(connector) = self.connectors.last_mut() {
                        r.text("TEXT").clone_into(&mut connector.kind);
                    }
                }
                218 => self.harnesses.push(line(r)),
                _ => {}
            }
        }
    }
}

/// How near two objects are that touch: half a step of the grid's finest drawing.
pub const NEAR: Units = Units(GRID / 2);
