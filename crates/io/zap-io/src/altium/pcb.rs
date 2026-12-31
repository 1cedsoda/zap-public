//! A board (`.PcbDoc`): what it holds, by Altium's own numbers, with every place seen from the board's origin (+y up).
//! Offsets are those of `docs/altium-pcbdoc-format.md` in universal-netlist (Apache-2.0).

use std::collections::BTreeMap;

use zap_base::num::Angle;

use crate::altium::error::AltiumError;
use crate::altium::ole::Compound;
use crate::altium::record::{Block, Reader, Record, Units, decode};
use crate::altium::sch::At;

pub mod library;
#[cfg(test)]
mod tests;

pub const TOP: u8 = 1;
pub const BOTTOM: u8 = 32;
pub const KEEPOUT: u8 = 56;
/// Every copper layer at once.
pub const MULTI: u8 = 74;

/// Whether a layer is an internal plane: copper but for what is drawn on it.
pub fn is_plane(layer: u8) -> bool {
    (39..=54).contains(&layer)
}

/// The bits of `KEEPOUTRESTRICTIONS`, in the order of Altium's dialog. No source describes them: every keepout of the
/// boards that were read has 0 to 31 there, and pours lie in those without bit 4.
pub const VIAS: u8 = 1;
pub const COPPER: u8 = 4;
const EVERYTHING: u8 = 31;

/// What every figure on the board says first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Common {
    pub layer: u8,
    /// Keeps copper out and is none itself.
    pub keepout: bool,
    /// What a keepout keeps out: [`VIAS`], tracks (2), [`COPPER`], pads on the surface (8) and through the board (16).
    pub against: u8,
    pub tented: (bool, bool),
    pub net: Option<usize>,
    pub polygon: Option<usize>,
    pub component: Option<usize>,
}

impl Common {
    /// Of a track, arc or fill, which has what a keepout is against after the number of its layer.
    fn drawn(block: &Block, against: usize) -> Common {
        let against = block.u32(against).and_then(|v| u8::try_from(v).ok());
        Common {
            against: against.unwrap_or(EVERYTHING),
            ..Common::of(block)
        }
    }
    fn of(block: &Block) -> Common {
        let index = |at| block.u16(at).filter(|n| *n != 0xFFFF).map(usize::from);
        let flags = block.u8(1).unwrap_or(0);
        Common {
            layer: block.u8(0).unwrap_or(0),
            keepout: block.u8(2) == Some(2),
            against: EVERYTHING,
            tented: (flags & 32 != 0, flags & 64 != 0),
            net: index(3),
            polygon: index(5),
            component: index(7),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    /// What the board shows.
    pub designator: String,
    pub pattern: String,
    pub at: At,
    pub bottom: bool,
    pub angle: Angle,
    pub unique: String,
    /// Its copper joins the nets of its pads on purpose.
    pub net_tie: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    pub common: Common,
    pub ends: [At; 2],
    pub width: i64,
}

/// Counterclockwise from `start` to `end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arc {
    pub common: Common,
    pub center: At,
    pub radius: i64,
    pub start: Angle,
    /// Turns from the start to the end: more than nothing, a full turn at most.
    pub sweep: Angle,
    pub width: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fill {
    pub common: Common,
    pub corners: [At; 2],
    pub angle: Angle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Via {
    pub common: Common,
    pub at: At,
    pub diameter: i64,
    pub hole: i64,
    pub span: (u8, u8),
    pub mask: i64,
    pub plane: Plane,
    /// Its diameter differs from layer to layer.
    pub layered: bool,
}

/// How a hole meets the planes it goes through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Plane {
    /// 0 not at all, 1 by spokes, 2 directly.
    pub style: u8,
    pub spoke: i64,
    pub gap: i64,
    /// From the edge of the hole to the copper of another net.
    pub clearance: i64,
}

impl Plane {
    fn of(block: &Block, at: usize) -> Plane {
        let units = |offset| block.units(at + offset).unwrap_or_default().0;
        Plane {
            style: block.u8(at).unwrap_or(0),
            spoke: units(1),
            gap: units(7),
            clearance: units(15),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Round,
    Rect,
    Octagon,
    /// With the corners' radius in percent of half the shorter side.
    Rounded(u8),
}

/// The copper of a pad on one layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Figure {
    pub shape: Shape,
    pub size: (i64, i64),
    /// From the hole to the middle.
    pub offset: At,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pad {
    pub common: Common,
    pub name: String,
    pub at: At,
    pub angle: Angle,
    /// On the top, an inner layer and the bottom.
    pub figures: [Figure; 3],
    pub hole: i64,
    /// The length of a slot and its turn in the pad.
    pub slot: Option<(i64, Angle)>,
    /// The hole is a square as wide as `hole`.
    pub square: bool,
    pub plated: bool,
    pub mask: i64,
    pub paste: i64,
    pub plane: Plane,
    /// Its figure differs from layer to layer.
    pub layered: bool,
}

/// A corner of an outline, and how the outline goes on from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corner {
    pub at: At,
    /// To the next corner on a circle: the middle point of the arc.
    pub through: Option<At>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub common: Common,
    /// Its place among the regions of the file.
    pub index: usize,
    /// 0 a figure, 1 a hole in the pours around it.
    pub kind: i64,
    pub through_board: bool,
    /// It is the copper of a pad: the place of the pad among the figures of its footprint, from one.
    pub pad: Option<usize>,
    pub outline: Vec<Corner>,
    pub holes: Vec<Vec<At>>,
}

/// A pour or, on a plane, the part of a net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Polygon {
    pub name: String,
    pub layer: u8,
    pub net: Option<usize>,
    pub outline: Vec<Corner>,
    pub plane: bool,
    pub hatched: bool,
    /// Pieces that reach nothing of its net stay.
    pub islands: bool,
    /// The place in the order of pouring, the first pours first.
    pub order: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub kind: String,
    pub name: String,
    pub enabled: bool,
    pub priority: i64,
    pub scopes: [String; 2],
    /// The outline of a room.
    pub outline: Vec<Corner>,
    pub record: Record,
}

/// How far the opening of the solder mask or paste over a figure reaches beyond it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expansion {
    /// As the rule says.
    Rule,
    By(i64),
}

/// The openings that a figure of copper has, which has none by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    /// `Region`, `Track`, `Arc` or `Fill`.
    pub object: String,
    /// Its place among those of the file.
    pub index: usize,
    pub mask: Option<Expansion>,
    pub paste: Option<Expansion>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    pub name: String,
    /// 0 nets, 1 components, 6 differential pairs.
    pub kind: i64,
    pub members: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub common: Common,
    pub at: At,
    pub height: i64,
    pub angle: Angle,
    pub mirrored: bool,
    /// The width of the pen.
    pub pen: i64,
    /// In a font of the machine, not in strokes of a pen: `height` is that of its line then.
    pub is_font: bool,
    pub text: String,
    pub is_designator: bool,
    pub is_comment: bool,
}

