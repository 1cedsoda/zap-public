//! The LibrePCB target: a library directory (`*.lplib`) in file format 2 with a package per footprint and a
//! symbol, component and device per part.

use super::GRID;
use crate::library::{Library, NamedPart, digest};
use crate::{
    Capabilities, Evidence, Fidelity, File, Method, PartBundle, Profile, Target, common_losses, fit,
    plain_pin_losses, safe_name, stacked_loss,
};
use std::collections::{BTreeMap, BTreeSet};
use zs_ir::geom::{self, Bounds, Vertex};
use zs_ir::*;
use zs_sexpr::Sexpr;

const FILE_FORMAT: &str = "2\n";
/// Elements carry a creation time; a real one would give the same part different bytes on every export.
const CREATED: &str = "2026-01-01T00:00:00Z";

/// A UUID that depends only on the seed, so a second export updates a library instead of duplicating it.
/// The version bits say 4 because LibrePCB accepts no other version.
fn uuid(seed: &str) -> String {
    let h = digest(seed.as_bytes());
    let variant = ["8", "9", "a", "b"][usize::from(h.as_bytes()[16] % 4)];
    format!(
        "{}-{}-4{}-{variant}{}-{}",
        &h[..8],
        &h[8..12],
        &h[13..16],
        &h[17..20],
        &h[20..32]
    )
}

fn l(head: &str, items: Vec<Sexpr>) -> Sexpr {
    Sexpr::list(head, items)
}

fn a(head: &str, atom: &str) -> Sexpr {
    l(head, vec![Sexpr::atom(atom)])
}

fn s(head: &str, text: &str) -> Sexpr {
    l(head, vec![Sexpr::str(text)])
}

fn num(v: f64) -> Sexpr {
    let t = format!("{v:.6}");
    let t = t.trim_end_matches('0');
    let t = if t.ends_with('.') {
        format!("{t}0")
    } else {
        t.to_owned()
    };
    Sexpr::atom(if t == "-0.0" { "0.0".into() } else { t })
}

fn n(head: &str, v: f64) -> Sexpr {
    l(head, vec![num(v)])
}

fn xy(head: &str, p: Pt) -> Sexpr {
    l(head, vec![num(p.x), num(p.y)])
}

fn vertex(v: &Vertex) -> Sexpr {
    l("vertex", vec![xy("position", v.at), n("angle", v.curve)])
}

/// Element names are single trimmed lines of limited length.
fn element_name(name: &str) -> String {
    let t: String = name.chars().filter(|c| !c.is_control()).take(70).collect();
    let t = t.trim();
    if t.is_empty() { "unnamed".into() } else { t.into() }
}

/// Signal, pin and pad names: the characters LibrePCB allows, an overbar written as a leading `!`.
fn identifier(name: &str, fallback: &str) -> String {
    let clean = |t: &str| -> String {
        t.replace("~{", "!")
            .replace('}', "")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "-_+/!?&@#$()".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .take(32)
            .collect()
    };
    let t = clean(if name == "~" { "" } else { name });
    if t.is_empty() { clean(fallback) } else { t }
}

fn header(head: &str, id: &str, name: &str, about: &str) -> Vec<Sexpr> {
    debug_assert!(head.starts_with("librepcb_"));
    vec![
        Sexpr::atom(id),
        s("name", &element_name(name)),
        s("description", about),
        s("keywords", ""),
        s("author", "ZapSourcing"),
        s("version", "0.1"),
        a("created", CREATED),
        a("deprecated", "false"),
    ]
}

fn layer(l: Layer) -> Option<String> {
    let side = if l.side == Side::Top { "top" } else { "bot" };
    let role = match l.role {
        Role::Copper => "cu",
        Role::Paste => "solder_paste",
        Role::Mask => "stop_mask",
        Role::Silkscreen => "legend",
        Role::Fabrication | Role::Assembly => "documentation",
        Role::Courtyard => "courtyard",
        Role::Keepout => return None,
    };
    Some(format!("{side}_{role}"))
}

fn polygon(id: &str, layer: &str, outline: &[Vertex], width: f64, fill: bool, grab: bool) -> Sexpr {
    let mut v = vec![
        Sexpr::atom(id),
        a("layer", layer),
        n("width", width),
        a("fill", if fill { "true" } else { "false" }),
        a("grab_area", if grab { "true" } else { "false" }),
    ];
    v.extend(outline.iter().map(vertex));
    l("polygon", v)
}

