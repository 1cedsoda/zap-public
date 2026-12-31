//! The reader. It goes from the items down: an item with instances places others, an item of its own has a shape, and
//! what a shape is follows from the object that holds it or from the kind the item states.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use roxmltree::{Document, Node, ParsingOptions};
use zap_base::num::{Angle, Nm, math};
use zap_geom::layers::Side;
use zap_geom::mech::exchange::{Contour, Hole, Limit, Message, Part, Ring, Station, Subject, Tag};
use zap_geom::value::snap;

use super::IdxError;
use super::curves::{Curve, rings};

type Xy = (f64, f64);

const MAX_BYTES: usize = 64 << 20;
const NODES: u32 = 4_000_000;
/// Items inside items and curves inside curves deeper than this.
const DEPTH: usize = 16;
/// More placed things are no board.
const MAX_PLACED: usize = 100_000;

pub fn read(bytes: &[u8]) -> Result<Message, IdxError> {
    let unreadable = |what: String| IdxError::unreadable(what);
    if bytes.len() > MAX_BYTES {
        return Err(unreadable("the file is larger than 64 MB".to_owned()));
    }
    let text = core::str::from_utf8(bytes).map_err(|_| {
        unreadable("the file is not UTF-8; a compressed one (.idz) is unpacked first".to_owned())
    })?;
    let options = ParsingOptions {
        nodes_limit: NODES,
        ..ParsingOptions::default()
    };
    let text = named(text.strip_prefix('\u{feff}').unwrap_or(text));
    let text = text.as_ref();
    let document = Document::parse_with_options(text, options)
        .map_err(|e| unreadable(format!("the file is no sound XML: {e}")))?;
    let root = document.root_element();
    if root.tag_name().name() != "EDMDDataSet" {
        let name: String = root.tag_name().name().chars().take(32).collect();
        return Err(unreadable(format!(
            "this is no IDX file; its first element is `{name}`"
        )));
    }
    let mut reader = Reader::new(root);
    reader.items();
    reader.instructions(root);
    Ok(reader.out)
}

/// An example of the standard calls a name space `3dpart`, which is no name in XML, and does not declare `xsi`.
fn named(text: &str) -> Cow<'_, str> {
    if !text.contains("xmlns:3dpart=") {
        return Cow::Borrowed(text);
    }
    let mut out = text.replace("xmlns:3dpart=", "xmlns:part3d=");
    if !out.contains("xmlns:xsi=") {
        let declared = "xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xmlns:part3d=";
        out = out.replacen("xmlns:part3d=", declared, 1);
    }
    for before in ["<", "</", " "] {
        out = out.replace(&format!("{before}3dpart:"), &format!("{before}part3d:"));
    }
    Cow::Owned(out)
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    children(node, name).next()
}

fn children<'a, 'i, 'n>(
    node: Node<'a, 'i>,
    name: &'n str,
) -> impl Iterator<Item = Node<'a, 'i>> + use<'a, 'i, 'n> {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

fn text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let text = child(node, name)?.text()?.trim();
    (!text.is_empty()).then_some(text)
}

/// The `ObjectName` of a name.
fn object_name<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    text(child(node, name)?, "ObjectName")
}

fn is_true(node: Node<'_, '_>) -> bool {
    matches!(node.text().map(str::trim), Some("true" | "1"))
}

/// The values of the user properties by key, in capitals.
fn properties(node: Node<'_, '_>) -> BTreeMap<String, String> {
    let of = |p: Node<'_, '_>| {
        Some((
            object_name(p, "Key")?.to_uppercase(),
            text(p, "Value")?.to_owned(),
        ))
    };
    children(node, "UserProperty").filter_map(of).collect()
}

/// `(x, y) -> (xx x + xy y + tx, yx x + yy y + ty)`.
#[derive(Clone, Copy)]
struct Place {
    m: [f64; 4],
    t: Xy,
    /// The instance is upside down: a rotation in space says so.
    is_turned_over: bool,
}

impl Place {
    const HERE: Place = Place {
        m: [1.0, 0.0, 0.0, 1.0],
        t: (0.0, 0.0),
        is_turned_over: false,
    };

