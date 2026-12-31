//! EasyEDA Standard Edition documents: one JSON file per symbol unit and per footprint, in the format
//! EasyEDA describes at docs.easyeda.com (`docs/parts/16-targets.typ`). Shapes are strings of `~`-separated fields.
//! Coordinates count 10 mil and y points down, around an origin inside a large canvas.

use crate::library::Library;
use crate::{
    Capabilities, Evidence, Fidelity, File, Method, PartBundle, Profile, Target, common_losses,
    plain_pin_losses, safe_name,
};
use serde_json::{Map, Value, json};
use zs_ir::geom::{self, Bounds, Vertex};
use zs_ir::*;

const EDITOR: &str = "6.5.0";
const MM: f64 = 1.0 / 0.254;
/// A symbol grid unit of the IR is 50 mil.
const GRID: f64 = 5.0;
const SYMBOL_ORIGIN: Pt = Pt { x: 400.0, y: 300.0 };
const BOARD_ORIGIN: Pt = Pt { x: 4000.0, y: 3000.0 };
const BODY: &str = "#880000";
const LABEL: &str = "#0000FF";
const MULTI: u32 = 11;

const LAYERS: [(u32, &str, &str); 12] = [
    (1, "TopLayer", "#FF0000"),
    (2, "BottomLayer", "#0000FF"),
    (3, "TopSilkLayer", "#FFCC00"),
    (4, "BottomSilkLayer", "#66CC33"),
    (5, "TopPasteMaskLayer", "#808080"),
    (6, "BottomPasteMaskLayer", "#800000"),
    (7, "TopSolderMaskLayer", "#800080"),
    (8, "BottomSolderMaskLayer", "#AA00FF"),
    (9, "Ratlines", "#6464FF"),
    (10, "BoardOutLine", "#FF00FF"),
    (MULTI, "Multi-Layer", "#C0C0C0"),
    (12, "Document", "#FFFFFF"),
];

fn layer(l: Layer) -> Option<u32> {
    let bottom = u32::from(l.side == Side::Bottom);
    Some(match l.role {
        Role::Copper => 1 + bottom,
        Role::Silkscreen => 3 + bottom,
        Role::Paste => 5 + bottom,
        Role::Mask => 7 + bottom,
        Role::Fabrication | Role::Assembly => 12,
        Role::Courtyard | Role::Keepout => return None,
    })
}

fn role(number: u32) -> Option<Layer> {
    let role = match number {
        1 | 2 => Role::Copper,
        3 | 4 => Role::Silkscreen,
        5 | 6 => Role::Paste,
        7 | 8 => Role::Mask,
        12 => return Some(Layer::top(Role::Fabrication)),
        _ => return None,
    };
    let side = if number % 2 == 1 { Side::Top } else { Side::Bottom };
    Some(Layer { role, side })
}

