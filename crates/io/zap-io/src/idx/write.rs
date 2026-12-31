//! The messages we send. Items are numbered in the order they are written, so equal boards give equal files.

use std::fmt::Write as _;

use core::f64::consts::PI;

use zap_base::num::{Nm, Point2, math};
use zap_geom::layers::Side;
use zap_geom::mech::exchange::{Contour, Exchange, Hole, Limit, Part, Ring, Station, Subject, Tag, turn};

/// Our side of the exchange.
const OURS: &str = "ECAD";
const STRATUM: &str = "BOARD_STRATUM";
const BOARD: &str = "board";

/// What the header says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// The project.
    pub name: String,
    /// Of the program that writes.
    pub version: String,
    /// ISO 8601. A fixed date by default, so the same board gives the same file.
    pub timestamp: String,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            name: "board".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            timestamp: "1970-01-01T00:00:00Z".to_owned(),
        }
    }
}

/// The whole board.
pub fn baseline(board: &Exchange, options: &Options) -> String {
    let mut w = Writer {
        is_baseline: true,
        ..Writer::default()
    };
    w.board(board);
    for hole in &board.holes {
        w.hole(hole);
    }
    for limit in &board.limits {
        w.limit(limit);
    }
    for part in &board.parts {
        w.part(part);
    }
    let send =
        "<foundation:ProcessInstruction xsi:type=\"computational:EDMDProcessInstructionSendInformation\"/>";
    w.file(options, send)
}

/// What differs between two boards; `None` if nothing does. What is new or another one is written as it is now, with
/// the number of its version raised.
pub fn changes(before: &Exchange, now: &Exchange, options: &Options) -> Option<String> {
    let mut w = Writer::default();
    let mut changed = String::new();
    let same_outline = match (&before.outline, &now.outline) {
        (Some(a), Some(b)) => a.is_close(b) && before.thickness == now.thickness,
        (a, b) => a.is_none() && b.is_none(),
    };
    if same_outline {
        // The holes name the board they go through.
        w.stratum(now);
    } else {
        let sequence = before.outline_sequence.max(1) + 1;
        let board = Exchange {
            outline_sequence: sequence,
            ..now.clone()
        };
        w.board(&board);
        let tag = Tag {
            names: vec![BOARD.to_owned()],
            sequence,
        };
        changed += &change(&tag, before.outline.is_some().then_some(sequence - 1));
    }

    let same = |a: &Hole, b: &Hole| a.plated == b.plated && ring_is_close(&a.ring, &b.ring);
    let holes = differing((&before.holes, &now.holes), |h| &h.tag, same);
    for (hole, was) in &holes.changed {
        let tag = raised(&hole.tag, *was);
        changed += &change(&tag, *was);
        w.hole(&Hole {
            tag,
            ..(*hole).clone()
        });
    }
    let limits = differing((&before.limits, &now.limits), |l| &l.tag, Limit::is_close);
    for (limit, was) in &limits.changed {
        let tag = raised(&limit.tag, *was);
        changed += &change(&tag, *was);
        w.limit(&Limit {
            tag,
            ..(*limit).clone()
        });
    }
    let same = |a: &Part, b: &Part| {
        let shape = match (&a.outline, &b.outline) {
            (Some(a), Some(b)) => ring_is_close(a, b),
            (a, b) => a == b,
        };
        shape && a.station.is_close(&b.station) && a.height == b.height && a.package == b.package
    };
    let parts = differing((&before.parts, &now.parts), |p| &p.tag, same);
    for (part, was) in &parts.changed {
        let tag = raised(&part.tag, *was);
        changed += &change(&tag, *was);
        w.part(&Part {
            tag,
            ..(*part).clone()
        });
    }
    for tag in [holes.gone, limits.gone, parts.gone].concat() {
        // The board is what they are taken off.
        let _ = writeln!(
            changed,
            "<computational:Change xsi:type=\"computational:EDMDChange\">{}{}</computational:Change>",
            identifier("computational:NewItem", BOARD, before.outline_sequence.max(1)),
            name("computational:DeletedInstanceName", tag.name()),
        );
    }
    if changed.is_empty() {
        return None;
    }
    let send = format!(
        "<foundation:ProcessInstruction xsi:type=\"computational:EDMDProcessInstructionSendChanges\">\n\
         <computational:Actor>DESIGNER</computational:Actor>\n\
         <computational:Changes xsi:type=\"computational:EDMDTransaction\">\n{changed}</computational:Changes>\n\
         </foundation:ProcessInstruction>"
    );
    Some(w.file(options, &send))
}