    fn at(&self, p: Xy) -> Xy {
        let [xx, xy, yx, yy] = self.m;
        (xx * p.0 + xy * p.1 + self.t.0, yx * p.0 + yy * p.1 + self.t.1)
    }

    fn then(&self, outer: &Place) -> Place {
        let [a, b, c, d] = self.m;
        let [p, q, r, s] = outer.m;
        Place {
            m: [p * a + q * c, p * b + q * d, r * a + s * c, r * b + s * d],
            t: outer.at(self.t),
            is_turned_over: self.is_turned_over != outer.is_turned_over,
        }
    }

    fn flips(&self) -> bool {
        self.m[0] * self.m[3] - self.m[1] * self.m[2] < 0.0
    }
}

/// What a shape is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Board,
    Hole { plated: bool },
    Part,
    Limit { inside: bool, of: Subject },
}

/// Curves with the heights between which they stand.
#[derive(Clone)]
struct Solid {
    curves: Vec<Curve>,
    inverted: bool,
    lower: Option<Nm>,
    upper: Option<Nm>,
}

struct Reader<'a, 'i> {
    ids: BTreeMap<&'a str, Node<'a, 'i>>,
    /// The nanometres of a number without a unit.
    unit: f64,
    out: Message,
    /// Kinds of things the file has and we do not read, once each.
    left_out: BTreeSet<String>,
    placed: usize,
}

/// An item on its way down to its shape.
struct Placed<'a> {
    names: Vec<&'a str>,
    label: Option<&'a str>,
    sequence: u32,
    kind: Option<&'a str>,
    on: Option<Side>,
    place: Place,
    properties: BTreeMap<String, String>,
}

impl<'a, 'i> Reader<'a, 'i> {
    fn new(root: Node<'a, 'i>) -> Reader<'a, 'i> {
        let with_id = |n: Node<'a, 'i>| Some((n.attribute("id")?, n));
        let mut reader = Reader {
            ids: root.descendants().filter_map(with_id).collect(),
            unit: 1e6,
            out: Message::default(),
            left_out: BTreeSet::new(),
            placed: 0,
        };
        let header = child(root, "Header");
        if let Some(unit) = header.and_then(|h| text(h, "GlobalUnitLength")) {
            match reader.unit_of(unit) {
                Some(nm) => reader.unit = nm,
                None => {
                    let note = format!("the unit `{unit}` is unknown; its numbers are taken for millimetres");
                    reader.out.notes.push(note);
                }
            }
        }
        reader
    }

    /// The nanometres of a unit by its id. Tools also write its name there.
    fn unit_of(&self, id: &str) -> Option<f64> {
        let node = self.ids.get(id);
        let name = node.and_then(|n| text(*n, "Fundamental").or_else(|| text(*n, "Unit")));
        Some(match name.unwrap_or(id).to_lowercase().as_str() {
            "mm" | "millimetre" | "millimeter" | "unit_mm" => 1e6,
            "cm" | "centimetre" => 1e7,
            "m" | "metre" => 1e9,
            "micrometre" | "um" | "unit_um" => 1e3,
            "in" | "inch" => 25.4e6,
            "mil" | "unit_thou" => 25.4e3,
            "microinch" => 25.4,
            "ft" => 304.8e6,
            _ => return None,
        })
    }

    /// The nanometres of a length property.
    fn length(&self, node: Node<'_, '_>) -> Option<f64> {
        let value: f64 = text(node, "Value")?.parse().ok()?;
        let unit = text(node, "Unit").and_then(|u| self.unit_of(u));
        let nm = value * unit.unwrap_or(self.unit);
        nm.is_finite().then_some(nm)
    }

    fn whole(&self, node: Node<'_, '_>) -> Option<Nm> {
        Some(snap(self.length(node)?, 0.0).ok()?.x)
    }

    fn point(&self, id: &str) -> Option<Xy> {
        let node = self.ids.get(id)?;
        Some((self.length(child(*node, "X")?)?, self.length(child(*node, "Y")?)?))
    }

    // ---- shapes -----------------------------------------------------------------------------------------------------