/// LibrePCB polygons are open unless they return to their first vertex.
fn close(mut outline: Vec<Vertex>) -> Vec<Vertex> {
    if let (Some(a), Some(b)) = (outline.first(), outline.last())
        && a.at.dist(b.at) > 1e-6
    {
        let a = Vertex::line(a.at);
        outline.push(a);
    }
    outline
}

fn drawn(id: &str, layer: &str, g: &Graphic, scale: f64, footprint: bool) -> Sexpr {
    let fill = footprint && g.filled();
    if let Graphic::Circle {
        center,
        radius,
        width,
        ..
    } = g
    {
        return l(
            "circle",
            vec![
                Sexpr::atom(id),
                a("layer", layer),
                n("width", width * scale),
                a("fill", if fill { "true" } else { "false" }),
                a("grab_area", if footprint { "false" } else { "true" }),
                n("diameter", radius * 2.0 * scale),
                xy("position", Pt::new(center.x * scale, center.y * scale)),
            ],
        );
    }
    let edges = geom::edges(g, footprint);
    let mut outline: Vec<Vertex> = edges
        .iter()
        .map(|(a, _, curve)| Vertex {
            at: *a,
            curve: *curve,
        })
        .collect();
    outline.extend(edges.last().map(|(_, b, _)| Vertex::line(*b)));
    for v in &mut outline {
        v.at = Pt::new(v.at.x * scale, v.at.y * scale);
    }
    let grab = !footprint && g.filled();
    polygon(id, layer, &outline, g.width() * scale, fill, grab)
}

fn stroke_text(id: &str, layer: &str, text: &str, at: Pt, height: f64, align: &str) -> Sexpr {
    l(
        "stroke_text",
        vec![
            Sexpr::atom(id),
            a("layer", layer),
            n("height", height),
            n("stroke_width", height * 0.2),
            a("letter_spacing", "auto"),
            a("line_spacing", "auto"),
            l("align", vec![Sexpr::atom("center"), Sexpr::atom(align)]),
            xy("position", at),
            n("rotation", 0.0),
            a("lock", "false"),
            a("auto_rotate", "true"),
            a("mirror", "false"),
            s("value", text),
        ],
    )
}

fn hole(d: &Drill) -> Vec<Sexpr> {
    let half = d.slot.map_or(0.0, |s| (s - d.diameter).max(0.0) / 2.0);
    let ends = if half > 0.0 {
        vec![Pt::new(-half, 0.0), Pt::new(half, 0.0)]
    } else {
        vec![Pt::new(0.0, 0.0)]
    };
    ends.into_iter().map(|p| vertex(&Vertex::line(p))).collect()
}

fn package_seed(fp: &Footprint) -> String {
    let geometry = serde_json::to_string(&(&fp.pads, &fp.graphics)).expect("geometry serializes");
    format!("pkg|{}|{geometry}", fp.name)
}

fn pad_id(package: &str, number: &str) -> String {
    uuid(&format!("{package}|pad|{number}"))
}

fn footprint_pad(id: String, package: &str, p: &Pad) -> Sexpr {
    let bottom = !p.on(Role::Copper, Side::Top);
    let (shape, radius) = match p.shape {
        PadShape::Trapezoid { .. } | PadShape::Polygon { .. } => ("custom", 0.0),
        PadShape::Circle | PadShape::Oval => ("roundrect", 1.0),
        PadShape::RoundRect { ratio } => ("roundrect", (ratio * 2.0).clamp(0.0, 1.0)),
        PadShape::Rect => ("roundrect", 0.0),
    };
    let size = match p.shape {
        PadShape::Circle => {
            let d = p.size.x.min(p.size.y);
            Pt::new(d, d)
        }
        _ => p.size,
    };
    let mut v = vec![
        Sexpr::atom(&id),
        a("side", if bottom { "bottom" } else { "top" }),
        a("shape", shape),
        xy("position", p.at),
        n("rotation", p.rotation),
        xy("size", size),
        n("radius", radius),
        match (p.has(Role::Mask), p.mask_margin) {
            (false, _) => a("stop_mask", "off"),
            (true, None) => a("stop_mask", "auto"),
            (true, Some(m)) => n("stop_mask", m),
        },
        a("solder_paste", if automatic_paste(p) { "auto" } else { "off" }),
        n("clearance", 0.0),
        a("function", "standard"),
        if p.number.is_empty() {
            a("package_pad", "none")
        } else {
            a("package_pad", &pad_id(package, &p.number))
        },
    ];
    if shape == "custom" {
        v.extend(p.outline(0.0).iter().map(vertex));
    }
    if let Some(d) = &p.drill {
        let mut h = vec![Sexpr::atom(&id), n("diameter", d.diameter)];
        h.extend(hole(d));
        v.push(l("hole", h));
    }
    l("pad", v)
}