/// A layer of the stack, from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stacked {
    Copper {
        layer: u8,
        name: String,
        thickness: i64,
    },
    Dielectric {
        name: String,
        height: i64,
        /// The relative permittivity in thousandths.
        constant: i64,
        material: String,
        /// 1 core, 2 prepreg, 3 solder mask.
        kind: i64,
    },
}

/// A 3D model of a component: which file of the board, and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    pub component: Option<usize>,
    pub model: Option<usize>,
    pub at: At,
    pub angle: Angle,
    /// Around x, y and z, in the model's own frame.
    pub turns: [Angle; 3],
    pub up: i64,
    /// From the board to the lower and the upper end.
    pub heights: (i64, i64),
    /// What it covers; without a model it is this area between its heights.
    pub outline: Vec<At>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// The STEP file, compressed with zlib.
    pub data: Vec<u8>,
}

/// What a mechanical layer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// The drawing of the parts for who assembles the board.
    Assembly {
        bottom: bool,
    },
    Courtyard {
        bottom: bool,
    },
    /// Words and drawings for people who make or assemble the board.
    Notes,
    Dimensions,
}

impl Purpose {
    /// By the kind that newer files state, else by the name people gave the layer.
    fn of(kind: &str, name: &str) -> Option<Purpose> {
        let side = |bottom: bool| {
            Some(match kind {
                "AssemblyTop" | "AssemblyBottom" | "ComponentOutlineTop" | "ComponentOutlineBottom" => {
                    Purpose::Assembly { bottom }
                }
                "CourtyardTop" | "CourtyardBottom" => Purpose::Courtyard { bottom },
                "AssemblyNotes" | "FabNotes" => Purpose::Notes,
                "Dimensions" => Purpose::Dimensions,
                _ => return None,
            })
        };
        if !kind.is_empty() {
            return side(kind.ends_with("Bottom"));
        }
        let name = name.to_ascii_lowercase();
        let says = |word: &str| name.contains(word);
        let bottom = says("bot");
        if says("courtyard") {
            Some(Purpose::Courtyard { bottom })
        } else if says("note") {
            Some(Purpose::Notes)
        } else if says("assembly") || says("component outline") {
            Some(Purpose::Assembly { bottom })
        } else if says("dimension") {
            Some(Purpose::Dimensions)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    /// The mechanical layers whose use is known.
    pub purposes: BTreeMap<u8, Purpose>,
    pub outline: Vec<Corner>,
    pub stack: Vec<Stacked>,
    pub nets: Vec<String>,
    pub components: Vec<Component>,
    pub tracks: Vec<Track>,
    pub arcs: Vec<Arc>,
    pub fills: Vec<Fill>,
    pub vias: Vec<Via>,
    pub pads: Vec<Pad>,
    pub regions: Vec<Region>,
    pub polygons: Vec<Polygon>,
    pub texts: Vec<Text>,
    pub rules: Vec<Rule>,
    pub classes: Vec<Class>,
    /// (name, positive net, negative net).
    pub pairs: Vec<(String, String, String)>,
    pub openings: Vec<Opening>,
    pub bodies: Vec<Body>,
    pub models: Vec<Model>,
}

/// The number a layer's token stands for.
pub fn layer_number(token: &str) -> Option<u8> {
    let token = token.trim().to_ascii_uppercase();
    let numbered = |prefix: &str, first: u8, last: u8| -> Option<u8> {
        let n: u8 = token.strip_prefix(prefix)?.parse().ok()?;
        first.checked_add(n.checked_sub(1)?).filter(|n| *n <= last)
    };
    Some(match token.as_str() {
        "TOP" => TOP,
        "BOTTOM" => BOTTOM,
        "TOPOVERLAY" => 33,
        "BOTTOMOVERLAY" => 34,
        "TOPPASTE" => 35,
        "BOTTOMPASTE" => 36,
        "TOPSOLDER" => 37,
        "BOTTOMSOLDER" => 38,
        "DRILLGUIDE" => 55,
        "KEEPOUT" => KEEPOUT,
        "DRILLDRAWING" => 73,
        "MULTILAYER" => MULTI,
        _ => {
            return numbered("MID", 2, 31)
                .or_else(|| numbered("PLANE", 39, 54))
                .or_else(|| numbered("MECHANICAL", 57, 72));
        }
    })
}

struct Parser<'f, 'b> {
    file: &'f Compound<'b>,
    origin: At,
    /// A library has the corners of a region without arcs.
    is_library: bool,
}

/// How many blocks a figure of this kind has. No file has had another kind.
fn block_count(kind: u8) -> Option<usize> {
    match kind {
        PAD => Some(6),
        TEXT => Some(2),
        ARC | VIA | TRACK | FILL | REGION | BODY => Some(1),
        _ => None,
    }
}

const ARC: u8 = 1;
const PAD: u8 = 2;
const VIA: u8 = 3;
const TRACK: u8 = 4;
const TEXT: u8 = 5;
const FILL: u8 = 6;
const REGION: u8 = 11;
const BODY: u8 = 12;

/// The place of a figure in its stream, its kind and its blocks.
type Found<'e, 'b> = (usize, u8, &'e [Block<'b>]);

const FULL: i64 = 360_000_000;

impl Parser<'_, '_> {
    fn stream(&self, storage: &str) -> Vec<u8> {
        self.file.stream(&[storage, "Data"]).unwrap_or_default()
    }