    fn curves(&mut self, id: &str, depth: usize, out: &mut Vec<Curve>) {
        let Some(node) = self.ids.get(id).copied().filter(|_| depth < DEPTH) else {
            self.left_out.insert(format!("the curve `{id}`"));
            return;
        };
        let name = node.tag_name().name();
        let end = |of: &str| self.point(text(node, of)?);
        let read = match name {
            "PolyLine" => {
                let ids = children(node, "Point").filter_map(|p| p.text());
                let points: Option<Vec<Xy>> = ids.map(|p| self.point(p.trim())).collect();
                points.map(|p| Curve::polyline(&p))
            }
            "Arc" => {
                let angle = child(node, "IncludeAngle").and_then(|a| text(a, "Value")?.parse().ok());
                match (end("StartPoint"), end("EndPoint"), angle) {
                    (Some(from), Some(to), Some(angle)) => Some(Curve::arc(from, to, angle)),
                    _ => None,
                }
            }
            "CircleCenter" => {
                let d = child(node, "Diameter").and_then(|d| self.length(d));
                end("Center").zip(d).map(|(center, d)| Curve::Circle {
                    center,
                    radius: d / 2.0,
                })
            }
            "Circle3Point" => match (end("P1"), end("P2"), end("P3")) {
                (Some(p), Some(q), Some(r)) => Curve::through(p, q, r),
                _ => None,
            },
            "Ellipse" => {
                let half = |of: &str| self.length(child(node, of)?);
                match (end("Center"), half("SemiMajor"), half("SemiMinor")) {
                    (Some(center), Some(a), Some(b)) => Some(Curve::ellipse(center, a, b)),
                    _ => None,
                }
            }
            "CompositeCurve" => {
                let parts: Vec<&str> = children(node, "Curve").filter_map(|c| c.text()).collect();
                for part in parts {
                    self.curves(part.trim(), depth + 1, out);
                }
                return;
            }
            _ => None,
        };
        match read {
            Some(curve) => out.push(curve),
            None => {
                self.left_out.insert(format!("a curve of the kind `{name}`"));
            }
        }
    }

    /// The solids of a shape and what the objects on the way to them say it is.
    fn solids(&mut self, id: &str, depth: usize, out: &mut Vec<Solid>) -> Option<Kind> {
        let node = self.ids.get(id).copied().filter(|_| depth < DEPTH)?;
        let name = node.tag_name().name();
        if name == "CurveSet2d" {
            let mut curves = Vec::new();
            for element in children(node, "DetailedGeometricModelElement") {
                self.curves(element.text().unwrap_or_default().trim(), 0, &mut curves);
            }
            let bound = |of: &str| child(node, of).and_then(|b| self.whole(b));
            out.push(Solid {
                curves,
                inverted: false,
                lower: bound("LowerBound"),
                upper: bound("UpperBound"),
            });
            return None;
        }
        if name == "ShapeElement" {
            let first = out.len();
            let shape = text(node, "DefiningShape")?;
            let kind = self.solids(shape, depth + 1, out);
            if child(node, "Inverted").is_some_and(is_true) {
                out[first..].iter_mut().for_each(|s| s.inverted = !s.inverted);
            }
            return kind;
        }
        let elements: Vec<&str> = children(node, "ShapeElement").filter_map(|s| s.text()).collect();
        for element in elements {
            self.solids(element.trim(), depth + 1, out);
        }
        match name {
            // The other strata are layers of the board: copper, mask, silkscreen.
            "Stratum" => {
                let is_board = text(node, "StratumType").is_none_or(|t| t == "DesignLayerStratum");
                is_board.then_some(Kind::Board)
            }
            "InterStratumFeature" => match text(node, "InterStratumFeatureType")? {
                "PlatedCutout" | "PlatedMilledCutout" => Some(Kind::Hole { plated: true }),
                "Cutout" | "MilledCutout" => Some(Kind::Hole { plated: false }),
                _ => None,
            },
            "AssemblyComponent" => Some(Kind::Part),
            "KeepOut" | "KeepIn" => Some(Kind::Limit {
                inside: name == "KeepIn",
                of: match text(node, "Purpose")? {
                    "Route" => Subject::Copper,
                    "Via" => Subject::Vias,
                    "ComponentPlacement" => Subject::Parts,
                    "TestPoint" => Subject::TestPoints,
                    _ => Subject::Other,
                },
            }),
            _ => None,
        }
    }