fn automatic_paste(p: &Pad) -> bool {
    p.has(Role::Paste) && p.paste_margin.is_none() && p.drill.is_none()
}

fn write_package(fp: &Footprint, models: &[(String, Vec<u8>)]) -> (String, String) {
    let id = uuid(&package_seed(fp));
    let mut count = 0;
    let mut next = || {
        count += 1;
        uuid(&format!("{id}|{count}"))
    };
    let mut body: Vec<Sexpr> = vec![s("name", "default"), s("description", "")];
    body.push(xyz("3d_position"));
    body.push(xyz("3d_rotation"));
    if let Some((name, _)) = models.first() {
        body.push(a("3d_model", &model_id(&id, name)));
    }
    let mut apertures = Vec::new();
    let mut holes = Vec::new();
    for p in &fp.pads {
        if p.kind == PadKind::NpThroughHole {
            if let Some(d) = &p.drill {
                let ends = hole(d).into_iter().map(|v| {
                    let at = v.nums("position");
                    vertex(&Vertex::line(p.to_footprint(Pt::new(at[0], at[1]))))
                });
                let mut h = vec![
                    Sexpr::atom(next()),
                    n("diameter", d.diameter),
                    a("stop_mask", "auto"),
                ];
                h.extend(ends);
                holes.push(l("hole", h));
            }
            continue;
        }
        let copper = p.has(Role::Copper);
        if copper {
            body.push(footprint_pad(next(), &id, p));
        }
        for on in &p.layers {
            let grow = match on.role {
                Role::Paste if !copper || (!automatic_paste(p) && p.drill.is_none()) => p.paste_margin,
                Role::Mask if !copper => p.mask_margin,
                _ => continue,
            };
            let outline = close(p.placed_outline(grow.unwrap_or(0.0)));
            let name = layer(*on).expect("paste and mask have layers");
            apertures.push(polygon(&next(), &name, &outline, 0.0, true, false));
        }
    }
    body.extend(apertures);
    for side in [Side::Top, Side::Bottom] {
        let prefix = if side == Side::Top { "top" } else { "bot" };
        // LibrePCB computes with these two as areas, so loose lines have to be joined.
        for (role, name) in [
            (Role::Courtyard, "courtyard"),
            (Role::Assembly, "package_outlines"),
        ] {
            for area in geom::areas(fp, role, side) {
                let name = format!("{prefix}_{name}");
                body.push(polygon(&next(), &name, &close(area), 0.0, false, false));
            }
        }
    }
    for d in &fp.graphics {
        let (Some(name), false) = (
            layer(d.layer),
            matches!(d.layer.role, Role::Courtyard | Role::Assembly),
        ) else {
            continue;
        };
        body.push(match &d.graphic {
            Graphic::Text { at, text, size } => stroke_text(&next(), &name, text, *at, *size, "center"),
            g => drawn(&next(), &name, g, 1.0, true),
        });
    }
    let (lo, hi) = fp.bbox();
    let x = (lo.x + hi.x) / 2.0;
    let name_at = Pt::new(x, hi.y + 0.5);
    body.push(stroke_text(
        &next(),
        "top_names",
        "{{NAME}}",
        name_at,
        1.0,
        "bottom",
    ));
    let value_at = Pt::new(x, lo.y - 0.5);
    body.push(stroke_text(
        &next(),
        "top_values",
        "{{VALUE}}",
        value_at,
        1.0,
        "top",
    ));
    body.extend(holes);

    let mut v = header("librepcb_package", &id, &fp.name, &fp.description);
    v.push(s("generated_by", ""));
    v.push(a("assembly_type", "auto"));
    v.push(n("grid_interval", 2.54));
    v.push(n("min_copper_clearance", 0.2));
    for number in fp.terminals() {
        v.push(l(
            "pad",
            vec![
                Sexpr::atom(pad_id(&id, &number)),
                s("name", &identifier(&number, "P")),
            ],
        ));
    }
    for (name, _) in models {
        v.push(l(
            "3d_model",
            vec![Sexpr::atom(model_id(&id, name)), s("name", &element_name(name))],
        ));
    }
    let mut f = vec![Sexpr::atom(uuid(&format!("{id}|footprint")))];
    f.extend(body);
    v.push(l("footprint", f));
    (id, l("librepcb_package", v).to_pretty())
}