    fn records(&self, storage: &str, lead: usize) -> Result<Vec<Record>, AltiumError> {
        Reader::new(storage, &self.stream(storage)).records(lead)
    }

    /// Calls `each` with every figure of the kinds in a stream.
    fn figures(
        mut reader: Reader,
        kinds: &[u8],
        mut each: impl FnMut(Found<'_, '_>),
    ) -> Result<(), AltiumError> {
        let mut place = 0;
        while !reader.is_done() {
            let kind = reader.u8()?;
            let Some(count) = block_count(kind).filter(|_| kinds.contains(&kind)) else {
                return Err(AltiumError::format(format!("figures of the kinds {kinds:?}")));
            };
            let blocks: Result<Vec<Block>, AltiumError> = (0..count).map(|_| reader.block()).collect();
            each((place, kind, &blocks?));
            place += 1;
        }
        Ok(())
    }

    fn on_board(&self, x: i64, y: i64) -> At {
        At {
            x: x - self.origin.x,
            y: y - self.origin.y,
        }
    }

    fn at(&self, block: &Block, offset: usize) -> At {
        let of = |at| block.units(at).unwrap_or_default().0;
        self.on_board(of(offset), of(offset + 4))
    }

    /// Corners in fractions of a unit, after how many there are; the last is left out where it repeats the first.
    fn corners(&self, block: &Block) -> Option<Vec<At>> {
        let round = |v: f64| zap_base::num::round::round_f64_to_i64(v);
        let mut rest = block.after(4);
        let mut out = Vec::new();
        for _ in 0..block.u32(0)? {
            out.push(self.on_board(round(rest.f64(0)?)?, round(rest.f64(8)?)?));
            rest = rest.after(16);
        }
        if out.len() > 1 && out.first() == out.last() {
            out.pop();
        }
        Some(out)
    }