    // ---- items ------------------------------------------------------------------------------------------------------

    fn items(&mut self) {
        let items: Vec<Node<'a, 'i>> = self
            .ids
            .values()
            .copied()
            .filter(|n| n.tag_name().name() == "Item" && n.children().any(|c| c.is_element()))
            .collect();
        let instances = |item: &Node<'a, 'i>| children(*item, "ItemInstance").collect::<Vec<_>>();
        let used: BTreeSet<&str> = items
            .iter()
            .flat_map(instances)
            .filter_map(|i| text(i, "Item"))
            .collect();
        // In the order of the file, not of the ids.
        let mut roots: Vec<_> = items
            .into_iter()
            .filter(|item| !item.attribute("id").is_some_and(|id| used.contains(id)))
            .collect();
        roots.sort_by_key(|item| item.range().start);
        for item in roots {
            self.assembly(item, &Place::HERE, None, 0);
        }
        let left_out = std::mem::take(&mut self.left_out);
        let notes = left_out.iter().map(|what| format!("{what} is left out"));
        self.out.notes.extend(notes);
    }

    fn assembly(&mut self, item: Node<'a, 'i>, place: &Place, kind: Option<&'a str>, depth: usize) {
        self.placed += 1;
        if depth >= DEPTH || self.placed > MAX_PLACED {
            self.left_out
                .insert("an item inside of too many others".to_owned());
            return;
        }
        let kind = item
            .attribute("GeometryType")
            .or_else(|| item.attribute("geometryType"))
            .or(kind);
        let number = child(item, "Identifier").and_then(|i| text(i, "Number"));
        self.answered(item, number);
        let instances: Vec<Node<'a, 'i>> = children(item, "ItemInstance").collect();
        if instances.is_empty() && text(item, "ItemType") != Some("assembly") && depth > 0 {
            return;
        }
        let is_single = instances.len() == 1;
        for instance in instances {
            let Some(target) = text(instance, "Item").and_then(|id| self.ids.get(id).copied()) else {
                continue;
            };
            let own = child(instance, "Transformation").map_or(Place::HERE, |t| self.transformation(t));
            let place = own.then(place);
            if child(target, "ItemInstance").is_some() {
                self.assembly(target, &place, kind, depth + 1);
                continue;
            }
            let label = text(instance, "Name");
            // The number is that of the item, which may place several.
            let mut names: Vec<&str> = [
                object_name(instance, "InstanceName"),
                number.filter(|_| is_single),
                label,
            ]
            .into_iter()
            .flatten()
            .collect();
            let mut seen = BTreeSet::new();
            names.retain(|n| seen.insert(*n));
            let on = text(item, "AssembleToName").and_then(|name| {
                let name = name.to_uppercase();
                let is = |side: &str| name.starts_with(side);
                (is("TOP") || is("BOTTOM")).then(|| if is("TOP") { Side::Top } else { Side::Bottom })
            });
            let sequence = child(item, "Identifier").and_then(|i| text(i, "Sequence")?.parse().ok());
            self.feature(
                target,
                Placed {
                    names,
                    label,
                    sequence: sequence.unwrap_or(1),
                    kind,
                    on,
                    place,
                    properties: properties(instance),
                },
            );
        }
    }

    /// Notes what the other side says to a change of ours.
    fn answered(&mut self, item: Node<'a, 'i>, number: Option<&str>) {
        let Some(accept) = child(item, "Accept").and_then(|a| child(a, "Value")) else {
            return;
        };
        if !is_true(accept) {
            let name = number.unwrap_or("an item");
            self.out
                .notes
                .push(format!("the other side rejects the change of `{name}`"));
        }
    }

    fn transformation(&self, node: Node<'_, '_>) -> Place {
        let number = |of: &str| text(node, of).and_then(|t| t.parse::<f64>().ok());
        let length = |of: &str| child(node, of).and_then(|t| self.length(t));
        let or = |of: &str, or: f64| number(of).filter(|n| n.is_finite()).unwrap_or(or);
        Place {
            m: [or("xx", 1.0), or("xy", 0.0), or("yx", 0.0), or("yy", 1.0)],
            t: (length("tx").unwrap_or(0.0), length("ty").unwrap_or(0.0)),
            is_turned_over: number("zz").is_some_and(|zz| zz < 0.0),
        }
    }