fn xyz(head: &str) -> Sexpr {
    l(head, vec![num(0.0), num(0.0), num(0.0)])
}

fn model_id(package: &str, name: &str) -> String {
    uuid(&format!("{package}|model|{name}"))
}

/// One signal per symbol pin, with names unique in the component: a second `GND` on pin 7 is `GND_7`.
fn signal_names(sym: &Symbol) -> Vec<Vec<String>> {
    let names: Vec<String> = sym.pins().map(|p| identifier(&p.name, &p.number)).collect();
    let mut used = BTreeSet::new();
    let mut it = names.iter();
    sym.units
        .iter()
        .map(|u| {
            u.pins
                .iter()
                .map(|p| {
                    let name = it.next().expect("a name per pin");
                    let mut out = if names.iter().filter(|m| *m == name).count() > 1 {
                        let tail = identifier(&format!("_{}", p.number), "_");
                        let keep: String = name.chars().take(32 - tail.len()).collect();
                        keep + &tail
                    } else {
                        name.clone()
                    };
                    let mut k = 1;
                    while !used.insert(out.clone()) {
                        k += 1;
                        out = format!("P{}_{k}", identifier(&p.number, "X"));
                    }
                    out
                })
                .collect()
        })
        .collect()
}

fn rotation(d: Direction) -> f64 {
    match d {
        Direction::Right => 0.0,
        Direction::Up => 90.0,
        Direction::Left => 180.0,
        Direction::Down => 270.0,
    }
}

fn role(t: PinType) -> &'static str {
    match t {
        PinType::Input => "input",
        PinType::Output | PinType::TriState => "output",
        PinType::Bidirectional => "inout",
        PinType::PowerIn | PinType::PowerOut => "power",
        PinType::OpenCollector => "opendrain",
        PinType::Passive
        | PinType::OpenEmitter
        | PinType::NoConnect
        | PinType::Unspecified
        | PinType::Free => "passive",
    }
}

fn write_symbol(id: &str, name: &str, about: &str, u: &SymbolUnit, names: &[String]) -> String {
    let mut v = header("librepcb_symbol", id, name, about);
    v.push(s("generated_by", ""));
    v.push(n("grid_interval", 2.54));
    let mut b = Bounds::EMPTY;
    for (i, (p, name)) in u.pins.iter().zip(names).enumerate() {
        b.add(p.at);
        v.push(l(
            "pin",
            vec![
                Sexpr::atom(uuid(&format!("{id}|pin|{i}"))),
                s("name", name),
                xy("position", Pt::new(p.at.x * GRID, p.at.y * GRID)),
                n("rotation", rotation(p.direction)),
                n("length", p.length * GRID),
                xy("name_position", Pt::new(p.length * GRID + 1.27, 0.0)),
                n("name_rotation", 0.0),
                n("name_height", 2.5),
                l("name_align", vec![Sexpr::atom("left"), Sexpr::atom("center")]),
            ],
        ));
    }
    let mut texts = Vec::new();
    for (i, g) in u.body.iter().enumerate() {
        b = b.union(g.bounds());
        let gid = uuid(&format!("{id}|body|{i}"));
        match g {
            Graphic::Text { at, text, size } => texts.push(symbol_text(
                gid,
                "sym_outlines",
                text,
                Pt::new(at.x * GRID, at.y * GRID),
                size * GRID,
                ["center", "center"],
            )),
            g => v.push(drawn(&gid, "sym_outlines", g, GRID, false)),
        }
    }
    if b.is_empty() {
        b.add(Pt::new(0.0, 0.0));
    }
    let left = b.lo.x * GRID;
    texts.push(symbol_text(
        uuid(&format!("{id}|name")),
        "sym_names",
        "{{NAME}}",
        Pt::new(left, b.hi.y * GRID + 0.5),
        2.5,
        ["left", "bottom"],
    ));
    texts.push(symbol_text(
        uuid(&format!("{id}|value")),
        "sym_values",
        "{{VALUE}}",
        Pt::new(left, b.lo.y * GRID - 0.5),
        2.5,
        ["left", "top"],
    ));
    v.extend(texts);
    l("librepcb_symbol", v).to_pretty()
}