    fn at_keys(&self, record: &Record, x: &str, y: &str) -> Option<At> {
        Some(self.on_board(record.length(x)?.0, record.length(y)?.0))
    }

    /// The corners `VX0`, `VY0` and on; the last repeats the first and is left out.
    fn shape(&self, record: &Record) -> Vec<Corner> {
        let mut corners = Vec::new();
        for n in 0.. {
            let key = |name: &str| format!("{name}{n}");
            let Some(at) = self.at_keys(record, &key("VX"), &key("VY")) else {
                break;
            };
            let arc = (record.int(&key("KIND")) == 1).then(|| {
                let center = self.at_keys(record, &key("CX"), &key("CY"))?;
                let radius = record.length(&key("R"))?.0;
                Some((center, radius, record.angle(&key("SA")), record.angle(&key("EA"))))
            });
            corners.push((at, arc.flatten()));
        }
        outline(corners)
    }
}

/// The point of a circle at an angle.
pub fn on_circle(center: At, radius: i64, angle: Angle) -> At {
    let round = |v: f64| zap_base::num::round::round_f64_to_i64(v).unwrap_or(0);
    let (dx, dy) = match angle.quarter_turns() {
        Some(0) => (radius, 0),
        Some(1) => (0, radius),
        Some(2) => (-radius, 0),
        Some(_) => (0, -radius),
        None => {
            let a = angle.to_radians_f64();
            let r = radius as f64;
            (
                round(r * zap_base::num::math::cos(a)),
                round(r * zap_base::num::math::sin(a)),
            )
        }
    };
    At {
        x: center.x + dx,
        y: center.y + dy,
    }
}

type Circle = (At, i64, Angle, Angle);

/// How far an arc goes counterclockwise from its start to its end: a full turn where both are one.
fn sweep(start: Angle, end: Angle) -> Angle {
    match (end.0 - start.0).rem_euclid(FULL) {
        0 => Angle(FULL),
        turn => Angle(turn),
    }
}

fn outline(corners: Vec<(At, Option<Circle>)>) -> Vec<Corner> {
    let mut out: Vec<Corner> = corners
        .iter()
        .map(|(at, arc)| Corner {
            at: *at,
            through: arc.map(|(center, radius, start, end)| {
                let middle = Angle(start.0 + sweep(start, end).0 / 2);
                on_circle(center, radius, middle)
            }),
        })
        .collect();
    if out.len() > 1 && out.first().map(|c| c.at) == out.last().map(|c| c.at) {
        out.pop();
    }
    out
}

impl Board {
    pub fn parse(bytes: &[u8]) -> Result<Board, AltiumError> {
        let file = Compound::open(bytes)?;
        if !file.has_storage("Board6") {
            return Err(AltiumError::format("a board in the binary form".to_owned()));
        }
        let mut p = Parser {
            file: &file,
            origin: At::default(),
            is_library: false,
        };
        let mut out = Board::default();
        let settings = p.records("Board6", 0)?.into_iter().next().unwrap_or_default();
        p.origin = At {
            x: settings.length("ORIGINX").unwrap_or_default().0,
            y: settings.length("ORIGINY").unwrap_or_default().0,
        };
        out.purposes = purposes(&settings);
        out.outline = p.shape(&settings);
        out.stack = stack(&settings);
        out.nets = p
            .records("Nets6", 0)?
            .iter()
            .map(|r| r.text("NAME").to_owned())
            .collect();
        out.objects(&p)?;
        out.primitives(&p)?;
        out.models(&p)?;
        Ok(out)
    }