    fn feature(&mut self, item: Node<'a, 'i>, placed: Placed<'a>) {
        let Some(shape) = text(item, "Shape") else {
            return;
        };
        let mut solids = Vec::new();
        let found = self.solids(shape, 0, &mut solids);
        let stated = item
            .attribute("GeometryType")
            .or_else(|| item.attribute("geometryType"))
            .or(placed.kind);
        let kind = match stated {
            Some(name) => self.stated(name).or(found.filter(|_| !name.starts_with("LAYER"))),
            None => found,
        };
        let tag = Tag {
            names: placed.names.iter().map(|n| (*n).to_owned()).collect(),
            sequence: placed.sequence,
        };
        match kind {
            Some(Kind::Board) => self.board(solids, &placed),
            Some(Kind::Hole { plated }) => {
                for ring in self.placed_rings(&solids, &placed.place, tag.name()) {
                    self.out.board.holes.push(Hole {
                        tag: tag.clone(),
                        ring,
                        plated,
                        part: None,
                        is_mounting: placed.properties.get("HOLE TYPE").is_some_and(|t| t == "MTG"),
                    });
                }
            }
            Some(Kind::Part) => self.part(item, &solids, tag, &placed),
            Some(Kind::Limit { inside, of }) => {
                let bounds = solids.first().map(|s| (s.lower, s.upper));
                let contour = self.contour(&solids, &placed.place, tag.name());
                let Some((area, (lower, upper))) = contour.zip(bounds) else {
                    return;
                };
                let above = |z: &Nm| *z > Nm::ZERO;
                self.out.board.limits.push(Limit {
                    tag,
                    inside,
                    of,
                    side: placed.on,
                    area,
                    height: if inside {
                        upper.filter(above)
                    } else {
                        lower.filter(above)
                    },
                });
            }
            None => {
                self.left_out.insert(match stated {
                    Some(kind) => format!("an item of the kind `{kind}`"),
                    None => "a shape that does not say what it is".to_owned(),
                });
            }
        }
    }

    fn stated(&self, name: &str) -> Option<Kind> {
        let limit = |inside: bool, of: &str| Kind::Limit {
            inside,
            of: match of {
                // The guidelines write one name, the schema the other.
                "ROUTING" | "ROUTE" => Subject::Copper,
                "VIA" => Subject::Vias,
                "COMPONENT" => Subject::Parts,
                "TESTPOINT" => Subject::TestPoints,
                _ => Subject::Other,
            },
        };
        if let Some(of) = name.strip_prefix("KEEPOUT_AREA_") {
            return Some(limit(false, of));
        }
        if let Some(of) = name.strip_prefix("KEEPIN_AREA_") {
            return Some(limit(true, of));
        }
        match name {
            "BOARD_OUTLINE" => Some(Kind::Board),
            "HOLE_PLATED" | "HOLE_PLATED_MILLED" => Some(Kind::Hole { plated: true }),
            "HOLE_NON_PLATED" | "HOLE_NONPLATED_MILLED" => Some(Kind::Hole { plated: false }),
            "COMPONENT" | "COMPONENT_MECHANICAL" => Some(Kind::Part),
            _ => None,
        }
    }

    /// The rings of solids where the instance stands.
    fn placed_rings(&mut self, solids: &[Solid], place: &Place, name: &str) -> Vec<Ring> {
        let flips = place.flips();
        let at = |p: Xy| place.at(p);
        let mut out = Vec::new();
        for solid in solids {
            let curves: Vec<Curve> = solid.curves.iter().map(|c| c.clone().map(&at, flips)).collect();
            let (rings, open) = rings(&curves);
            if open {
                let note = format!("an outline of `{name}` is not closed; it is left out");
                self.out.notes.push(note);
            }
            out.extend(rings);
        }
        out
    }