fn symbol_text(id: String, layer: &str, text: &str, at: Pt, h: f64, align: [&str; 2]) -> Sexpr {
    l(
        "text",
        vec![
            Sexpr::atom(id),
            a("layer", layer),
            n("height", h),
            l("align", align.map(Sexpr::atom).to_vec()),
            xy("position", at),
            n("rotation", 0.0),
            a("lock", "false"),
            s("value", text),
        ],
    )
}

/// The device's pads: pad number to the index of the pin (over all units) that owns it.
fn pad_owners(part: &PartBundle, sym: &Symbol) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for (i, p) in sym.pins().enumerate() {
        for pad in part.pads_of(p) {
            m.entry(pad).or_insert(i);
        }
    }
    m
}

struct Written {
    kind: &'static str,
    file: &'static str,
    id: String,
    text: String,
}

fn write_part(p: &NamedPart, seed: &str, package: Option<(&Footprint, &str)>) -> Vec<Written> {
    let Some(sym) = &p.part.symbol else {
        return vec![];
    };
    let r = &p.part.record;
    let about = if r.description.is_empty() {
        &sym.description
    } else {
        &r.description
    };
    let names = signal_names(sym);
    let many = sym.units.len() > 1;
    let mut out = Vec::new();
    let mut symbol_ids = Vec::new();
    for (i, (u, names)) in sym.units.iter().zip(&names).enumerate() {
        let id = uuid(&format!("sym|{seed}|{i}"));
        let name = if many {
            format!("{} {}", p.name, u.name)
        } else {
            p.name.clone()
        };
        out.push(Written {
            kind: "sym",
            file: "symbol.lp",
            text: write_symbol(&id, &name, about, u, names),
            id: id.clone(),
        });
        symbol_ids.push(id);
    }

    let component = uuid(&format!("cmp|{seed}"));
    let signal = |i: usize| uuid(&format!("{component}|signal|{i}"));
    let owners = pad_owners(&p.part, sym);
    let mut v = header("librepcb_component", &component, &p.name, about);
    v.push(s("generated_by", ""));
    v.push(a("schematic_only", "false"));
    v.push(s("default_value", "{{MPN or DEVICE}}"));
    v.push(s("prefix", &p.part.prefix()));
    for (i, (pin, name)) in sym.pins().zip(names.iter().flatten()).enumerate() {
        let optional = matches!(
            pin.pin_type,
            PinType::NoConnect | PinType::Free | PinType::Unspecified
        );
        v.push(l(
            "signal",
            vec![
                Sexpr::atom(signal(i)),
                s("name", name),
                a("role", role(pin.pin_type)),
                a("required", if optional { "false" } else { "true" }),
                a("negated", if name.starts_with('!') { "true" } else { "false" }),
                a("clock", "false"),
                s("forced_net", ""),
            ],
        ));
    }
    let mut variant = vec![
        Sexpr::atom(uuid(&format!("{component}|variant"))),
        s("norm", ""),
        s("name", "default"),
        s("description", ""),
    ];
    let text = if sym.pins().count() > 2 { "pin" } else { "none" };
    let (mut index, mut y) = (0, 0.0);
    for (i, u) in sym.units.iter().enumerate() {
        let suffix = if many {
            identifier(&u.name, &(i + 1).to_string())
        } else {
            String::new()
        };
        let mut gate = vec![
            Sexpr::atom(uuid(&format!("{component}|gate|{i}"))),
            a("symbol", &symbol_ids[i]),
            xy("position", Pt::new(0.0, y)),
            n("rotation", 0.0),
            a("required", "true"),
            s("suffix", &suffix),
        ];
        for k in 0..u.pins.len() {
            gate.push(l(
                "pin",
                vec![
                    Sexpr::atom(uuid(&format!("{}|pin|{k}", symbol_ids[i]))),
                    a("signal", &signal(index)),
                    a("text", text),
                ],
            ));
            index += 1;
        }
        variant.push(l("gate", gate));
        let b = Bounds::of(u.pins.iter().map(|p| p.at));
        let height = if b.is_empty() { 0.0 } else { b.height() * GRID };
        y -= ((height / 2.54).ceil() + 4.0) * 2.54;
    }
    v.push(l("variant", variant));
    out.push(Written {
        kind: "cmp",
        file: "component.lp",
        text: l("librepcb_component", v).to_pretty(),
        id: component.clone(),
    });

    let Some((fp, package)) = package else {
        return out;
    };
    let id = uuid(&format!("dev|{seed}|{package}"));
    let mut v = header("librepcb_device", &id, &p.name, about);
    v.push(s("generated_by", ""));
    if let Some(url) = r.datasheet.as_ref().filter(|u| u.starts_with("http")) {
        let name = element_name(&format!("Datasheet {}", p.name));
        v.push(l(
            "resource",
            vec![Sexpr::str(name), s("mediatype", "application/pdf"), s("url", url)],
        ));
    }
    v.push(a("component", &component));
    v.push(a("package", package));
    for number in fp.terminals() {
        let owner = owners.get(&number).map_or("none".into(), |i| signal(*i));
        v.push(l(
            "pad",
            vec![
                Sexpr::atom(pad_id(package, &number)),
                a("optional", "false"),
                a("signal", &owner),
            ],
        ));
    }
    if !r.mpn.is_empty() {
        let mut part = vec![
            Sexpr::str(element_name(&r.mpn)),
            s("manufacturer", r.manufacturer.trim()),
        ];
        for (name, value) in p.part.fields(&Profile::default()) {
            if matches!(name.as_str(), "MPN" | "Manufacturer" | "Datasheet") {
                continue;
            }
            let key: String = name
                .to_uppercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            part.push(l(
                "attribute",
                vec![
                    Sexpr::str(key),
                    a("type", "string"),
                    a("unit", "none"),
                    s("value", &value),
                ],
            ));
        }
        v.push(l("part", part));
    }
    out.push(Written {
        kind: "dev",
        file: "device.lp",
        text: l("librepcb_device", v).to_pretty(),
        id,
    });
    out
}