    /// Everything that is a record of text.
    fn objects(&mut self, p: &Parser) -> Result<(), AltiumError> {
        for r in p.records("Components6", 0)? {
            self.components.push(Component {
                designator: r.text("SOURCEDESIGNATOR").to_owned(),
                pattern: r.text("PATTERN").to_owned(),
                at: p.at_keys(&r, "X", "Y").unwrap_or_default(),
                bottom: r.text("LAYER").starts_with("BOTTOM"),
                angle: r.angle("ROTATION"),
                unique: r.text("UNIQUEID").to_owned(),
                net_tie: matches!(r.int("COMPONENTKIND"), 3 | 4),
            });
        }
        for r in p.records("Polygons6", 0)? {
            let layer = layer_number(r.text("LAYER")).unwrap_or(0);
            // A name is written as the numbers of its characters.
            let name = r.text("NAME");
            let characters: Option<String> = name
                .split(',')
                .map(|n| n.trim().parse().ok().and_then(char::from_u32))
                .collect();
            self.polygons.push(Polygon {
                name: characters.unwrap_or_else(|| name.to_owned()),
                islands: r.get("REMOVEDEAD").is_some() && !r.is_set("REMOVEDEAD"),
                layer,
                net: r
                    .get("NET")
                    .and_then(|n| n.trim().parse().ok())
                    .filter(|n| *n < self.nets.len()),
                outline: p.shape(&r),
                plane: is_plane(layer),
                hatched: !matches!(r.text("HATCHSTYLE"), "" | "Solid" | "None"),
                order: r.int("POURINDEX"),
            });
        }
        for r in p.records("Rules6", 2)? {
            self.rules.push(Rule {
                kind: r.text("RULEKIND").to_owned(),
                name: r.text("NAME").to_owned(),
                enabled: r.is_set("ENABLED"),
                priority: r.int("PRIORITY"),
                scopes: [
                    r.text("SCOPE1EXPRESSION").to_owned(),
                    r.text("SCOPE2EXPRESSION").to_owned(),
                ],
                outline: p.shape(&r),
                record: r,
            });
        }
        for r in p.records("Classes6", 0)? {
            // The classes of everything are not the project's.
            if !r.is_set("SUPERCLASS") {
                let members = (0..).map_while(|n| r.get(&format!("M{n}"))).map(str::to_owned);
                self.classes.push(Class {
                    name: r.text("NAME").to_owned(),
                    kind: r.int("KIND"),
                    members: members.collect(),
                });
            }
        }
        for r in p.records("ExtendedPrimitiveInformation", 0)? {
            let expansion = |side: &str| match r.text(&format!("{side}MASKEXPANSIONMODE")) {
                "Rule" => Some(Expansion::Rule),
                "Manual" => r
                    .length(&format!("{side}MASKEXPANSION_MANUAL"))
                    .map(|l| Expansion::By(l.0)),
                _ => None,
            };
            self.openings.push(Opening {
                object: r.text("PRIMITIVEOBJECTID").to_owned(),
                index: usize::try_from(r.int("PRIMITIVEINDEX")).unwrap_or(usize::MAX),
                mask: expansion("SOLDER"),
                paste: expansion("PASTE"),
            });
        }
        for r in p.records("DifferentialPairs6", 0)? {
            let text = |name: &str| r.text(name).to_owned();
            self.pairs
                .push((text("NAME"), text("POSITIVENETNAME"), text("NEGATIVENETNAME")));
        }
        Ok(())
    }

    fn primitives(&mut self, p: &Parser) -> Result<(), AltiumError> {
        let wide = wide_strings(&p.stream("WideStrings6"));
        for (storage, kind) in [
            ("Tracks6", TRACK),
            ("Arcs6", ARC),
            ("Fills6", FILL),
            ("Vias6", VIA),
            ("Pads6", PAD),
            ("ShapeBasedRegions6", REGION),
            ("Texts6", TEXT),
        ] {
            let bytes = p.stream(storage);
            let reader = Reader::new(storage, &bytes);
            Parser::figures(reader, &[kind], |found| self.figure(p, found, &wide))?;
        }
        Ok(())
    }