fn ring_is_close(a: &Ring, b: &Ring) -> bool {
    let contour = |r: &Ring| Contour {
        outer: r.clone(),
        holes: Vec::new(),
    };
    contour(a).is_close(&contour(b))
}

struct Differing<'a, T> {
    /// With the number of the version before, if there was one.
    changed: Vec<(&'a T, Option<u32>)>,
    gone: Vec<Tag>,
}

fn differing<'a, T>(
    (before, now): (&'a [T], &'a [T]),
    tag: impl Fn(&T) -> &Tag,
    same: impl Fn(&T, &T) -> bool,
) -> Differing<'a, T> {
    let was = |n: &T| before.iter().find(|b| tag(b).meets(tag(n)));
    let changed = now.iter().filter_map(|n| match was(n) {
        Some(b) if same(b, n) => None,
        Some(b) => Some((n, Some(tag(b).sequence.max(1)))),
        None => Some((n, None)),
    });
    let gone = before
        .iter()
        .filter(|b| !now.iter().any(|n| tag(n).meets(tag(b))));
    Differing {
        changed: changed.collect(),
        gone: gone.map(|b| tag(b).clone()).collect(),
    }
}

fn raised(tag: &Tag, was: Option<u32>) -> Tag {
    Tag {
        sequence: was.map_or(1, |n| n + 1),
        ..tag.clone()
    }
}

fn change(tag: &Tag, was: Option<u32>) -> String {
    let before = was.map(|n| identifier("computational:PredecessorItem", tag.name(), n));
    format!(
        "<computational:Change xsi:type=\"computational:EDMDChange\">{}{}</computational:Change>\n",
        identifier("computational:NewItem", tag.name(), tag.sequence.max(1)),
        before.unwrap_or_default(),
    )
}

fn identifier(element: &str, number: &str, sequence: u32) -> String {
    format!(
        "<{element} xsi:type=\"foundation:EDMDIdentifier\" IsOriginator=\"true\">\
         <foundation:SystemScope>{OURS}</foundation:SystemScope><foundation:Number>{}</foundation:Number>\
         <foundation:Version>1</foundation:Version><foundation:Revision>0</foundation:Revision>\
         <foundation:Sequence>{sequence}</foundation:Sequence></{element}>",
        escaped(number)
    )
}

fn name(element: &str, text: &str) -> String {
    format!(
        "<{element} xsi:type=\"foundation:EDMDName\" IsOriginator=\"true\">\
         <foundation:SystemScope>{OURS}</foundation:SystemScope><foundation:ObjectName>{}</foundation:ObjectName>\
         </{element}>",
        escaped(text)
    )
}

