//! The neutral artifacts of `docs/parts/16-targets.typ`. A superset of what targets express: a poorer target
//! reports the loss instead of the IR dropping it. Units are millimetres with y pointing up for footprints
//! and bodies, grid units of 1.27 mm (50 mil) for symbols. Layers are roles on a side, never tool names.

use serde::{Deserialize, Serialize};

pub mod geom;

pub const IR_VERSION: u32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

impl Pt {
    pub fn new(x: f64, y: f64) -> Pt {
        Pt { x, y }
    }
    pub fn dist(self, o: Pt) -> f64 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Copper,
    Paste,
    Mask,
    Silkscreen,
    Fabrication,
    Courtyard,
    Keepout,
    Assembly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Layer {
    pub role: Role,
    pub side: Side,
}

impl Layer {
    pub const fn top(role: Role) -> Layer {
        Layer {
            role,
            side: Side::Top,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum PadShape {
    Rect,
    /// Corner radius as a fraction of the shorter side (0.25 is KiCad's default).
    RoundRect {
        ratio: f64,
    },
    Circle,
    Oval,
    Trapezoid {
        delta: Pt,
    },
    Polygon {
        points: Vec<Pt>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadKind {
    Smd,
    ThroughHole,
    NpThroughHole,
    Connect,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drill {
    pub diameter: f64,
    /// Slot length along the pad's x axis, if a slot.
    pub slot: Option<f64>,
    pub plated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pad {
    /// Pad number as printed in the land pattern (`1`, `A3`, `EP`); empty for mechanical pads.
    pub number: String,
    pub kind: PadKind,
    pub shape: PadShape,
    pub at: Pt,
    pub size: Pt,
    pub rotation: f64,
    pub layers: Vec<Layer>,
    pub drill: Option<Drill>,
    pub mask_margin: Option<f64>,
    pub paste_margin: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Graphic {
    Line {
        a: Pt,
        b: Pt,
        width: f64,
    },
    Rect {
        a: Pt,
        b: Pt,
        width: f64,
        fill: bool,
    },
    Circle {
        center: Pt,
        radius: f64,
        width: f64,
        fill: bool,
    },
    Arc {
        start: Pt,
        mid: Pt,
        end: Pt,
        width: f64,
    },
    /// Closed in footprints; in symbols an unfilled one is open unless its ends meet.
    Poly {
        points: Vec<Pt>,
        width: f64,
        fill: bool,
    },
    Text {
        at: Pt,
        text: String,
        size: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawn {
    pub layer: Layer,
    pub graphic: Graphic,
}

/// Where a footprint came from when it was generated, so a parametric target can keep the parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Generator {
    pub name: String,
    pub version: u32,
    pub params: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Footprint {
    pub ir: u32,
    pub name: String,
    pub description: String,
    pub pads: Vec<Pad>,
    pub graphics: Vec<Drawn>,
    pub pin1: Option<Pt>,
    pub generator: Option<Generator>,
    /// Paths or names of 3D models referenced by the source, kept for targets that link models.
    pub models: Vec<String>,
}

impl Footprint {
    pub fn copper_pads(&self) -> impl Iterator<Item = &Pad> {
        self.pads
            .iter()
            .filter(|p| p.layers.iter().any(|l| l.role == Role::Copper))
    }

    /// Distinct pad numbers with copper, sorted naturally.
    pub fn terminals(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .copper_pads()
            .map(|p| p.number.clone())
            .filter(|n| !n.is_empty())
            .collect();
        v.sort_by(|a, b| natural(a, b));
        v.dedup();
        v
    }

    pub fn bbox(&self) -> (Pt, Pt) {
        let mut lo = Pt::new(f64::MAX, f64::MAX);
        let mut hi = Pt::new(f64::MIN, f64::MIN);
        let mut add = |p: Pt| {
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y);
        };
        for p in &self.pads {
            let (w, h) = if (p.rotation / 90.0).round() as i64 % 2 != 0 {
                (p.size.y, p.size.x)
            } else {
                (p.size.x, p.size.y)
            };
            add(Pt::new(p.at.x - w / 2.0, p.at.y - h / 2.0));
            add(Pt::new(p.at.x + w / 2.0, p.at.y + h / 2.0));
        }
        for d in &self.graphics {
            match &d.graphic {
                Graphic::Line { a, b, .. } | Graphic::Rect { a, b, .. } => {
                    add(*a);
                    add(*b);
                }
                Graphic::Circle { center, radius, .. } => {
                    add(Pt::new(center.x - radius, center.y - radius));
                    add(Pt::new(center.x + radius, center.y + radius));
                }
                Graphic::Arc { start, mid, end, .. } => {
                    add(*start);
                    add(*mid);
                    add(*end);
                }
                Graphic::Poly { points, .. } => points.iter().for_each(|p| add(*p)),
                Graphic::Text { .. } => {}
            }
        }
        if lo.x > hi.x {
            return (Pt::new(0.0, 0.0), Pt::new(0.0, 0.0));
        }
        (lo, hi)
    }
}

/// Natural order for pad and pin numbers: `2` before `10`, `A2` before `A10`.
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    fn split(s: &str) -> (String, u64, String) {
        let pre: String = s.chars().take_while(|c| !c.is_ascii_digit()).collect();
        let rest = &s[pre.len()..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let post = rest[digits.len()..].to_owned();
        (pre, digits.parse().unwrap_or(0), post)
    }
    split(a).cmp(&split(b))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinType {
    Input,
    Output,
    Bidirectional,
    TriState,
    Passive,
    PowerIn,
    PowerOut,
    OpenCollector,
    OpenEmitter,
    NoConnect,
    Unspecified,
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// The pin points left, i.e. it sits on the right side of the body.
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AltFunction {
    pub name: String,
    pub pin_type: PinType,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub number: String,
    pub name: String,
    pub pin_type: PinType,
    /// Where the pin's connection point is, in grid units (1.27 mm).
    pub at: Pt,
    /// The direction from the connection point toward the body.
    pub direction: Direction,
    pub length: f64,
    pub hidden: bool,
    pub alternates: Vec<AltFunction>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SymbolUnit {
    pub name: String,
    pub body: Vec<Graphic>,
    pub pins: Vec<Pin>,
    /// The De Morgan alternate body, if any.
    pub alternate_body: Option<Vec<Graphic>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Symbol {
    pub ir: u32,
    pub name: String,
    pub reference: String,
    pub value: String,
    pub description: String,
    pub units: Vec<SymbolUnit>,
}

impl Symbol {
    pub fn pins(&self) -> impl Iterator<Item = &Pin> {
        self.units.iter().flat_map(|u| u.pins.iter())
    }
    pub fn pin_numbers(&self) -> Vec<String> {
        let mut v: Vec<String> = self.pins().map(|p| p.number.clone()).collect();
        v.sort_by(|a, b| natural(a, b));
        v.dedup();
        v
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BodyShape {
    /// A model file stored as an artifact (`format` is `step`, `wrl` or `glb`).
    Model { artifact: String, format: String },
    /// A box over the body outline: length along x, width along y, height above standoff.
    Box {
        length: f64,
        width: f64,
        height: f64,
        standoff: f64,
    },
    /// Leads drawn as small boxes, when known, for a slightly better degraded body.
    BoxWithLeads {
        length: f64,
        width: f64,
        height: f64,
        standoff: f64,
        leads: Vec<(Pt, Pt, f64)>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub ir: u32,
    pub shape: BodyShape,
    pub offset: [f64; 3],
    pub rotation: [f64; 3],
    pub scale: [f64; 3],
    /// True when this is a primitive standing in for a real model.
    pub degraded: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PinMapEntry {
    pub pin: String,
    pub pads: Vec<String>,
}

/// Symbol pins to footprint pads, many to many (several GND pins, an exposed pad joined to a pin).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PinMap {
    pub ir: u32,
    pub entries: Vec<PinMapEntry>,
}

/// Package description, the input to generators.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub ir: u32,
    /// Readable name such as `SOT-23-5` or `QFN-32-1EP_5x5mm`.
    pub name: String,
    /// The outline it describes, in canonical form (`so-8_3.9x4.9_p1.27_s6_ccw`).
    #[serde(default)]
    pub outline: String,
    pub family: String,
    pub terminals: u32,
    pub pitch: Option<f64>,
    pub body_length: Option<f64>,
    pub body_width: Option<f64>,
    pub height: Option<f64>,
    pub exposed_pad: Option<Pt>,
    /// The package of `std` that draws it, as an expression of the type `Package`; a chip has the body of a capacitor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub std: Option<String>,
    pub standards: Vec<String>,
}

/// One value of a part with what it can be quoted from. Quantities are in SI base units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Rated {
    /// As the schema names it: `supply_voltage.abs_max`.
    pub property: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// The value itself, where it is one number.
    pub value: Option<f64>,
    /// The symbol of the unit: `V`.
    pub unit: String,
    /// Under which it holds, as text: `load_current` and `600 mA`.
    pub conditions: Vec<(String, String)>,
    /// The page of the maker's document; `None` for a value from elsewhere.
    pub page: Option<u32>,
    /// The words on that page.
    pub words: String,
    /// Who states it: `manufacturer:diodes`, `jlcpcb`.
    pub sources: Vec<String>,
}

/// What is known of a part beside its drawings. Only what may be relied on is a value; the rest is named.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Facts {
    /// The id of the part in ZapSourcing.
    pub id: String,
    /// When it was looked up, `YYYY-MM-DD`.
    pub day: String,
    /// Whether another maker sells a part under the same number, so that a name needs the maker.
    pub shared_number: bool,
    /// What kind of part it is, as the sources say it: `Schottky Diodes`.
    pub category: String,
    pub package: Option<Package>,
    pub values: Vec<Rated>,
    /// Values that sources disagree on or that only one weak source states, a line each.
    pub left_out: Vec<String>,
}

/// The fields every target maps into its own property names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct PartRecord {
    pub mpn: String,
    pub manufacturer: String,
    pub description: String,
    pub value: String,
    pub datasheet: Option<String>,
    pub orderables: Vec<(String, String)>,
    pub package: Option<String>,
    pub reference: String,
    pub licence: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["10", "2", "1", "EP", "A10", "A2"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, vec!["1", "2", "10", "A2", "A10", "EP"]);
    }
}