    fn figure(&mut self, p: &Parser, (place, kind, blocks): Found, wide: &BTreeMap<u32, String>) {
        let units = |b: &Block, at| b.units(at).unwrap_or_default().0;
        match (kind, blocks) {
            (TRACK, [b]) => self.tracks.push(Track {
                common: Common::drawn(b, 0x2D),
                ends: [p.at(b, 0x0D), p.at(b, 0x15)],
                width: units(b, 0x1D),
            }),
            (ARC, [b]) => {
                let start = b.angle(0x19).unwrap_or(Angle::ZERO);
                let end = b.angle(0x21).unwrap_or(Angle::ZERO);
                self.arcs.push(Arc {
                    common: Common::drawn(b, 0x38),
                    center: p.at(b, 0x0D),
                    radius: units(b, 0x15),
                    start,
                    sweep: sweep(start, end),
                    width: units(b, 0x29),
                });
            }
            (FILL, [b]) => self.fills.push(Fill {
                common: Common::drawn(b, 0x2E),
                corners: [p.at(b, 0x0D), p.at(b, 0x15)],
                angle: b.angle(0x1D).unwrap_or(Angle::ZERO),
            }),
            (VIA, [b]) => self.vias.push(Via {
                common: Common::of(b),
                at: p.at(b, 0x0D),
                diameter: units(b, 0x15),
                hole: units(b, 0x19),
                span: (b.u8(0x1D).unwrap_or(TOP), b.u8(0x1E).unwrap_or(BOTTOM)),
                mask: units(b, 0x36),
                plane: Plane::of(b, 0x1F),
                layered: b.u8(0x4A).is_some_and(|mode| mode != 0),
            }),
            (PAD, [name, _, _, _, main, more]) => self.pads.push(pad(p, name, main, more)),
            (REGION, [b]) => self.regions.extend(region(p, b, place)),
            (TEXT, [b, text]) => self.text(p, b, text, wide),
            (BODY, [b]) => self.body(p, b),
            _ => {}
        }
    }

    fn text(&mut self, p: &Parser, b: &Block, text: &Block, wide: &BTreeMap<u32, String>) {
        let units = |at| b.units(at).unwrap_or_default().0;
        let unicode = b.u32(115).and_then(|n| wide.get(&n)).filter(|t| !t.is_empty());
        let text = unicode.cloned().unwrap_or_else(|| text.short_text());
        let common = Common::of(b);
        let is_designator = b.u8(0x29).is_some_and(|v| v != 0);
        if let (true, Some(component)) = (is_designator, common.component)
            && let Some(component) = self.components.get_mut(component)
            && !text.is_empty()
        {
            component.designator.clone_from(&text);
        }
        self.texts.push(Text {
            common,
            at: p.at(b, 0x0D),
            height: units(0x15),
            angle: b.angle(0x1B).unwrap_or(Angle::ZERO),
            mirrored: b.u8(0x23).is_some_and(|v| v != 0),
            pen: units(0x24),
            // Newer files have it again behind the frame of the text.
            is_font: b.u8(160).or(b.u8(43)) == Some(1),
            text,
            is_designator,
            is_comment: b.u8(0x28).is_some_and(|v| v != 0),
        });
    }

    fn body(&mut self, p: &Parser, b: &Block) {
        let length = b.u32(0x12).unwrap_or(0) as usize;
        let r = Record::parse(b.after(0x16).0.get(..length).unwrap_or(&[]));
        let id = r.text("MODELID");
        let angle = |name: &str| r.angle(name);
        self.bodies.push(Body {
            component: Common::of(b).component,
            model: self.models.iter().position(|m| !id.is_empty() && m.id == id),
            at: p.at_keys(&r, "MODEL.2D.X", "MODEL.2D.Y").unwrap_or_default(),
            angle: angle("MODEL.2D.ROTATION"),
            turns: ["MODEL.3D.ROTX", "MODEL.3D.ROTY", "MODEL.3D.ROTZ"].map(angle),
            up: r.length("MODEL.3D.DZ").unwrap_or_default().0,
            heights: (
                r.length("STANDOFFHEIGHT").unwrap_or_default().0,
                r.length("OVERALLHEIGHT").unwrap_or_default().0,
            ),
            outline: p.corners(&b.after(0x16 + length)).unwrap_or_default(),
        });
    }