    fn contour(&mut self, solids: &[Solid], place: &Place, name: &str) -> Option<Contour> {
        let (cut, solid): (Vec<Solid>, Vec<Solid>) = solids.iter().cloned().partition(|s| s.inverted);
        let mut outer = self.placed_rings(&solid, place, name).into_iter();
        let first = outer.next()?;
        // A ring inside the first is a hole even where the file does not say so, unless it is one beside it.
        let shape = Contour {
            outer: first.clone(),
            holes: Vec::new(),
        };
        let within = shape.shape().ok();
        let mut holes = self.placed_rings(&cut, place, name);
        for ring in outer {
            let inside = ring.sides().first().zip(within.as_ref());
            if inside.is_some_and(|(s, w)| w.contains(s.from)) {
                holes.push(ring);
            } else {
                let note = format!("`{name}` has several areas; only the first is read");
                self.out.notes.push(note);
            }
        }
        Some(Contour { outer: first, holes })
    }

    fn board(&mut self, solids: Vec<Solid>, placed: &Placed<'a>) {
        if self.out.board.outline.is_some() {
            let note = "the file has several boards or layers of one; the first is read".to_owned();
            if !self.out.notes.contains(&note) {
                self.out.notes.push(note);
            }
            return;
        }
        let stated = placed
            .properties
            .get("THICKNESS")
            .and_then(|t| t.parse::<f64>().ok());
        let stated = stated.and_then(|t| snap(t * self.unit, 0.0).ok()).map(|p| p.x);
        let between = solids
            .iter()
            .find(|s| !s.inverted)
            .and_then(|s| s.upper?.checked_sub(s.lower.unwrap_or(Nm::ZERO)));
        let thickness = between.filter(|t| *t > Nm::ZERO).or(stated);
        self.out.board.outline = self.contour(&solids, &placed.place, "board");
        self.out.board.thickness = thickness.unwrap_or(Nm::ZERO);
        self.out.board.outline_sequence = placed.sequence;
    }

    fn part(&mut self, item: Node<'a, 'i>, solids: &[Solid], tag: Tag, placed: &Placed<'a>) {
        let place = &placed.place;
        let is_mirrored = place.flips();
        let is_below = is_mirrored || place.is_turned_over || placed.on == Some(Side::Bottom);
        // Mirrored across its own y axis, the first column is the other way round.
        let [_, xy, _, yy] = place.m;
        let rot = Angle::from_radians_f64(math::atan2(-xy, yy)).map(tenth);
        let Some((at, rot)) = snap(place.t.0, place.t.1).ok().zip(rot) else {
            return;
        };
        let height = solids.iter().filter_map(|s| s.upper).max();
        let outline = self
            .placed_rings(solids, &Place::HERE, tag.name())
            .into_iter()
            .next();
        let own = properties(item);
        let number = ["PARTNUM", "PART_NUMBER", "PARTNUMBER"]
            .iter()
            .find_map(|k| own.get(*k));
        self.out.board.parts.push(Part {
            designator: placed.label.unwrap_or(tag.name()).to_owned(),
            tag,
            package: object_name(item, "PackageName").unwrap_or_default().to_owned(),
            number: number.cloned().unwrap_or_default(),
            station: Station {
                at,
                rot,
                side: if is_below { Side::Bottom } else { Side::Top },
            },
            outline,
            height: height.unwrap_or(Nm::ZERO),
        });
    }

    fn instructions(&mut self, root: Node<'a, 'i>) {
        const TYPE: &str = "type";
        for instruction in children(root, "ProcessInstruction") {
            let is_change = instruction
                .attributes()
                .filter(|a| a.name() == TYPE)
                .any(|a| a.value().ends_with("SendChanges"));
            self.out.is_change |= is_change || child(instruction, "Changes").is_some();
            let deleted = instruction
                .descendants()
                .filter(|n| n.tag_name().name() == "DeletedInstanceName")
                .filter_map(|n| text(n, "ObjectName"));
            self.out.deleted.extend(deleted.map(str::to_owned));
        }
    }
}

/// Matrices have six to nine digits, so an angle is known to about a hundred thousandth of a degree.
fn tenth(angle: Angle) -> Angle {
    const STEP: i64 = 100;
    let turned = angle.normalized().0;
    let near = (turned + STEP / 2) / STEP * STEP;
    Angle(near).normalized()
}