fn num(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// The separators cannot be escaped, so text must not contain them.
fn text(s: &str) -> String {
    s.replace("~{", "/")
        .chars()
        .filter(|c| !c.is_control() && *c != '}')
        .map(|c| if "~^`".contains(c) { '-' } else { c })
        .collect::<String>()
        .replace("#@$", "-")
}

/// Shapes with running ids, and the mapping from IR coordinates to the canvas.
struct Sheet {
    origin: Pt,
    scale: f64,
    shapes: Vec<String>,
    next: u32,
}

impl Sheet {
    fn new(origin: Pt, scale: f64) -> Sheet {
        Sheet {
            origin,
            scale,
            shapes: vec![],
            next: 0,
        }
    }
    fn id(&mut self) -> String {
        self.next += 1;
        format!("gge{}", self.next)
    }
    fn at(&self, p: Pt) -> Pt {
        Pt::new(self.origin.x + p.x * self.scale, self.origin.y - p.y * self.scale)
    }
    fn points(&self, points: &[Pt]) -> String {
        points
            .iter()
            .map(|p| {
                let q = self.at(*p);
                format!("{} {}", num(q.x), num(q.y))
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn width(&self, w: f64) -> String {
        num(if w > 0.0 { w * self.scale } else { 1.0 })
    }
    /// SVG path data. Turning y down turns counter-clockwise into sweep flag 0.
    fn path(&self, outline: &[Vertex], close: bool) -> String {
        let mut d = String::new();
        let n = outline.len();
        for (i, v) in outline.iter().enumerate() {
            let p = self.at(v.at);
            if i == 0 {
                d += &format!("M {} {}", num(p.x), num(p.y));
            }
            if i + 1 == n && !close {
                break;
            }
            let next = outline[(i + 1) % n].at;
            let q = self.at(next);
            if v.curve == 0.0 {
                if i + 1 < n {
                    d += &format!(" L {} {}", num(q.x), num(q.y));
                }
                continue;
            }
            let r = geom::circle_through(v.at, geom::arc_mid(v.at, next, v.curve), next)
                .map_or(0.0, |(_, r)| r * self.scale);
            d += &format!(
                " A {r} {r} 0 {} {} {} {}",
                u8::from(v.curve.abs() > 180.0),
                u8::from(v.curve < 0.0),
                num(q.x),
                num(q.y),
                r = num(r),
            );
        }
        if close {
            d += " Z";
        }
        d
    }
    fn push(&mut self, fields: &[&str]) {
        self.shapes.push(fields.join("~"));
    }
}

fn symbol_graphic(sheet: &mut Sheet, g: &Graphic) {
    let id = sheet.id();
    let w = sheet.width(g.width());
    match g {
        Graphic::Rect { a, b, .. } => {
            let (a, b) = (sheet.at(*a), sheet.at(*b));
            sheet.push(&[
                "R",
                &num(a.x.min(b.x)),
                &num(a.y.min(b.y)),
                "",
                "",
                &num((a.x - b.x).abs()),
                &num((a.y - b.y).abs()),
                BODY,
                &w,
                "0",
                "none",
                &id,
                "0",
            ]);
        }
        Graphic::Circle { center, radius, .. } => {
            let c = sheet.at(*center);
            let r = num(radius * sheet.scale);
            sheet.push(&["E", &num(c.x), &num(c.y), &r, &r, BODY, &w, "0", "none", &id, "0"]);
        }
        Graphic::Arc { start, mid, end, .. } => {
            let curve = geom::arc_curve(*start, *mid, *end);
            let d = sheet.path(&[Vertex { at: *start, curve }, Vertex::line(*end)], false);
            sheet.push(&["A", &d, "", BODY, &w, "0", "none", &id, "0"]);
        }
        Graphic::Line { a, b, .. } => {
            let p = sheet.points(&[*a, *b]);
            sheet.push(&["PL", &p, BODY, &w, "0", "none", &id, "0"]);
        }
        Graphic::Poly { points, .. } => {
            let p = sheet.points(points);
            sheet.push(&["PL", &p, BODY, &w, "0", "none", &id, "0"]);
        }
        Graphic::Text { at, text: t, size } => {
            let p = sheet.at(*at);
            // 9 pt text is about as high as one 100 mil grid step.
            let size = format!("{}pt", num(size * sheet.scale * 0.9));
            sheet.push(&[
                "T",
                "L",
                &num(p.x),
                &num(p.y),
                "0",
                BODY,
                "",
                &size,
                "",
                "",
                "",
                "comment",
                &text(t),
                "1",
                "middle",
                &id,
                "0",
            ]);
        }
    }
}

/// EasyEDA's rotation is that of a pin on the right side of the body, drawn from its tip to the left.
fn pin_rotation(d: Direction) -> &'static str {
    match d {
        Direction::Left => "0",
        Direction::Down => "90",
        Direction::Right => "180",
        Direction::Up => "270",
    }
}

fn symbol_pin(sheet: &mut Sheet, p: &Pin, labels: bool) {
    let id = sheet.id();
    let at = sheet.at(p.at);
    // Screen directions, y down.
    let (dx, dy) = match p.direction {
        Direction::Left => (-1.0, 0.0),
        Direction::Right => (1.0, 0.0),
        Direction::Up => (0.0, -1.0),
        Direction::Down => (0.0, 1.0),
    };
    let len = p.length * sheet.scale;
    let step = if dx != 0.0 {
        format!("h {}", num(dx * len))
    } else {
        format!("v {}", num(dy * len))
    };
    let end = Pt::new(at.x + dx * len, at.y + dy * len);
    let electric = match p.pin_type {
        PinType::Input => "1",
        PinType::Output | PinType::TriState => "2",
        PinType::Bidirectional => "3",
        PinType::PowerIn | PinType::PowerOut => "4",
        _ => "0",
    };
    let (x, y) = (num(at.x), num(at.y));
    let number = text(&p.number);
    let (turn, inward, outward) = match p.direction {
        Direction::Left => ("0", "end", "start"),
        Direction::Right => ("0", "start", "end"),
        Direction::Up => ("270", "start", "end"),
        Direction::Down => ("270", "end", "start"),
    };
    let label = |shown: bool, along: f64, t: &str, anchor: &str| {
        // Names sit in line with the pin, numbers a little beside it.
        let side = if along > 0.0 { (3.0, 3.0) } else { (-1.0, -1.0) };
        let (lx, ly) = (
            end.x + dx * along + if dx == 0.0 { side.0 } else { 0.0 },
            end.y + dy * along + if dx == 0.0 { 0.0 } else { side.1 },
        );
        let shown = u8::from(shown);
        format!("{shown}~{}~{}~{turn}~{t}~{anchor}~~~{LABEL}", num(lx), num(ly))
    };
    let named = labels && !matches!(p.name.as_str(), "" | "~");
    let name = if matches!(p.name.as_str(), "" | "~") {
        number.clone()
    } else {
        text(&p.name)
    };
    let shape = [
        format!(
            "P~show~{electric}~{number}~{x}~{y}~{}~{id}~0",
            pin_rotation(p.direction)
        ),
        format!("{x}~{y}"),
        format!("M {x} {y} {step}~{BODY}"),
        label(named, 3.7, &name, inward),
        label(labels, -0.5, &number, outward),
        format!("0~{}~{}", num(end.x + dx * 3.0), num(end.y + dy * 3.0)),
        "0~".into(),
    ];
    sheet.shapes.push(shape.join("^^"));
}

fn head(kind: &str, title: &str, about: &str, origin: Pt, para: Map<String, Value>) -> Value {
    json!({
        "docType": kind,
        "editorVersion": EDITOR,
        "title": title,
        "description": about,
        "x": num(origin.x),
        "y": num(origin.y),
        "c_para": para,
        "hasIdFlag": true,
        "newgId": true,
        "importFlag": 0,
        "transformList": "",
    })
}

fn bbox(sheet: &Sheet, b: Bounds) -> Value {
    if b.is_empty() {
        return json!({ "x": sheet.origin.x, "y": sheet.origin.y, "width": 0, "height": 0 });
    }
    let a = sheet.at(Pt::new(b.lo.x, b.hi.y));
    let r = |v: f64| (v * 1e4).round() / 1e4;
    json!({
        "x": r(a.x),
        "y": r(a.y),
        "width": r(b.width() * sheet.scale),
        "height": r(b.height() * sheet.scale),
    })
}

/// One unit of a symbol as a symbol document.
pub fn write_symbol(
    name: &str,
    part: &PartBundle,
    sym: &Symbol,
    unit: usize,
    footprint: Option<&str>,
    profile: &Profile,
) -> String {
    let mut sheet = Sheet::new(SYMBOL_ORIGIN, GRID);
    let u = &sym.units[unit];
    let labels = sym.pins().count() > 2;
    let mut b = Bounds::EMPTY;
    for g in &u.body {
        symbol_graphic(&mut sheet, g);
        b = b.union(g.bounds());
    }
    for p in &u.pins {
        symbol_pin(&mut sheet, p, labels);
        b.add(p.at);
    }
    let mut para = Map::new();
    let suffix = if sym.units.len() > 1 {
        format!(".{}", unit + 1)
    } else {
        String::new()
    };
    para.insert("pre".into(), format!("{}?{suffix}", part.prefix()).into());
    para.insert("name".into(), text(name).into());
    if let Some(f) = footprint {
        para.insert("package".into(), f.into());
    }
    para.insert("Contributor".into(), "ZapSourcing".into());
    for (field, value) in part.fields(profile) {
        // The names EasyEDA's own parts and its order export use.
        let (field, extra) = match field.as_str() {
            "MPN" => ("Manufacturer Part".to_owned(), None),
            "Datasheet" => ("link".to_owned(), None),
            f if f == profile.lcsc_field => ("Supplier Part".to_owned(), Some("LCSC")),
            f => (f.to_owned(), None),
        };
        para.insert(field, value.into());
        if let Some(s) = extra {
            para.insert("Supplier".into(), s.into());
        }
    }
    let about = if part.record.description.is_empty() {
        &sym.description
    } else {
        &part.record.description
    };
    let doc = json!({
        "head": head("2", &format!("{name}{suffix}"), about, SYMBOL_ORIGIN, para),
        "canvas": format!(
            "CA~1000~1000~#FFFFFF~yes~#CCCCCC~10~1000~1000~line~10~pixel~5~{}~{}",
            SYMBOL_ORIGIN.x, SYMBOL_ORIGIN.y
        ),
        "shape": sheet.shapes,
        "BBox": bbox(&sheet, b),
        "colors": {},
    });
    serde_json::to_string_pretty(&doc).expect("document serializes") + "\n"
}

fn board_pad(sheet: &mut Sheet, p: &Pad) {
    let id = sheet.id();
    let c = sheet.at(p.at);
    let custom = matches!(p.shape, PadShape::Trapezoid { .. } | PadShape::Polygon { .. });
    let (shape, size) = match p.shape {
        PadShape::Circle => {
            let d = p.size.x.min(p.size.y);
            ("ELLIPSE", Pt::new(d, d))
        }
        PadShape::Oval => ("OVAL", p.size),
        PadShape::Rect | PadShape::RoundRect { .. } => ("RECT", p.size),
        _ => {
            let b = Bounds::of(p.outline(0.0).iter().map(|v| v.at));
            ("POLYGON", Pt::new(b.width(), b.height()))
        }
    };
    let points = if custom {
        sheet.points(&p.polygon(0.0))
    } else if shape == "RECT" {
        let (x, y) = (size.x / 2.0, size.y / 2.0);
        sheet.points(&[(-x, -y), (x, -y), (x, y), (-x, y)].map(|(x, y)| p.to_footprint(Pt::new(x, y))))
    } else {
        String::new()
    };
    let through = p.drill.is_some();
    let side = if through {
        MULTI
    } else if p.on(Role::Copper, Side::Top) {
        1
    } else {
        2
    };
    let (mut hole, mut length, mut slot) = ("0".to_owned(), "0".to_owned(), String::new());
    if let Some(d) = &p.drill {
        hole = num(d.diameter / 2.0 * sheet.scale);
        if let Some(len) = d.slot.filter(|l| *l > d.diameter) {
            let h = (len - d.diameter) / 2.0;
            length = num(len * sheet.scale);
            slot = sheet.points(&[(-h, 0.0), (h, 0.0)].map(|(x, y)| p.to_footprint(Pt::new(x, y))));
        }
    }
    // The format has no switch for an opening; shrinking it by half the short side leaves nothing.
    let nothing = -size.x.min(size.y) / 2.0;
    let expansion = |r: Role, margin: Option<f64>| match (p.has(r), margin) {
        (true, None) => String::new(),
        (true, Some(m)) => num(m * MM),
        (false, _) if through && r == Role::Paste => String::new(),
        (false, _) => num(nothing * MM),
    };
    // Polygon points are already turned.
    let turn = if custom { 0.0 } else { p.rotation };
    let plated = p.drill.is_none_or(|d| d.plated);
    let shape = [
        "PAD".into(),
        shape.into(),
        num(c.x),
        num(c.y),
        num(size.x * sheet.scale),
        num(size.y * sheet.scale),
        side.to_string(),
        String::new(),
        text(&p.number),
        hole,
        points,
        num(turn.rem_euclid(360.0)),
        id,
        length,
        slot,
        if plated { "Y" } else { "N" }.into(),
        "0".into(),
        expansion(Role::Paste, p.paste_margin),
        expansion(Role::Mask, p.mask_margin),
        format!("{},{}", num(c.x), num(c.y)),
    ];
    sheet.shapes.push(shape.join("~"));
}

fn region(sheet: &mut Sheet, outline: &[Vertex], layer: u32) {
    let id = sheet.id();
    let d = sheet.path(outline, true);
    sheet.push(&[
        "SOLIDREGION",
        &layer.to_string(),
        "",
        &d,
        "solid",
        &id,
        "",
        "",
        "",
        "0",
    ]);
}

fn board_graphic(sheet: &mut Sheet, g: &Graphic, layer: u32) {
    let w = sheet.width(g.width());
    let layer_id = layer.to_string();
    match g {
        Graphic::Text { .. } => {}
        Graphic::Circle { center, radius, .. } if !g.filled() => {
            let id = sheet.id();
            let c = sheet.at(*center);
            let r = num(radius * sheet.scale);
            sheet.push(&["CIRCLE", &num(c.x), &num(c.y), &r, &w, &layer_id, &id, "0"]);
        }
        g if g.filled() => {
            let edges = geom::edges(g, true);
            let outline: Vec<Vertex> = edges
                .iter()
                .map(|(a, _, curve)| Vertex {
                    at: *a,
                    curve: *curve,
                })
                .collect();
            region(sheet, &outline, layer);
        }
        g => {
            for (a, b, curve) in geom::edges(g, true) {
                let id = sheet.id();
                if curve == 0.0 {
                    let p = sheet.points(&[a, b]);
                    sheet.push(&["TRACK", &w, &layer_id, "", &p, &id, "0"]);
                } else {
                    let d = sheet.path(&[Vertex { at: a, curve }, Vertex::line(b)], false);
                    sheet.push(&["ARC", &w, &layer_id, "", &d, "", &id, "0"]);
                }
            }
        }
    }
}

/// A footprint document.
pub fn write_footprint(fp: &Footprint, prefix: &str) -> String {
    let mut sheet = Sheet::new(BOARD_ORIGIN, MM);
    for p in &fp.pads {
        let slotted = p.drill.is_some_and(|d| d.slot.is_some_and(|s| s > d.diameter));
        if p.kind == PadKind::NpThroughHole && !slotted {
            let id = sheet.id();
            let c = sheet.at(p.at);
            let r = p.drill.map_or(0.0, |d| d.diameter / 2.0) * MM;
            sheet.push(&["HOLE", &num(c.x), &num(c.y), &num(r), &id, "0"]);
        } else if p.has(Role::Copper) || p.drill.is_some() {
            board_pad(&mut sheet, p);
        } else {
            for l in &p.layers {
                let grow = match l.role {
                    Role::Paste => p.paste_margin,
                    _ => p.mask_margin,
                };
                if let Some(n) = layer(*l) {
                    region(&mut sheet, &p.placed_outline(grow.unwrap_or(0.0)), n);
                }
            }
        }
    }
    for d in &fp.graphics {
        if let Some(n) = layer(d.layer) {
            board_graphic(&mut sheet, &d.graphic, n);
        }
    }
    let mut para = Map::new();
    para.insert("package".into(), fp.name.clone().into());
    para.insert("pre".into(), format!("{prefix}?").into());
    para.insert("Contributor".into(), "ZapSourcing".into());
    let (lo, hi) = fp.bbox();
    let layers: Vec<String> = LAYERS
        .iter()
        .map(|(n, name, colour)| format!("{n}~{name}~{colour}~true~{}~true~", *n == 1))
        .collect();
    let doc = json!({
        "head": head("4", &fp.name, &fp.description, BOARD_ORIGIN, para),
        "canvas": format!(
            "CA~1000~1000~#000000~yes~#FFFFFF~10~1000~1000~line~0.5~mm~1~45~~0.5~{}~{}~0~none",
            BOARD_ORIGIN.x, BOARD_ORIGIN.y
        ),
        "shape": sheet.shapes,
        "layers": layers,
        "objects": ["All~true~false", "Component~true~true", "Pad~true~true", "Track~true~true"],
        "BBox": bbox(&sheet, Bounds { lo, hi }),
        "netColors": [],
    });
    serde_json::to_string_pretty(&doc).expect("document serializes") + "\n"
}

struct Reader {
    origin: Pt,
    scale: f64,
}

impl Reader {
    fn pt(&self, x: f64, y: f64) -> Pt {
        Pt::new((x - self.origin.x) / self.scale, (self.origin.y - y) / self.scale)
    }
    fn points(&self, s: &str) -> Vec<Pt> {
        numbers(s)
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| self.pt(c[0], c[1]))
            .collect()
    }
    /// Straight and arc commands in absolute coordinates, which is all this module writes.
    fn path(&self, d: &str) -> Vec<Vertex> {
        let mut out: Vec<Vertex> = Vec::new();
        let mut rest = d;
        while let Some(i) = rest.find(|c: char| c.is_ascii_alphabetic()) {
            let command = rest.as_bytes()[i];
            let tail = &rest[i + 1..];
            let end = tail.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(tail.len());
            let n = numbers(&tail[..end]);
            rest = &tail[end..];
            match (command, &n[..]) {
                (b'M' | b'L', [x, y]) => out.push(Vertex::line(self.pt(*x, *y))),
                (b'A', [r, _, _, large, sweep, x, y]) => {
                    let to = self.pt(*x, *y);
                    if let Some(from) = out.last_mut() {
                        let half = (from.at.dist(to) * self.scale / 2.0 / r).min(1.0);
                        let small = 2.0 * half.asin().to_degrees();
                        let span = if *large != 0.0 { 360.0 - small } else { small };
                        from.curve = if *sweep != 0.0 { -span } else { span };
                    }
                    out.push(Vertex::line(to));
                }
                _ => {}
            }
        }
        if d.trim_end().ends_with('Z') && out.len() > 2 && out[0].at.dist(out[out.len() - 1].at) < 1e-6 {
            out.pop();
        }
        out
    }
}

fn numbers(s: &str) -> Vec<f64> {
    s.split([' ', ',']).filter_map(|t| t.parse().ok()).collect()
}

fn document(text: &str, kind: &str) -> Result<(Value, Pt), String> {
    let doc: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let head = &doc["head"];
    let found = match &head["docType"] {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    if found != kind {
        return Err(format!("document type {found}, expected {kind}"));
    }
    let coord = |k: &str| match &head[k] {
        Value::String(s) => s.parse().unwrap_or(0.0),
        v => v.as_f64().unwrap_or(0.0),
    };
    let origin = Pt::new(coord("x"), coord("y"));
    Ok((doc, origin))
}

fn shapes(doc: &Value) -> impl Iterator<Item = &str> {
    doc["shape"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn field<'a>(f: &[&'a str], i: usize) -> &'a str {
    f.get(i).copied().unwrap_or("")
}

fn float(f: &[&str], i: usize) -> f64 {
    field(f, i).parse().unwrap_or(0.0)
}

fn string(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

/// Read a symbol document as a symbol with one unit.
pub fn read_symbol(text: &str) -> Result<Symbol, String> {
    let (doc, origin) = document(text, "2")?;
    let r = Reader { origin, scale: GRID };
    let mut unit = SymbolUnit {
        name: "A".into(),
        body: vec![],
        pins: vec![],
        alternate_body: None,
    };
    for shape in shapes(&doc) {
        let parts: Vec<Vec<&str>> = shape.split("^^").map(|p| p.split('~').collect()).collect();
        let f = &parts[0];
        match f[0] {
            "P" => {
                let path = parts.get(2).map_or("", |p| field(p, 0));
                let length = path
                    .rfind(['h', 'v'])
                    .and_then(|i| path[i + 1..].trim().parse::<f64>().ok())
                    .unwrap_or(0.0)
                    .abs();
                unit.pins.push(Pin {
                    number: parts.get(4).map_or("", |p| field(p, 4)).to_owned(),
                    name: parts.get(3).map_or("", |p| field(p, 4)).to_owned(),
                    pin_type: match field(f, 2) {
                        "1" => PinType::Input,
                        "2" => PinType::Output,
                        "3" => PinType::Bidirectional,
                        "4" => PinType::PowerIn,
                        _ => PinType::Unspecified,
                    },
                    at: r.pt(float(f, 4), float(f, 5)),
                    direction: match field(f, 6) {
                        "90" => Direction::Down,
                        "180" => Direction::Right,
                        "270" => Direction::Up,
                        _ => Direction::Left,
                    },
                    length: length / GRID,
                    hidden: field(f, 1) != "show",
                    alternates: vec![],
                });
            }
            "R" => unit.body.push(Graphic::Rect {
                a: r.pt(float(f, 1), float(f, 2)),
                b: r.pt(float(f, 1) + float(f, 5), float(f, 2) + float(f, 6)),
                width: float(f, 8) / GRID,
                fill: field(f, 10) != "none",
            }),
            "E" => unit.body.push(Graphic::Circle {
                center: r.pt(float(f, 1), float(f, 2)),
                radius: float(f, 3) / GRID,
                width: float(f, 6) / GRID,
                fill: field(f, 8) != "none",
            }),
            "PL" => unit.body.push(Graphic::Poly {
                points: r.points(field(f, 1)),
                width: float(f, 3) / GRID,
                fill: field(f, 5) != "none",
            }),
            "A" => {
                if let [a, b] = r.path(field(f, 1))[..] {
                    unit.body.push(Graphic::Arc {
                        start: a.at,
                        mid: geom::arc_mid(a.at, b.at, a.curve),
                        end: b.at,
                        width: float(f, 4) / GRID,
                    });
                }
            }
            _ => {}
        }
    }
    let para = &doc["head"]["c_para"];
    let name = string(&para["name"]);
    Ok(Symbol {
        ir: IR_VERSION,
        reference: string(&para["pre"])
            .split('?')
            .next()
            .unwrap_or_default()
            .to_owned(),
        value: name.clone(),
        name,
        description: string(&doc["head"]["description"]),
        units: vec![unit],
    })
}

fn read_pad(r: &Reader, f: &[&str]) -> Pad {
    let at = r.pt(float(f, 2), float(f, 3));
    let size = Pt::new(float(f, 4) / MM, float(f, 5) / MM);
    let through = float(f, 9) > 0.0;
    let plated = field(f, 15) != "N";
    let sides = match field(f, 6) {
        "1" => vec![Side::Top],
        "2" => vec![Side::Bottom],
        _ => vec![Side::Top, Side::Bottom],
    };
    let short = size.x.min(size.y);
    let mut layers = Vec::new();
    let mut margins = [None, None];
    for (i, (role, index)) in [(Role::Paste, 17), (Role::Mask, 18)].into_iter().enumerate() {
        let margin = field(f, index).parse::<f64>().ok().map(|m| m / MM);
        if margin.is_some_and(|m| 2.0 * m + short < 1e-3) || (through && role == Role::Paste) {
            continue;
        }
        margins[i] = margin;
        layers.extend(sides.iter().map(|side| Layer { role, side: *side }));
    }
    layers.extend(sides.iter().filter(|_| plated).map(|side| Layer {
        role: Role::Copper,
        side: *side,
    }));
    Pad {
        number: field(f, 8).to_owned(),
        kind: match (through, plated) {
            (true, true) => PadKind::ThroughHole,
            (true, false) => PadKind::NpThroughHole,
            _ => PadKind::Smd,
        },
        shape: match field(f, 1) {
            "ELLIPSE" if (size.x - size.y).abs() < 1e-6 => PadShape::Circle,
            "ELLIPSE" | "OVAL" => PadShape::Oval,
            "POLYGON" => PadShape::Polygon {
                points: r
                    .points(field(f, 10))
                    .into_iter()
                    .map(|p| Pt::new(p.x - at.x, p.y - at.y))
                    .collect(),
            },
            _ => PadShape::Rect,
        },
        at,
        size,
        rotation: float(f, 11),
        layers,
        drill: through.then(|| Drill {
            diameter: float(f, 9) * 2.0 / MM,
            slot: Some(float(f, 13) / MM).filter(|l| *l > 0.0),
            plated,
        }),
        paste_margin: margins[0],
        mask_margin: margins[1],
    }
}

/// Read a footprint document.
pub fn read_footprint(text: &str) -> Result<Footprint, String> {
    let (doc, origin) = document(text, "4")?;
    let r = Reader { origin, scale: MM };
    let mut fp = Footprint {
        ir: IR_VERSION,
        name: string(&doc["head"]["c_para"]["package"]),
        description: string(&doc["head"]["description"]),
        pads: vec![],
        graphics: vec![],
        pin1: None,
        generator: None,
        models: vec![],
    };
    for shape in shapes(&doc) {
        let f: Vec<&str> = shape.split('~').collect();
        let on = |i: usize| field(&f, i).parse().ok().and_then(role);
        let mut draw = |l: Option<Layer>, graphic: Graphic| {
            if let Some(layer) = l {
                fp.graphics.push(Drawn { layer, graphic });
            }
        };
        match f[0] {
            "PAD" => fp.pads.push(read_pad(&r, &f)),
            "HOLE" => {
                let d = float(&f, 3) * 2.0 / MM;
                fp.pads.push(Pad {
                    number: String::new(),
                    kind: PadKind::NpThroughHole,
                    shape: PadShape::Circle,
                    at: r.pt(float(&f, 1), float(&f, 2)),
                    size: Pt::new(d, d),
                    rotation: 0.0,
                    layers: vec![],
                    drill: Some(Drill {
                        diameter: d,
                        slot: None,
                        plated: false,
                    }),
                    mask_margin: None,
                    paste_margin: None,
                });
            }
            "TRACK" => {
                let width = float(&f, 1) / MM;
                for w in r.points(field(&f, 4)).windows(2) {
                    draw(
                        on(2),
                        Graphic::Line {
                            a: w[0],
                            b: w[1],
                            width,
                        },
                    );
                }
            }
            "CIRCLE" => draw(
                on(5),
                Graphic::Circle {
                    center: r.pt(float(&f, 1), float(&f, 2)),
                    radius: float(&f, 3) / MM,
                    width: float(&f, 4) / MM,
                    fill: false,
                },
            ),
            "ARC" => {
                if let [a, b] = r.path(field(&f, 4))[..] {
                    draw(
                        on(2),
                        Graphic::Arc {
                            start: a.at,
                            mid: geom::arc_mid(a.at, b.at, a.curve),
                            end: b.at,
                            width: float(&f, 1) / MM,
                        },
                    );
                }
            }
            "SOLIDREGION" => draw(
                on(1),
                Graphic::Poly {
                    points: geom::flatten(&r.path(field(&f, 3)), true),
                    width: 0.0,
                    fill: true,
                },
            ),
            _ => {}
        }
    }
    fp.pin1 = fp
        .pads
        .iter()
        .find(|p| p.number == "1" || p.number == "A1")
        .map(|p| p.at);
    Ok(fp)
}

pub struct EasyEdaTarget;

impl Target for EasyEdaTarget {
    fn id(&self) -> &'static str {
        "easyeda"
    }
    fn label(&self) -> &'static str {
        "EasyEDA"
    }
    fn format(&self) -> &'static str {
        "EasyEDA Standard Edition documents (JSON)"
    }
    fn evidence(&self) -> Vec<Evidence> {
        vec![
            Evidence::new(Method::Importer, "kicad-cli 10.0.9 fp upgrade, footprints only"),
            Evidence::new(Method::RoundTrip, "our reader"),
            Evidence::new(Method::Golden, "six reference parts"),
        ]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            custom_pads: true,
            alternate_pins: false,
            parametric: false,
            models: vec![],
        }
    }
    fn plan(&self, part: &PartBundle, _: &Profile) -> Fidelity {
        let mut f = common_losses(part, "EasyEDA");
        plain_pin_losses(part, "EasyEDA", &mut f);
        if let Some(s) = &part.symbol {
            if s.units.len() > 1 {
                f.lose("units", &s.name, "each unit is a document of its own");
            }
            if part.footprint.is_some() {
                f.lose(
                    "footprint_link",
                    &s.name,
                    "the symbol names its footprint; EasyEDA links by an id it assigns on saving",
                );
            }
            if s.pins().any(|p| text(&p.name) != p.name && p.name != "~") {
                f.lose(
                    "pin_name",
                    &s.name,
                    "overbars become a leading slash, separators of the format a dash",
                );
            }
            if s.pins().any(|p| {
                !matches!(
                    p.pin_type,
                    PinType::Input
                        | PinType::Output
                        | PinType::Bidirectional
                        | PinType::PowerIn
                        | PinType::Unspecified
                )
            }) {
                f.lose(
                    "pin_type",
                    &s.name,
                    "EasyEDA knows input, output, I/O and power; other pins are undefined",
                );
            }
            if part.pin_map.is_some()
                && s.pins()
                    .any(|p| part.pads_of(p) != std::slice::from_ref(&p.number))
            {
                f.lose(
                    "pin_map",
                    &s.name,
                    "pins connect to the pads of their number only",
                );
            }
        }
        if let Some(fp) = &part.footprint {
            if fp
                .copper_pads()
                .any(|p| matches!(p.shape, PadShape::RoundRect { ratio } if ratio > 0.0))
            {
                f.lose("pad_corners", &fp.name, "rounded pads become rectangles");
            }
            let mut dropped = [
                (Role::Courtyard, "courtyard", "the format has no courtyard"),
                (Role::Keepout, "keepout", "keepout outlines are not written"),
            ]
            .into_iter()
            .filter(|(r, ..)| fp.graphics.iter().any(|d| d.layer.role == *r));
            for (_, code, reason) in &mut dropped {
                f.lose(code, &fp.name, reason);
            }
            if fp
                .graphics
                .iter()
                .any(|d| matches!(d.graphic, Graphic::Text { .. }))
            {
                f.lose(
                    "footprint_text",
                    &fp.name,
                    "text needs its outline stored; it is not written",
                );
            }
        }
        if !part.model_files.is_empty() {
            f.lose(
                "model_link",
                &part.record.mpn,
                "EasyEDA attaches 3D models by the id of an upload; the model is a file beside it",
            );
        }
        f
    }
    fn write_library(&self, library: &Library, profile: &Profile) -> Vec<File> {
        let root = format!("{}.easyeda", safe_name(&profile.library));
        let mut files = Vec::new();
        for p in &library.parts {
            let Some(s) = &p.part.symbol else { continue };
            for unit in 0..s.units.len() {
                let suffix = if s.units.len() > 1 {
                    format!(".{}", unit + 1)
                } else {
                    String::new()
                };
                let footprint = p.footprint.map(|i| library.footprints[i].name.as_str());
                files.push(File {
                    path: format!("{root}/symbols/{}{suffix}.json", safe_name(&p.name)),
                    media_type: "application/json".into(),
                    bytes: write_symbol(&p.name, &p.part, s, unit, footprint, profile).into_bytes(),
                });
            }
        }
        for (i, fp) in library.footprints.iter().enumerate() {
            let prefix = library
                .users(i)
                .next()
                .map_or_else(|| "U".to_owned(), |p| p.part.prefix());
            files.push(File {
                path: format!("{root}/footprints/{}.json", fp.name),
                media_type: "application/json".into(),
                bytes: write_footprint(fp, &prefix).into_bytes(),
            });
        }
        files.extend(library.models.iter().map(|(n, bytes)| File {
            path: format!("{root}/3dmodels/{n}"),
            media_type: "model/step".into(),
            bytes: bytes.clone(),
        }));
        files
    }
}