fn property(key: &str, value: &str) -> String {
    format!(
        "<foundation:UserProperty xsi:type=\"property:EDMDUserSimpleProperty\">{}\
         <property:Value>{}</property:Value></foundation:UserProperty>",
        name("property:Key", key),
        escaped(value)
    )
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            // XML has no way to write the others.
            c if c < ' ' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Millimetres, exact.
fn mm(length: Nm) -> String {
    let n = length.0.unsigned_abs();
    let sign = if length.0 < 0 { "-" } else { "" };
    let text = format!("{sign}{}.{:06}", n / 1_000_000, n % 1_000_000);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn number(x: f64) -> String {
    let text = format!("{x:.9}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// From where to where a shape reaches over the face it stands on; open without a bound.
#[derive(Clone, Copy)]
struct Extent(Option<Nm>, Option<Nm>);

/// An item with one instance.
struct Item<'a> {
    kind: &'a str,
    description: &'a str,
    tag: &'a Tag,
    /// What people call it.
    label: &'a str,
    package: Option<&'a str>,
    part_number: Option<&'a str>,
    /// Of the instance.
    properties: Vec<(&'a str, String)>,
    station: Option<Station>,
    /// The face it stands on.
    on: Option<Side>,
    shape: String,
}

#[derive(Default)]
struct Writer {
    body: String,
    items: usize,
    points: usize,
    curves: usize,
    is_baseline: bool,
}

impl Writer {
    fn point(&mut self, p: Point2) -> String {
        self.points += 1;
        let id = format!("P{}", self.points);
        let _ = writeln!(
            self.body,
            "<foundation:CartesianPoint xsi:type=\"d2:EDMDCartesianPoint\" id=\"{id}\">\
             <d2:X><property:Value>{}</property:Value></d2:X><d2:Y><property:Value>{}</property:Value></d2:Y>\
             </foundation:CartesianPoint>",
            mm(p.x),
            mm(p.y)
        );
        id
    }

    fn curve_id(&mut self) -> String {
        self.curves += 1;
        format!("C{}", self.curves)
    }

    fn polyline(&mut self, points: &[String]) -> String {
        let id = self.curve_id();
        let points: String = points
            .iter()
            .map(|p| format!("<d2:Point>{p}</d2:Point>"))
            .collect();
        let _ = writeln!(
            self.body,
            "<foundation:PolyLine xsi:type=\"d2:EDMDPolyLine\" id=\"{id}\">{points}</foundation:PolyLine>"
        );
        id
    }

    /// The curves of a ring in order.
    fn ring(&mut self, ring: &Ring) -> Vec<String> {
        if let Some((center, d)) = ring.as_circle() {
            let center = self.point(center);
            let id = self.curve_id();
            let _ = writeln!(
                self.body,
                "<foundation:CircleCenter xsi:type=\"d2:EDMDCircleCenter\" id=\"{id}\">\
                 <d2:Center>{center}</d2:Center><d2:Diameter><property:Value>{}</property:Value></d2:Diameter>\
                 </foundation:CircleCenter>",
                mm(d)
            );
            return vec![id];
        }
        let corners: Vec<String> = ring.sides().iter().map(|s| self.point(s.from)).collect();
        let mut out = Vec::new();
        let mut line: Vec<String> = Vec::new();
        for (i, (from, to, arc)) in ring.spans().enumerate() {
            let (a, b) = (&corners[i], &corners[(i + 1) % corners.len()]);
            if line.is_empty() {
                line.push(a.clone());
            }
            let Some(arc) = arc else {
                line.push(b.clone());
                continue;
            };
            if line.len() > 1 {
                out.push(self.polyline(&line));
            }
            line.clear();
            let (_, sweep) = turn(from, to, &arc);
            let id = self.curve_id();
            let _ = writeln!(
                self.body,
                "<foundation:Arc xsi:type=\"d2:EDMDArc\" id=\"{id}\"><d2:StartPoint>{a}</d2:StartPoint>\
                 <d2:EndPoint>{b}</d2:EndPoint><d2:IncludeAngle><property:Value>{}</property:Value>\
                 </d2:IncludeAngle></foundation:Arc>",
                number(sweep * 180.0 / PI)
            );
            out.push(id);
        }
        if line.len() > 1 {
            out.push(self.polyline(&line));
        }
        out
    }

    fn shape(&mut self, ring: &Ring, extent: Extent, inverted: bool) -> String {
        let curves = self.ring(ring);
        let set = self.curve_id();
        let bound = |element: &str, z: Option<Nm>| {
            z.map(|z| {
                format!(
                    "<d2:{element}><property:Value>{}</property:Value></d2:{element}>",
                    mm(z)
                )
            })
            .unwrap_or_default()
        };
        let elements: String = curves
            .iter()
            .map(|c| format!("<d2:DetailedGeometricModelElement>{c}</d2:DetailedGeometricModelElement>"))
            .collect();
        let _ = writeln!(
            self.body,
            "<foundation:CurveSet2d xsi:type=\"d2:EDMDCurveSet2d\" id=\"{set}\">\
             <pdm:ShapeDescriptionType>GeometricModel</pdm:ShapeDescriptionType>{}{}{elements}\
             </foundation:CurveSet2d>",
            bound("LowerBound", extent.0),
            bound("UpperBound", extent.1),
        );
        let _ = writeln!(
            self.body,
            "<foundation:ShapeElement xsi:type=\"pdm:EDMDShapeElement\" id=\"S{set}\">\
             <pdm:ShapeElementType>FeatureShapeElement</pdm:ShapeElementType>\
             <pdm:Inverted>{inverted}</pdm:Inverted><pdm:DefiningShape>{set}</pdm:DefiningShape>\
             </foundation:ShapeElement>"
        );
        format!("S{set}")
    }

    fn contour(&mut self, contour: &Contour, extent: Extent) -> Vec<String> {
        let mut out = vec![self.shape(&contour.outer, extent, false)];
        out.extend(contour.holes.iter().map(|hole| self.shape(hole, extent, true)));
        out
    }

    /// What says of shapes what they are: `<element><ShapeElement/>..rest</element>`.
    fn feature(&mut self, id: &str, element: &str, shapes: &[String], rest: &str) {
        let shapes: String = shapes
            .iter()
            .map(|s| format!("<pdm:ShapeElement>{s}</pdm:ShapeElement>"))
            .collect();
        let _ = writeln!(
            self.body,
            "<foundation:{element} xsi:type=\"pdm:EDMD{element}\" id=\"{id}\">{shapes}{rest}</foundation:{element}>"
        );
    }

    fn stratum(&mut self, board: &Exchange) {
        let extent = Extent(Some(Nm::ZERO), Some(board.thickness));
        let shapes = match &board.outline {
            Some(outline) => self.contour(outline, extent),
            None => return,
        };
        let rest = "<pdm:StratumType>DesignLayerStratum</pdm:StratumType>\
                    <pdm:StratumSurfaceDesignation>PrimarySurface</pdm:StratumSurfaceDesignation>";
        self.feature(STRATUM, "Stratum", &shapes, rest);
    }

    fn board(&mut self, board: &Exchange) {
        if board.outline.is_none() {
            return;
        }
        self.stratum(board);
        self.item(&Item {
            kind: "BOARD_OUTLINE",
            description: "Board",
            tag: &Tag {
                names: vec![BOARD.to_owned()],
                sequence: board.outline_sequence.max(1),
            },
            label: BOARD,
            package: None,
            part_number: None,
            properties: vec![
                ("TYPE", "BOARDOUTLINE".to_owned()),
                ("THICKNESS", mm(board.thickness)),
            ],
            station: None,
            on: None,
            shape: STRATUM.to_owned(),
        });
    }

    fn hole(&mut self, hole: &Hole) {
        // Both bounds at the lower face mean all through.
        let shape = self.shape(&hole.ring, Extent(Some(Nm::ZERO), Some(Nm::ZERO)), false);
        let (kind, made) = match hole.plated {
            true => ("HOLE_PLATED", "PlatedCutout"),
            false => ("HOLE_NON_PLATED", "Cutout"),
        };
        let id = format!("H{shape}");
        let rest = format!(
            "<pdm:InterStratumFeatureType>{made}</pdm:InterStratumFeatureType><pdm:Stratum>{STRATUM}</pdm:Stratum>"
        );
        self.feature(&id, "InterStratumFeature", &[shape], &rest);
        let use_of = if hole.is_mounting { "MTG" } else { "PIN" };
        self.item(&Item {
            kind,
            description: "Hole",
            tag: &hole.tag,
            label: hole.tag.name(),
            package: None,
            part_number: None,
            properties: vec![("HOLE TYPE", use_of.to_owned())],
            station: None,
            on: None,
            shape: id,
        });
    }

    fn limit(&mut self, limit: &Limit) {
        let extent = match (limit.side, limit.height, limit.inside) {
            (_, Some(height), true) => Extent(Some(Nm::ZERO), Some(height)),
            (_, Some(height), false) => Extent(Some(height), None),
            (Some(_), None, _) => Extent(Some(Nm::ZERO), None),
            (None, None, _) => Extent(None, None),
        };
        let shapes = self.contour(&limit.area, extent);
        let (purpose, area) = match limit.of {
            Subject::Copper => ("Route", "ROUTING"),
            Subject::Vias => ("Via", "VIA"),
            Subject::Parts => ("ComponentPlacement", "COMPONENT"),
            Subject::TestPoints => ("TestPoint", "TESTPOINT"),
            Subject::Other => ("Other", "OTHER"),
        };
        let (element, keep) = match limit.inside {
            true => ("KeepIn", "KEEPIN"),
            false => ("KeepOut", "KEEPOUT"),
        };
        let id = format!("K{}", shapes[0]);
        self.feature(
            &id,
            element,
            &shapes,
            &format!("<pdm:Purpose>{purpose}</pdm:Purpose>"),
        );
        self.item(&Item {
            kind: &format!("{keep}_AREA_{area}"),
            description: "Limit",
            tag: &limit.tag,
            label: limit.tag.name(),
            package: None,
            part_number: None,
            properties: Vec::new(),
            station: None,
            on: limit.side,
            shape: id,
        });
    }

    fn part(&mut self, part: &Part) {
        let Some(outline) = &part.outline else { return };
        let shape = self.shape(outline, Extent(Some(Nm::ZERO), Some(part.height)), false);
        let id = format!("A{shape}");
        let rest = "<pdm:AssemblyComponentType>Physical</pdm:AssemblyComponentType>";
        self.feature(&id, "AssemblyComponent", &[shape], rest);
        self.item(&Item {
            kind: "COMPONENT",
            description: "Component",
            tag: &part.tag,
            label: &part.designator,
            package: Some(&part.package),
            part_number: Some(&part.number),
            properties: Vec::new(),
            station: Some(part.station),
            on: Some(part.station.side),
            shape: id,
        });
    }

    fn item(&mut self, item: &Item<'_>) {
        self.items += 1;
        let n = self.items;
        let sequence = item.tag.sequence.max(1);
        let filled = |text: Option<&str>| text.filter(|t| !t.is_empty()).map(str::to_owned);
        let own = filled(item.part_number).map(|n| property("PARTNUM", &n));
        let package = filled(item.package).map(|p| name("pdm:PackageName", &p));
        let _ = writeln!(
            self.body,
            "<foundation:Item xsi:type=\"pdm:EDMDItem\" id=\"G{n}\"><foundation:Name>{}</foundation:Name>\
             <foundation:Description>{} geometry</foundation:Description>{}<pdm:ItemType>single</pdm:ItemType>\
             {}{}<pdm:Shape>{}</pdm:Shape></foundation:Item>",
            escaped(item.label),
            item.description,
            own.unwrap_or_default(),
            identifier("pdm:Identifier", &format!("{}:shape", item.tag.name()), sequence),
            package.unwrap_or_default(),
            item.shape,
        );
        let properties: String = item.properties.iter().map(|(k, v)| property(k, v)).collect();
        let baseline = if self.is_baseline {
            "<pdm:BaseLine><property:Value>true</property:Value></pdm:BaseLine>"
        } else {
            ""
        };
        let on = item.on.map(|side| match side {
            Side::Top => "<pdm:AssembleToName>TOP</pdm:AssembleToName>",
            Side::Bottom => "<pdm:AssembleToName>BOTTOM</pdm:AssembleToName>",
        });
        let _ = writeln!(
            self.body,
            "<foundation:Item xsi:type=\"pdm:EDMDItem\" id=\"I{n}\" GeometryType=\"{}\">\
             <foundation:Name>{}</foundation:Name><foundation:Description>{}</foundation:Description>\
             <pdm:ItemType>assembly</pdm:ItemType>{}\
             <pdm:ItemInstance xsi:type=\"pdm:EDMDItemInstance\"><foundation:Name>{}</foundation:Name>{properties}{}{}\
             <pdm:Item>G{n}</pdm:Item></pdm:ItemInstance>{baseline}{}</foundation:Item>",
            item.kind,
            escaped(item.label),
            item.description,
            identifier("pdm:Identifier", item.tag.name(), sequence),
            escaped(item.label),
            name("pdm:InstanceName", item.tag.name()),
            item.station.map(transformation).unwrap_or_default(),
            on.unwrap_or_default(),
        );
    }

    fn file(self, options: &Options, send: &str) -> String {
        let Options {
            name,
            version,
            timestamp,
        } = options;
        let space = |prefix: &str, name: &str| {
            format!(" xmlns:{prefix}=\"http://www.prostep.org/ecad-mcad/edmd/4.0/{name}\"")
        };
        let spaces: String = [
            ("foundation", "foundation"),
            ("pdm", "pdm"),
            ("d2", "geometry.d2"),
            ("property", "property"),
            ("computational", "computational"),
            ("administration", "administration"),
        ]
        .iter()
        .map(|(prefix, name)| space(prefix, name))
        .collect();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <foundation:EDMDDataSet xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"{spaces}>\n\
             <foundation:Header xsi:type=\"foundation:EDMDHeader\"><foundation:Name>{}</foundation:Name>\
             <foundation:CreatorName>zap</foundation:CreatorName>\
             <foundation:CreatorCompany></foundation:CreatorCompany>\
             <foundation:CreatorSystem>ZapDesigner</foundation:CreatorSystem>\
             <foundation:PostProcessor>zap</foundation:PostProcessor>\
             <foundation:PostProcessorVersion>{}</foundation:PostProcessorVersion>\
             <foundation:System>{OURS}</foundation:System><foundation:Creator>DESIGNER</foundation:Creator>\
             <foundation:CreationDateTime>{}</foundation:CreationDateTime>\
             <foundation:GlobalUnitLength>MM</foundation:GlobalUnitLength></foundation:Header>\n\
             <foundation:Body xsi:type=\"foundation:EDMDDataSetBody\">\n\
             <foundation:System xsi:type=\"foundation:EDMDSystem\" id=\"{OURS}\">\
             <foundation:GlobalName>ZapDesigner</foundation:GlobalName></foundation:System>\n\
             <foundation:UnitLength xsi:type=\"property:EDMDUnitLength\" id=\"MM\">\
             <property:Fundamental>mm</property:Fundamental></foundation:UnitLength>\n\
             <foundation:Person xsi:type=\"administration:EDMDPerson\" id=\"DESIGNER\">\
             <administration:SurName>zap</administration:SurName></foundation:Person>\n\
             {}</foundation:Body>\n{send}\n</foundation:EDMDDataSet>\n",
            escaped(name),
            escaped(version),
            escaped(timestamp),
            self.body,
        )
    }
}

fn transformation(station: Station) -> String {
    // Quarter turns exact, so that they stay so on the way back.
    let (sin, cos) = match station.rot.quarter_turns() {
        Some(0) => (0.0, 1.0),
        Some(1) => (1.0, 0.0),
        Some(2) => (0.0, -1.0),
        Some(3) => (-1.0, 0.0),
        _ => math::sin_cos(station.rot.to_radians_f64()),
    };
    format!(
        "<pdm:Transformation xsi:type=\"pdm:EDMDTransformation\">\
         <pdm:TransformationType>d2</pdm:TransformationType><pdm:xx>{c}</pdm:xx><pdm:xy>{}</pdm:xy>\
         <pdm:yx>{}</pdm:yx><pdm:yy>{c}</pdm:yy><pdm:tx><property:Value>{}</property:Value></pdm:tx>\
         <pdm:ty><property:Value>{}</property:Value></pdm:ty></pdm:Transformation>",
        number(-sin),
        number(sin),
        mm(station.at.x),
        mm(station.at.y),
        c = number(cos),
    )
}