    fn models(&mut self, p: &Parser) -> Result<(), AltiumError> {
        self.models = models(p.file, &["Models"])?;
        let bytes = p.stream("ComponentBodies6");
        let reader = Reader::new("ComponentBodies6", &bytes);
        Parser::figures(reader, &[BODY], |found| self.figure(p, found, &BTreeMap::new()))
    }
}

/// The 3D models in a storage: their records, and each file in a stream of its number.
fn models(file: &Compound, storage: &[&str]) -> Result<Vec<Model>, AltiumError> {
    let stream = |name: &str| file.stream(&[storage, &[name]].concat()).unwrap_or_default();
    let records = Reader::new("Models", &stream("Data")).records(0)?;
    let models = records.iter().enumerate().map(|(n, r)| Model {
        id: r.text("ID").to_owned(),
        name: r.text("NAME").to_owned(),
        data: stream(&n.to_string()),
    });
    Ok(models.collect())
}

fn purposes(settings: &Record) -> BTreeMap<u8, Purpose> {
    let of = |layer: u8| {
        let text = |what: &str| settings.text(&format!("LAYER{layer}{what}"));
        Some((layer, Purpose::of(text("MECHKIND"), text("NAME"))?))
    };
    (57..=72).filter_map(of).collect()
}

/// The strings that texts name by number: `u32` number, `u32` length in bytes, UTF-16.
fn wide_strings(bytes: &[u8]) -> BTreeMap<u32, String> {
    let mut out = BTreeMap::new();
    let mut rest = Block(bytes);
    while let (Some(n), Some(length)) = (rest.u32(0), rest.u32(4)) {
        let Some(text) = rest.0.get(8..8usize.saturating_add(length as usize)) else {
            break;
        };
        let units: Vec<u16> = text
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        out.insert(
            n,
            String::from_utf16_lossy(&units).trim_end_matches('\0').to_owned(),
        );
        rest = rest.after(8 + text.len());
    }
    out
}

fn pad(p: &Parser, name: &Block, b: &Block, more: &Block) -> Pad {
    let units = |b: &Block, at| b.units(at).unwrap_or_default().0;
    let common = Common::of(b);
    let figure = |n: usize, layer: usize| {
        let shape = match b.u8(0x31 + n) {
            Some(2) => Shape::Rect,
            Some(3) => Shape::Octagon,
            _ => Shape::Round,
        };
        let rounded = more.u8(0x214 + layer - 1) == Some(9);
        Figure {
            shape: if rounded {
                Shape::Rounded(more.u8(0x234 + layer - 1).unwrap_or(0).min(100))
            } else {
                shape
            },
            size: (units(b, 0x15 + 8 * n), units(b, 0x19 + 8 * n)),
            offset: At {
                x: units(more, 0x113 + 4 * (layer - 1)),
                y: units(more, 0x193 + 4 * (layer - 1)),
            },
        }
    };
    let mut figures = [figure(0, 1), figure(1, 2), figure(2, 32)];
    // A pad on an inner or outer layer states its one figure as that of the top.
    if common.layer != MULTI || b.u8(0x3E) == Some(0) {
        figures = [figures[0]; 3];
    }
    let slot = more.u8(0x106) == Some(2);
    Pad {
        common,
        name: decode(name.short_text().as_bytes()),
        at: p.at(b, 0x0D),
        angle: b.angle(0x34).unwrap_or(Angle::ZERO),
        figures,
        hole: units(b, 0x2D),
        slot: slot.then(|| (units(more, 0x107), more.angle(0x10B).unwrap_or(Angle::ZERO))),
        square: more.u8(0x106) == Some(1),
        plated: b.u8(0x3C).is_some_and(|v| v != 0),
        plane: Plane::of(b, 0x43),
        layered: common.layer == MULTI && b.u8(0x3E).is_some_and(|mode| mode != 0),
        mask: units(b, 0x5A),
        paste: units(b, 0x56),
    }
}

/// A region with the arcs that its outline has on a board; one cut off is left out.
fn region(p: &Parser, b: &Block, index: usize) -> Option<Region> {
    let holes = b.u16(0x0E)?;
    let length = b.u32(0x12)? as usize;
    let properties = Record::parse(b.0.get(0x16..0x16usize.checked_add(length)?)?);
    let mut rest = b.after(0x16 + length);
    let count = rest.u32(0)? as usize;
    let mut corners = Vec::new();
    if p.is_library {
        corners.extend(p.corners(&rest)?.into_iter().map(|at| (at, None)));
        rest = rest.after(16usize.checked_mul(count)?);
    }
    rest = rest.after(4);
    for _ in 0..if p.is_library { 0 } else { count + 1 } {
        let arc = rest.u8(0)? != 0;
        let circle = arc.then(|| {
            let radius = rest.units(0x11)?.0;
            Some((p.at(&rest, 9), radius, rest.angle(0x15)?, rest.angle(0x1D)?))
        });
        rest.units(5)?;
        corners.push((p.at(&rest, 1), circle.flatten()));
        rest = rest.after(37);
    }
    let mut inside = Vec::new();
    for _ in 0..holes {
        inside.push(p.corners(&rest)?);
        rest = rest.after(4 + 16 * rest.u32(0)? as usize);
    }
    let against = properties
        .get("KEEPOUTRESTRICTIONS")
        .and_then(|v| v.trim().parse().ok());
    Some(Region {
        common: Common {
            against: against.unwrap_or(EVERYTHING),
            ..Common::of(b)
        },
        index,
        kind: properties.int("KIND"),
        through_board: properties.is_set("ISBOARDCUTOUT"),
        pad: properties.get("PADINDEX").and_then(|n| n.trim().parse().ok()),
        outline: outline(corners),
        holes: inside,
    })
}

/// The stack from the top: the list of newer files, else the chain of copper layers with what is under each.
fn stack(settings: &Record) -> Vec<Stacked> {
    let length = |name: String| settings.length(&name).unwrap_or_default().0;
    let constant = |name: String| {
        let value = settings.number(&name).unwrap_or(0.0) * 1e3;
        zap_base::num::round::round_f64_to_i64(value).unwrap_or(0)
    };
    let text = |name: String| settings.text(&name).to_owned();
    let dielectric = |of: &str| Stacked::Dielectric {
        name: text(format!("{of}NAME")),
        height: length(format!("{of}DIELHEIGHT")),
        constant: constant(format!("{of}DIELCONST")),
        material: text(format!("{of}DIELMATERIAL")),
        kind: settings.int(&format!("{of}DIELTYPE")),
    };
    let mut out = Vec::new();
    for n in 0.. {
        let of = format!("V9_STACK_LAYER{n}_");
        let Some(id) = settings.get(&format!("{of}LAYERID")) else {
            break;
        };
        let id: u32 = id.trim().parse().unwrap_or(0);
        let number = u8::try_from(id & 0xFFFF).unwrap_or(BOTTOM);
        let layer = match id >> 16 {
            0x0100 => number,
            0x0101 => number.saturating_add(38),
            0x0104 => {
                out.push(dielectric(&of));
                continue;
            }
            0x0103 if matches!(number, 10 | 11) => {
                out.push(dielectric(&of));
                continue;
            }
            _ => continue,
        };
        out.push(Stacked::Copper {
            layer,
            name: text(format!("{of}NAME")),
            thickness: length(format!("{of}COPTHICK")),
        });
    }
    if out.iter().any(|s| matches!(s, Stacked::Copper { .. })) {
        return out;
    }
    let mask = |side: &str| Stacked::Dielectric {
        name: String::new(),
        height: length(format!("{side}HEIGHT")),
        constant: constant(format!("{side}CONST")),
        material: text(format!("{side}MATERIAL")),
        kind: 3,
    };
    let masked = |side: &str| settings.int(&format!("{side}TYPE")) == 3;
    let mut out = Vec::new();
    if masked("TOP") {
        out.push(mask("TOP"));
    }
    let mut layer = i64::from(TOP);
    let mut seen = Vec::new();
    while let Some(number) = u8::try_from(layer).ok().filter(|n| *n > 0 && !seen.contains(n)) {
        seen.push(number);
        let of = format!("LAYER{number}");
        out.push(Stacked::Copper {
            layer: number,
            name: text(format!("{of}NAME")),
            thickness: length(format!("{of}COPTHICK")),
        });
        layer = settings.int(&format!("{of}NEXT"));
        if layer != 0 {
            let Stacked::Dielectric {
                height,
                constant,
                material,
                kind,
                ..
            } = dielectric(&of)
            else {
                continue;
            };
            out.push(Stacked::Dielectric {
                name: String::new(),
                height,
                constant,
                material,
                kind,
            });
        }
    }
    if masked("BOTTOM") {
        out.push(mask("BOTTOM"));
    }
    out
}

impl Board {
    /// The numbers of the copper layers, from the top.
    pub fn copper(&self) -> Vec<u8> {
        let copper = self.stack.iter().filter_map(|s| match s {
            Stacked::Copper { layer, .. } => Some(*layer),
            Stacked::Dielectric { .. } => None,
        });
        copper.collect()
    }

    pub fn net(&self, common: &Common) -> Option<&str> {
        // The figures of a pour carry its number and no net.
        let pour = common
            .polygon
            .and_then(|p| self.polygons.get(p))
            .and_then(|p| p.net);
        self.nets.get(common.net.or(pour)?).map(String::as_str)
    }
}

/// A length in whole units, for what is stated as one.
pub fn units(value: i64) -> Units {
    Units(value)
}