pub struct LibrePcbTarget;

impl Target for LibrePcbTarget {
    fn id(&self) -> &'static str {
        "librepcb"
    }
    fn label(&self) -> &'static str {
        "LibrePCB"
    }
    fn format(&self) -> &'static str {
        "LibrePCB library, file format 2"
    }
    fn evidence(&self) -> Vec<Evidence> {
        vec![
            Evidence::new(Method::Tool, "librepcb-cli 2.1.1 open-library --all"),
            Evidence::new(Method::RoundTrip, "our reader"),
            Evidence::new(Method::Golden, "six reference parts"),
        ]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            custom_pads: true,
            alternate_pins: false,
            parametric: false,
            models: vec!["step".into()],
        }
    }
    fn plan(&self, part: &PartBundle, _: &Profile) -> Fidelity {
        let mut f = common_losses(part, "LibrePCB");
        stacked_loss(part, "LibrePCB", &mut f);
        let part = &fit::fitted(part);
        plain_pin_losses(part, "LibrePCB", &mut f);
        if let Some(sym) = &part.symbol {
            let coarse = |v: f64| (v / 2.0 - (v / 2.0).round()).abs() > 1e-6;
            if sym.pins().any(|p| coarse(p.at.x) || coarse(p.at.y)) {
                f.lose("off_grid", &sym.name, "pins are not on LibrePCB's 2.54 mm grid");
            }
            if sym.pins().any(|p| {
                matches!(
                    p.pin_type,
                    PinType::TriState
                        | PinType::PowerOut
                        | PinType::OpenEmitter
                        | PinType::NoConnect
                        | PinType::Unspecified
                        | PinType::Free
                )
            }) {
                f.lose(
                    "pin_type",
                    &sym.name,
                    "tri-state pins become outputs, power outputs `power`, others `passive`",
                );
            }
            let renamed: Vec<String> = sym
                .pins()
                .zip(signal_names(sym).iter().flatten())
                .filter(|(p, n)| {
                    !matches!(p.name.as_str(), "" | "~") && p.name.replace("~{", "!").replace('}', "") != **n
                })
                .map(|(p, n)| format!("{} as {n}", p.number))
                .collect();
            if !renamed.is_empty() {
                f.lose(
                    "pin_name",
                    &sym.name,
                    &format!(
                        "signal names are unique and have a limited character set: {}",
                        renamed.join(", ")
                    ),
                );
            }
            if part.footprint.is_some() {
                let owners = pad_owners(part, sym);
                let open: Vec<&str> = sym
                    .pins()
                    .enumerate()
                    .filter(|(i, _)| !owners.values().any(|o| o == i))
                    .map(|(_, p)| p.number.as_str())
                    .collect();
                if !open.is_empty() {
                    f.lose(
                        "unconnected_pin",
                        &sym.name,
                        &format!(
                            "pins {} have no pad of their own; a pad belongs to one signal",
                            open.join(", ")
                        ),
                    );
                }
            }
        }
        if let Some(fp) = &part.footprint
            && fp.graphics.iter().any(|d| d.layer.role == Role::Keepout)
        {
            f.lose("keepout", &fp.name, "keepout outlines are not written");
        }
        if part.model_files.iter().any(|(n, _)| !is_step(n)) {
            f.lose(
                "model_format",
                &part.record.mpn,
                "LibrePCB takes STEP models only",
            );
        }
        f
    }
    fn write_library(&self, library: &Library, profile: &Profile) -> Vec<File> {
        let root = format!("{}.lplib", safe_name(&profile.library));
        let library = &fit::fitted_library(library);
        let file = |path: String, bytes: Vec<u8>, media_type: &str| File {
            path: format!("{root}/{path}"),
            media_type: media_type.into(),
            bytes,
        };
        let lp = "application/x-librepcb";
        let mut v = header(
            "librepcb_library",
            &uuid(&format!("lib|{}", profile.library)),
            &profile.library,
            "",
        );
        v.push(s("url", ""));
        v.push(s("manufacturer", ""));
        let mut files = vec![
            file(".librepcb-lib".into(), FILE_FORMAT.into(), lp),
            file(
                "library.lp".into(),
                l("librepcb_library", v).to_pretty().into_bytes(),
                lp,
            ),
        ];
        let mut element = |w: &Written| {
            let dir = format!("{}/{}", w.kind, w.id);
            files.push(file(
                format!("{dir}/.librepcb-{}", w.kind),
                FILE_FORMAT.into(),
                lp,
            ));
            files.push(file(format!("{dir}/{}", w.file), w.text.clone().into_bytes(), lp));
        };
        let mut packages = Vec::new();
        let mut models = Vec::new();
        for (i, fp) in library.footprints.iter().enumerate() {
            let steps: Vec<(String, Vec<u8>)> = library
                .users(i)
                .next()
                .map(|u| &u.models)
                .into_iter()
                .flatten()
                .map(|m| library.models[*m].clone())
                .filter(|(n, _)| is_step(n))
                .collect();
            let (id, text) = write_package(fp, &steps);
            element(&Written {
                kind: "pkg",
                file: "package.lp",
                id: id.clone(),
                text,
            });
            for (n, b) in steps {
                models.push((format!("pkg/{id}/{}.step", model_id(&id, &n)), b));
            }
            packages.push(id);
        }
        let mut seeds = BTreeSet::new();
        for p in &library.parts {
            let r = &p.part.record;
            let mut seed = format!("{}|{}", r.manufacturer, r.mpn);
            if r.mpn.is_empty() || !seeds.insert(seed.clone()) {
                seed = format!("{seed}|{}", p.name);
            }
            let package = p
                .footprint
                .map(|i| (&library.footprints[i], packages[i].as_str()));
            for w in write_part(p, &seed, package) {
                element(&w);
            }
        }
        files.extend(models.into_iter().map(|(path, b)| file(path, b, "model/step")));
        files
    }
}

fn is_step(name: &str) -> bool {
    let n = name.to_lowercase();
    n.ends_with(".step") || n.ends_with(".stp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuids_are_stable_and_look_random() {
        let u = uuid("x");
        assert_eq!(u, uuid("x"));
        assert_ne!(u, uuid("y"));
        assert_eq!(u.len(), 36);
        assert_eq!(u.as_bytes()[14], b'4');
        assert!("89ab".contains(u.as_bytes()[19] as char));
    }

    #[test]
    fn identifiers_keep_to_the_allowed_characters() {
        assert_eq!(identifier("~{RESET}", "1"), "!RESET");
        assert_eq!(identifier("D+ [1]", "1"), "D+__1_");
        assert_eq!(identifier("~", "3"), "3");
    }
}
