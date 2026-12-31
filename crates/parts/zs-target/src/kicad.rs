//! KiCad footprint (`.kicad_mod`) and symbol (`.kicad_sym`) files, read into and written from `zs-ir`.
//! KiCad footprints use y down; the IR uses y up, so y flips on the way in and out. Symbol files use y up
//! and millimetres; the IR uses grid units of 1.27 mm.

use crate::library::Library;
use crate::{
    Capabilities, Evidence, Fidelity, File, Method, PartBundle, Profile, Target, common_losses, safe_name,
};
use zs_ir::*;
use zs_sexpr::Sexpr;

pub const FOOTPRINT_VERSION: &str = "20241229";
pub const SYMBOL_VERSION: &str = "20241209";
const GRID: f64 = 1.27;

fn layer(name: &str) -> Vec<Layer> {
    let side = if name.starts_with("B.") {
        Side::Bottom
    } else {
        Side::Top
    };
    let role = |s: &str| -> Option<Role> {
        Some(match s {
            "Cu" => Role::Copper,
            "Paste" => Role::Paste,
            "Mask" => Role::Mask,
            "SilkS" | "Silkscreen" => Role::Silkscreen,
            "Fab" => Role::Fabrication,
            "CrtYd" | "Courtyard" => Role::Courtyard,
            _ => return None,
        })
    };
    let (prefix, suffix) = name.split_once('.').unwrap_or(("", name));
    let Some(r) = role(suffix) else { return vec![] };
    match prefix {
        "*" => vec![
            Layer {
                role: r,
                side: Side::Top,
            },
            Layer {
                role: r,
                side: Side::Bottom,
            },
        ],
        "F&B" => vec![
            Layer {
                role: r,
                side: Side::Top,
            },
            Layer {
                role: r,
                side: Side::Bottom,
            },
        ],
        _ => vec![Layer { role: r, side }],
    }
}

fn layer_name(l: Layer) -> Option<&'static str> {
    Some(match (l.side, l.role) {
        (Side::Top, Role::Copper) => "F.Cu",
        (Side::Bottom, Role::Copper) => "B.Cu",
        (Side::Top, Role::Paste) => "F.Paste",
        (Side::Bottom, Role::Paste) => "B.Paste",
        (Side::Top, Role::Mask) => "F.Mask",
        (Side::Bottom, Role::Mask) => "B.Mask",
        (Side::Top, Role::Silkscreen) => "F.SilkS",
        (Side::Bottom, Role::Silkscreen) => "B.SilkS",
        (Side::Top, Role::Fabrication | Role::Assembly) => "F.Fab",
        (Side::Bottom, Role::Fabrication | Role::Assembly) => "B.Fab",
        (Side::Top, Role::Courtyard) => "F.CrtYd",
        (Side::Bottom, Role::Courtyard) => "B.CrtYd",
        (_, Role::Keepout) => return None,
    })
}

fn pt(s: &Sexpr, head: &str) -> Option<Pt> {
    let n = s.nums(head);
    Some(Pt::new(*n.first()?, -*n.get(1)?))
}

fn stroke_width(s: &Sexpr) -> f64 {
    s.get("stroke")
        .map(|st| st.nums("width"))
        .and_then(|w| w.first().copied())
        .or_else(|| s.nums("width").first().copied())
        .unwrap_or(0.12)
}

fn filled(s: &Sexpr) -> bool {
    s.get("fill").is_some_and(|f| {
        f.has_atom("solid")
            || f.has_atom("yes")
            || f.get("type")
                .is_some_and(|t| t.has_atom("background") || t.has_atom("outline"))
    })
}

/// Read a `.kicad_mod` file.
pub fn read_footprint(text: &str) -> Result<Footprint, String> {
    let s = zs_sexpr::parse(text).map_err(|e| e.to_string())?;
    if !matches!(s.head(), Some("footprint" | "module")) {
        return Err("not a footprint".into());
    }
    let mut fp = Footprint {
        ir: IR_VERSION,
        name: s.arg(0).unwrap_or_default().to_owned(),
        description: s
            .get("descr")
            .and_then(|d| d.arg(0))
            .unwrap_or_default()
            .to_owned(),
        pads: vec![],
        graphics: vec![],
        pin1: None,
        generator: None,
        models: s
            .all("model")
            .filter_map(|m| m.arg(0).map(str::to_owned))
            .collect(),
    };
    for c in s.args() {
        match c.head() {
            Some("pad") => {
                let number = c.arg(0).unwrap_or_default().to_owned();
                let kind = match c.arg(1) {
                    Some("smd") => PadKind::Smd,
                    Some("thru_hole") => PadKind::ThroughHole,
                    Some("np_thru_hole") => PadKind::NpThroughHole,
                    _ => PadKind::Connect,
                };
                let shape = match c.arg(2) {
                    Some("rect") => PadShape::Rect,
                    Some("roundrect") => PadShape::RoundRect {
                        ratio: c.nums("roundrect_rratio").first().copied().unwrap_or(0.25),
                    },
                    Some("circle") => PadShape::Circle,
                    Some("oval") => PadShape::Oval,
                    Some("trapezoid") => {
                        let d = c.nums("rect_delta");
                        PadShape::Trapezoid {
                            delta: Pt::new(*d.first().unwrap_or(&0.0), *d.get(1).unwrap_or(&0.0)),
                        }
                    }
                    Some("custom") => {
                        let points = c
                            .get("primitives")
                            .and_then(|p| p.get("gr_poly"))
                            .and_then(|g| g.get("pts"))
                            .map(|pts| {
                                pts.all("xy")
                                    .filter_map(|xy| Some(Pt::new(xy.argf(0)?, -xy.argf(1)?)))
                                    .collect()
                            })
                            .unwrap_or_default();
                        PadShape::Polygon { points }
                    }
                    _ => PadShape::Rect,
                };
                let at = c.nums("at");
                let size = c.nums("size");
                let layers = c
                    .get("layers")
                    .map(|l| l.args().iter().filter_map(Sexpr::text).flat_map(layer).collect())
                    .unwrap_or_default();
                // `(drill oval w h)` is as wide along x and as high along y as its two numbers say.
                let mut upright = false;
                let drill = c.get("drill").map(|d| {
                    let nums: Vec<f64> = d.args().iter().filter_map(Sexpr::f64).collect();
                    let w = *nums.first().unwrap_or(&0.0);
                    let h = nums.get(1).copied().unwrap_or(w);
                    upright = h > w;
                    Drill {
                        diameter: w.min(h),
                        slot: (d.has_atom("oval") && w != h).then_some(w.max(h)),
                        plated: kind != PadKind::NpThroughHole,
                    }
                });
                let pad = Pad {
                    number,
                    kind,
                    shape,
                    at: Pt::new(*at.first().unwrap_or(&0.0), -*at.get(1).unwrap_or(&0.0)),
                    size: Pt::new(*size.first().unwrap_or(&0.0), *size.get(1).unwrap_or(&0.0)),
                    rotation: *at.get(2).unwrap_or(&0.0),
                    layers,
                    drill: drill.filter(|d| d.diameter > 0.0),
                    mask_margin: c.nums("solder_mask_margin").first().copied(),
                    paste_margin: c.nums("solder_paste_margin").first().copied(),
                };
                fp.pads.push(if upright { pad.quarter_turned() } else { pad });
            }
            Some(h @ ("fp_line" | "fp_rect" | "fp_circle" | "fp_arc" | "fp_poly")) => {
                let Some(l) = c
                    .get("layer")
                    .and_then(|l| l.arg(0))
                    .map(layer)
                    .and_then(|v| v.first().copied())
                else {
                    continue;
                };
                let width = stroke_width(c);
                let g = match h {
                    "fp_line" => pt(c, "start")
                        .zip(pt(c, "end"))
                        .map(|(a, b)| Graphic::Line { a, b, width }),
                    "fp_rect" => pt(c, "start").zip(pt(c, "end")).map(|(a, b)| Graphic::Rect {
                        a,
                        b,
                        width,
                        fill: filled(c),
                    }),
                    "fp_circle" => pt(c, "center")
                        .zip(pt(c, "end"))
                        .map(|(center, e)| Graphic::Circle {
                            center,
                            radius: center.dist(e),
                            width,
                            fill: filled(c),
                        }),
                    "fp_arc" => match (pt(c, "start"), pt(c, "mid"), pt(c, "end")) {
                        (Some(start), Some(mid), Some(end)) => Some(Graphic::Arc {
                            start,
                            mid,
                            end,
                            width,
                        }),
                        _ => None,
                    },
                    _ => c.get("pts").map(|pts| Graphic::Poly {
                        points: pts
                            .all("xy")
                            .filter_map(|xy| Some(Pt::new(xy.argf(0)?, -xy.argf(1)?)))
                            .collect(),
                        width,
                        fill: filled(c),
                    }),
                };
                if let Some(graphic) = g {
                    fp.graphics.push(Drawn { layer: l, graphic });
                }
            }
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

fn xy(head: &str, p: Pt) -> Sexpr {
    Sexpr::list(head, vec![Sexpr::num(p.x), Sexpr::num(-p.y)])
}

fn stroke(width: f64) -> Sexpr {
    Sexpr::list(
        "stroke",
        vec![
            Sexpr::list("width", vec![Sexpr::num(width)]),
            Sexpr::list("type", vec![Sexpr::atom("solid")]),
        ],
    )
}

fn lyr(l: Layer) -> Option<Sexpr> {
    Some(Sexpr::list("layer", vec![Sexpr::str(layer_name(l)?)]))
}

fn text_prop(name: &str, value: &str, at: Pt, layer: &str, hide: bool) -> Sexpr {
    let mut items = vec![
        Sexpr::str(name),
        Sexpr::str(value),
        Sexpr::list("at", vec![Sexpr::num(at.x), Sexpr::num(-at.y), Sexpr::num(0.0)]),
        Sexpr::list("layer", vec![Sexpr::str(layer)]),
    ];
    if hide {
        items.push(Sexpr::list("hide", vec![Sexpr::atom("yes")]));
    }
    items.push(Sexpr::list(
        "effects",
        vec![Sexpr::list(
            "font",
            vec![
                Sexpr::list("size", vec![Sexpr::num(1.0), Sexpr::num(1.0)]),
                Sexpr::list("thickness", vec![Sexpr::num(0.15)]),
            ],
        )],
    ));
    Sexpr::list("property", items)
}

/// Write a `.kicad_mod` file.
pub fn write_footprint(fp: &Footprint, record: Option<&PartRecord>) -> String {
    let (lo, hi) = fp.bbox();
    let mut items = vec![
        Sexpr::str(&fp.name),
        Sexpr::list("version", vec![Sexpr::atom(FOOTPRINT_VERSION)]),
        Sexpr::list("generator", vec![Sexpr::str("zapsourcing")]),
        Sexpr::list("layer", vec![Sexpr::str("F.Cu")]),
        text_prop("Reference", "REF**", Pt::new(0.0, hi.y + 1.0), "F.SilkS", false),
        text_prop("Value", &fp.name, Pt::new(0.0, lo.y - 1.0), "F.Fab", false),
    ];
    if !fp.description.is_empty() {
        items.push(Sexpr::list("descr", vec![Sexpr::str(&fp.description)]));
    }
    if let Some(r) = record
        && let Some(d) = &r.datasheet
    {
        items.push(text_prop("Datasheet", d, Pt::new(0.0, 0.0), "F.Fab", true));
    }
    let smd = fp.pads.iter().all(|p| p.kind == PadKind::Smd);
    items.push(Sexpr::list(
        "attr",
        vec![Sexpr::atom(if smd { "smd" } else { "through_hole" })],
    ));
    for d in &fp.graphics {
        let Some(l) = lyr(d.layer) else { continue };
        let g = match &d.graphic {
            Graphic::Line { a, b, width } => {
                Sexpr::list("fp_line", vec![xy("start", *a), xy("end", *b), stroke(*width), l])
            }
            Graphic::Rect { a, b, width, fill } => Sexpr::list(
                "fp_rect",
                vec![
                    xy("start", *a),
                    xy("end", *b),
                    stroke(*width),
                    Sexpr::list("fill", vec![Sexpr::atom(if *fill { "yes" } else { "no" })]),
                    l,
                ],
            ),
            Graphic::Circle {
                center,
                radius,
                width,
                fill,
            } => Sexpr::list(
                "fp_circle",
                vec![
                    xy("center", *center),
                    xy("end", Pt::new(center.x + radius, center.y)),
                    stroke(*width),
                    Sexpr::list("fill", vec![Sexpr::atom(if *fill { "yes" } else { "no" })]),
                    l,
                ],
            ),
            Graphic::Arc {
                start,
                mid,
                end,
                width,
            } => Sexpr::list(
                "fp_arc",
                vec![
                    xy("start", *start),
                    xy("mid", *mid),
                    xy("end", *end),
                    stroke(*width),
                    l,
                ],
            ),
            Graphic::Poly { points, width, fill } => Sexpr::list(
                "fp_poly",
                vec![
                    Sexpr::list("pts", points.iter().map(|p| xy("xy", *p)).collect()),
                    stroke(*width),
                    Sexpr::list("fill", vec![Sexpr::atom(if *fill { "yes" } else { "no" })]),
                    l,
                ],
            ),
            Graphic::Text { at, text, size } => Sexpr::list(
                "fp_text",
                vec![
                    Sexpr::atom("user"),
                    Sexpr::str(text),
                    Sexpr::list("at", vec![Sexpr::num(at.x), Sexpr::num(-at.y)]),
                    l,
                    Sexpr::list(
                        "effects",
                        vec![Sexpr::list(
                            "font",
                            vec![Sexpr::list("size", vec![Sexpr::num(*size), Sexpr::num(*size)])],
                        )],
                    ),
                ],
            ),
        };
        items.push(g);
    }
    for p in &fp.pads {
        let kind = match p.kind {
            PadKind::Smd => "smd",
            PadKind::ThroughHole => "thru_hole",
            PadKind::NpThroughHole => "np_thru_hole",
            PadKind::Connect => "connect",
        };
        let shape = match p.shape {
            PadShape::Rect => "rect",
            PadShape::RoundRect { .. } => "roundrect",
            PadShape::Circle => "circle",
            PadShape::Oval => "oval",
            PadShape::Trapezoid { .. } => "trapezoid",
            PadShape::Polygon { .. } => "custom",
        };
        let mut at = vec![Sexpr::num(p.at.x), Sexpr::num(-p.at.y)];
        if p.rotation != 0.0 {
            at.push(Sexpr::num(p.rotation));
        }
        let mut v = vec![
            Sexpr::str(&p.number),
            Sexpr::atom(kind),
            Sexpr::atom(shape),
            Sexpr::list("at", at),
            Sexpr::list("size", vec![Sexpr::num(p.size.x), Sexpr::num(p.size.y)]),
        ];
        if let Some(d) = p.drill {
            let mut dv = Vec::new();
            if let Some(slot) = d.slot {
                dv.push(Sexpr::atom("oval"));
                dv.push(Sexpr::num(slot));
                dv.push(Sexpr::num(d.diameter));
            } else {
                dv.push(Sexpr::num(d.diameter));
            }
            v.push(Sexpr::list("drill", dv));
        }
        let mut names: Vec<&str> = Vec::new();
        let tops = |r: Role| {
            p.layers.contains(&Layer {
                role: r,
                side: Side::Top,
            })
        };
        let bots = |r: Role| {
            p.layers.contains(&Layer {
                role: r,
                side: Side::Bottom,
            })
        };
        for r in [Role::Copper, Role::Mask, Role::Paste] {
            let suffix = match r {
                Role::Copper => "Cu",
                Role::Paste => "Paste",
                _ => "Mask",
            };
            match (tops(r), bots(r)) {
                (true, true) => names.push(match suffix {
                    "Cu" => "*.Cu",
                    "Paste" => "*.Paste",
                    _ => "*.Mask",
                }),
                (true, false) => names.push(match suffix {
                    "Cu" => "F.Cu",
                    "Paste" => "F.Paste",
                    _ => "F.Mask",
                }),
                (false, true) => names.push(match suffix {
                    "Cu" => "B.Cu",
                    "Paste" => "B.Paste",
                    _ => "B.Mask",
                }),
                _ => {}
            }
        }
        v.push(Sexpr::list("layers", names.into_iter().map(Sexpr::str).collect()));
        match &p.shape {
            PadShape::RoundRect { ratio } => {
                v.push(Sexpr::list("roundrect_rratio", vec![Sexpr::num(*ratio)]))
            }
            PadShape::Trapezoid { delta } => v.push(Sexpr::list(
                "rect_delta",
                vec![Sexpr::num(delta.x), Sexpr::num(delta.y)],
            )),
            PadShape::Polygon { points } => {
                v.push(Sexpr::list(
                    "options",
                    vec![
                        Sexpr::list("clearance", vec![Sexpr::atom("outline")]),
                        Sexpr::list("anchor", vec![Sexpr::atom("rect")]),
                    ],
                ));
                v.push(Sexpr::list(
                    "primitives",
                    vec![Sexpr::list(
                        "gr_poly",
                        vec![
                            Sexpr::list("pts", points.iter().map(|q| xy("xy", *q)).collect()),
                            Sexpr::list("width", vec![Sexpr::num(0.0)]),
                            Sexpr::list("fill", vec![Sexpr::atom("yes")]),
                        ],
                    )],
                ));
            }
            _ => {}
        }
        if let Some(m) = p.mask_margin {
            v.push(Sexpr::list("solder_mask_margin", vec![Sexpr::num(m)]));
        }
        if let Some(m) = p.paste_margin {
            v.push(Sexpr::list("solder_paste_margin", vec![Sexpr::num(m)]));
        }
        items.push(Sexpr::list("pad", v));
    }
    for m in &fp.models {
        items.push(Sexpr::list(
            "model",
            vec![
                Sexpr::str(m),
                Sexpr::list(
                    "offset",
                    vec![Sexpr::list(
                        "xyz",
                        vec![Sexpr::num(0.0), Sexpr::num(0.0), Sexpr::num(0.0)],
                    )],
                ),
                Sexpr::list(
                    "scale",
                    vec![Sexpr::list(
                        "xyz",
                        vec![Sexpr::num(1.0), Sexpr::num(1.0), Sexpr::num(1.0)],
                    )],
                ),
                Sexpr::list(
                    "rotate",
                    vec![Sexpr::list(
                        "xyz",
                        vec![Sexpr::num(0.0), Sexpr::num(0.0), Sexpr::num(0.0)],
                    )],
                ),
            ],
        ));
    }
    Sexpr::list("footprint", items).to_pretty()
}

fn pin_type(s: &str) -> PinType {
    match s {
        "input" => PinType::Input,
        "output" => PinType::Output,
        "bidirectional" => PinType::Bidirectional,
        "tri_state" => PinType::TriState,
        "passive" => PinType::Passive,
        "power_in" => PinType::PowerIn,
        "power_out" => PinType::PowerOut,
        "open_collector" => PinType::OpenCollector,
        "open_emitter" => PinType::OpenEmitter,
        "no_connect" => PinType::NoConnect,
        "free" => PinType::Free,
        _ => PinType::Unspecified,
    }
}

pub fn pin_type_name(t: PinType) -> &'static str {
    match t {
        PinType::Input => "input",
        PinType::Output => "output",
        PinType::Bidirectional => "bidirectional",
        PinType::TriState => "tri_state",
        PinType::Passive => "passive",
        PinType::PowerIn => "power_in",
        PinType::PowerOut => "power_out",
        PinType::OpenCollector => "open_collector",
        PinType::OpenEmitter => "open_emitter",
        PinType::NoConnect => "no_connect",
        PinType::Free => "free",
        PinType::Unspecified => "unspecified",
    }
}

fn direction(rot: f64) -> Direction {
    match ((rot.round() as i64 % 360) + 360) % 360 {
        90 => Direction::Up,
        180 => Direction::Left,
        270 => Direction::Down,
        _ => Direction::Right,
    }
}

fn rotation(d: Direction) -> f64 {
    match d {
        Direction::Right => 0.0,
        Direction::Up => 90.0,
        Direction::Left => 180.0,
        Direction::Down => 270.0,
    }
}

fn sym_pt(s: &Sexpr, head: &str) -> Option<Pt> {
    let n = s.nums(head);
    Some(Pt::new(*n.first()? / GRID, *n.get(1)? / GRID))
}

fn body_graphics(unit: &Sexpr) -> Vec<Graphic> {
    let mut out = Vec::new();
    for c in unit.args() {
        let width = stroke_width(c) / GRID;
        match c.head() {
            Some("rectangle") => {
                if let (Some(a), Some(b)) = (sym_pt(c, "start"), sym_pt(c, "end")) {
                    out.push(Graphic::Rect {
                        a,
                        b,
                        width,
                        fill: filled(c),
                    });
                }
            }
            Some("polyline") => {
                if let Some(pts) = c.get("pts") {
                    let points: Vec<Pt> = pts
                        .all("xy")
                        .filter_map(|xy| Some(Pt::new(xy.argf(0)? / GRID, xy.argf(1)? / GRID)))
                        .collect();
                    out.push(Graphic::Poly {
                        points,
                        width,
                        fill: filled(c),
                    });
                }
            }
            Some("circle") => {
                if let Some(center) = sym_pt(c, "center") {
                    let r = c.nums("radius").first().copied().unwrap_or(0.0) / GRID;
                    out.push(Graphic::Circle {
                        center,
                        radius: r,
                        width,
                        fill: filled(c),
                    });
                }
            }
            Some("arc") => {
                if let (Some(start), Some(mid), Some(end)) =
                    (sym_pt(c, "start"), sym_pt(c, "mid"), sym_pt(c, "end"))
                {
                    out.push(Graphic::Arc {
                        start,
                        mid,
                        end,
                        width,
                    });
                }
            }
            Some("text") => {
                if let (Some(t), Some(at)) = (c.arg(0), sym_pt(c, "at")) {
                    out.push(Graphic::Text {
                        at,
                        text: t.to_owned(),
                        size: 1.0,
                    });
                }
            }
            _ => {}
        }
    }
    out
}

fn pins(unit: &Sexpr) -> Vec<Pin> {
    unit.all("pin")
        .map(|p| {
            let at = p.nums("at");
            Pin {
                number: p
                    .get("number")
                    .and_then(|n| n.arg(0))
                    .unwrap_or_default()
                    .to_owned(),
                name: p
                    .get("name")
                    .and_then(|n| n.arg(0))
                    .unwrap_or_default()
                    .to_owned(),
                pin_type: pin_type(p.arg(0).unwrap_or("")),
                at: Pt::new(
                    *at.first().unwrap_or(&0.0) / GRID,
                    *at.get(1).unwrap_or(&0.0) / GRID,
                ),
                direction: direction(*at.get(2).unwrap_or(&0.0)),
                length: p.nums("length").first().copied().unwrap_or(2.54) / GRID,
                hidden: p.has_atom("hide") || p.get("hide").is_some_and(|h| h.has_atom("yes")),
                alternates: p
                    .all("alternate")
                    .map(|a| AltFunction {
                        name: a.arg(0).unwrap_or_default().to_owned(),
                        pin_type: pin_type(a.arg(1).unwrap_or("")),
                    })
                    .collect(),
            }
        })
        .collect()
}

fn property<'a>(sym: &'a Sexpr, name: &str) -> Option<&'a str> {
    sym.all("property")
        .find(|p| p.arg(0) == Some(name))
        .and_then(|p| p.arg(1))
}

/// Read a symbol from a `.kicad_sym` library: the named symbol, or the last one; `extends` is resolved
/// against a base symbol in the same file.
pub fn read_symbol(text: &str, name: Option<&str>) -> Result<Symbol, String> {
    let lib = zs_sexpr::parse(text).map_err(|e| e.to_string())?;
    let all: Vec<&Sexpr> = lib.all("symbol").collect();
    let sym = match name {
        Some(n) => all.iter().find(|s| s.arg(0) == Some(n)).copied(),
        None => all.last().copied(),
    }
    .ok_or("no symbol")?;
    let base = sym
        .get("extends")
        .and_then(|e| e.arg(0))
        .and_then(|b| all.iter().find(|s| s.arg(0) == Some(b)).copied());
    let graphic_source = base.unwrap_or(sym);
    let sym_name = sym.arg(0).unwrap_or_default();
    let base_name = graphic_source.arg(0).unwrap_or_default();
    let mut common_body = Vec::new();
    let mut common_pins = Vec::new();
    let mut units: Vec<(u32, SymbolUnit)> = Vec::new();
    for sub in graphic_source.all("symbol") {
        let sub_name = sub.arg(0).unwrap_or_default();
        let suffix = sub_name
            .strip_prefix(base_name)
            .unwrap_or(sub_name)
            .trim_start_matches('_');
        let mut parts = suffix.split('_');
        let unit: u32 = parts.next().and_then(|u| u.parse().ok()).unwrap_or(0);
        let style: u32 = parts.next().and_then(|u| u.parse().ok()).unwrap_or(1);
        let body = body_graphics(sub);
        let ps = pins(sub);
        if unit == 0 {
            if style <= 1 {
                common_body.extend(body);
                common_pins.extend(ps);
            }
            continue;
        }
        let entry = match units.iter_mut().find(|(u, _)| *u == unit) {
            Some((_, e)) => e,
            None => {
                units.push((
                    unit,
                    SymbolUnit {
                        name: format!("{}", (b'A' + (unit as u8 - 1).min(25)) as char),
                        body: vec![],
                        pins: vec![],
                        alternate_body: None,
                    },
                ));
                &mut units.last_mut().expect("pushed").1
            }
        };
        if style == 2 {
            entry.alternate_body = Some(body);
        } else {
            entry.body.extend(body);
            entry.pins.extend(ps);
        }
    }
    units.sort_by_key(|(u, _)| *u);
    let mut units: Vec<SymbolUnit> = units.into_iter().map(|(_, u)| u).collect();
    if units.is_empty() {
        units.push(SymbolUnit {
            name: "A".into(),
            body: vec![],
            pins: vec![],
            alternate_body: None,
        });
    }
    for u in &mut units {
        let mut b = common_body.clone();
        b.extend(std::mem::take(&mut u.body));
        u.body = b;
        let mut p = common_pins.clone();
        p.extend(std::mem::take(&mut u.pins));
        u.pins = p;
    }
    let get = |n: &str| {
        property(sym, n)
            .or_else(|| property(graphic_source, n))
            .unwrap_or_default()
            .to_owned()
    };
    Ok(Symbol {
        ir: IR_VERSION,
        name: sym_name.to_owned(),
        reference: get("Reference"),
        value: get("Value"),
        description: get("Description"),
        units,
    })
}

fn sxy(head: &str, p: Pt) -> Sexpr {
    Sexpr::list(head, vec![Sexpr::num(p.x * GRID), Sexpr::num(p.y * GRID)])
}

fn sym_stroke(width: f64) -> Sexpr {
    Sexpr::list(
        "stroke",
        vec![
            Sexpr::list("width", vec![Sexpr::num(width * GRID)]),
            Sexpr::list("type", vec![Sexpr::atom("default")]),
        ],
    )
}

fn sym_fill(fill: bool) -> Sexpr {
    Sexpr::list(
        "fill",
        vec![Sexpr::list(
            "type",
            vec![Sexpr::atom(if fill { "background" } else { "none" })],
        )],
    )
}

fn sym_graphic(g: &Graphic) -> Sexpr {
    match g {
        Graphic::Rect { a, b, width, fill } => Sexpr::list(
            "rectangle",
            vec![
                sxy("start", *a),
                sxy("end", *b),
                sym_stroke(*width),
                sym_fill(*fill),
            ],
        ),
        Graphic::Line { a, b, width } => Sexpr::list(
            "polyline",
            vec![
                Sexpr::list("pts", vec![sxy("xy", *a), sxy("xy", *b)]),
                sym_stroke(*width),
                sym_fill(false),
            ],
        ),
        Graphic::Poly { points, width, fill } => Sexpr::list(
            "polyline",
            vec![
                Sexpr::list("pts", points.iter().map(|p| sxy("xy", *p)).collect()),
                sym_stroke(*width),
                sym_fill(*fill),
            ],
        ),
        Graphic::Circle {
            center,
            radius,
            width,
            fill,
        } => Sexpr::list(
            "circle",
            vec![
                sxy("center", *center),
                Sexpr::list("radius", vec![Sexpr::num(radius * GRID)]),
                sym_stroke(*width),
                sym_fill(*fill),
            ],
        ),
        Graphic::Arc {
            start,
            mid,
            end,
            width,
        } => Sexpr::list(
            "arc",
            vec![
                sxy("start", *start),
                sxy("mid", *mid),
                sxy("end", *end),
                sym_stroke(*width),
                sym_fill(false),
            ],
        ),
        Graphic::Text { at, text, .. } => Sexpr::list(
            "text",
            vec![
                Sexpr::str(text),
                Sexpr::list(
                    "at",
                    vec![Sexpr::num(at.x * GRID), Sexpr::num(at.y * GRID), Sexpr::num(0.0)],
                ),
                Sexpr::list(
                    "effects",
                    vec![Sexpr::list(
                        "font",
                        vec![Sexpr::list("size", vec![Sexpr::num(1.27), Sexpr::num(1.27)])],
                    )],
                ),
            ],
        ),
    }
}

fn sym_prop(name: &str, value: &str, hide: bool) -> Sexpr {
    let mut v = vec![
        Sexpr::str(name),
        Sexpr::str(value),
        Sexpr::list("at", vec![Sexpr::num(0.0), Sexpr::num(0.0), Sexpr::num(0.0)]),
    ];
    let mut eff = vec![Sexpr::list(
        "font",
        vec![Sexpr::list("size", vec![Sexpr::num(1.27), Sexpr::num(1.27)])],
    )];
    if hide {
        eff.push(Sexpr::list("hide", vec![Sexpr::atom("yes")]));
    }
    v.push(Sexpr::list("effects", eff));
    Sexpr::list("property", v)
}

/// KiCad's escapes for characters a library item name may not contain.
fn item_name(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '/' => out.push_str("{slash}"),
            '\\' => out.push_str("{backslash}"),
            ':' => out.push_str("{colon}"),
            '<' => out.push_str("{lt}"),
            '>' => out.push_str("{gt}"),
            '"' => out.push_str("{dblquote}"),
            c => out.push(c),
        }
    }
    out
}

/// Write a symbol library holding one symbol, with the part record as properties.
pub fn write_symbol(sym: &Symbol, record: &PartRecord, footprint: Option<&str>, profile: &Profile) -> String {
    let name = if profile.naming == "mpn" && !record.mpn.is_empty() {
        &record.mpn
    } else {
        &sym.name
    };
    symbol_library(vec![symbol_item(name, sym, record, footprint, profile)])
}

pub(crate) fn symbol_library(symbols: Vec<Sexpr>) -> String {
    let mut items = vec![
        Sexpr::list("version", vec![Sexpr::atom(SYMBOL_VERSION)]),
        Sexpr::list("generator", vec![Sexpr::str("zapsourcing")]),
    ];
    items.extend(symbols);
    Sexpr::list("kicad_symbol_lib", items).to_pretty()
}

pub(crate) fn symbol_item(
    name: &str,
    sym: &Symbol,
    record: &PartRecord,
    footprint: Option<&str>,
    profile: &Profile,
) -> Sexpr {
    let plain_name = name;
    let name = item_name(name);
    let mut items = vec![
        Sexpr::str(&name),
        Sexpr::list("exclude_from_sim", vec![Sexpr::atom("no")]),
        Sexpr::list("in_bom", vec![Sexpr::atom("yes")]),
        Sexpr::list("on_board", vec![Sexpr::atom("yes")]),
        sym_prop(
            "Reference",
            if sym.reference.is_empty() {
                &record.reference
            } else {
                &sym.reference
            },
            false,
        ),
        sym_prop(
            "Value",
            if record.value.is_empty() {
                plain_name
            } else {
                &record.value
            },
            false,
        ),
        sym_prop("Footprint", footprint.unwrap_or(""), true),
        sym_prop("Datasheet", record.datasheet.as_deref().unwrap_or("~"), true),
        sym_prop(
            "Description",
            if record.description.is_empty() {
                &sym.description
            } else {
                &record.description
            },
            true,
        ),
    ];
    if !record.mpn.is_empty() {
        items.push(sym_prop("MPN", &record.mpn, true));
        items.push(sym_prop("Manufacturer", &record.manufacturer, true));
    }
    for (dist, code) in &record.orderables {
        let field = if dist == "lcsc" || dist == "jlcpcb" {
            profile.lcsc_field.as_str()
        } else {
            dist.as_str()
        };
        items.push(sym_prop(field, code, true));
    }
    if !record.licence.is_empty() {
        items.push(sym_prop("Licence", &record.licence, true));
    }
    for (i, u) in sym.units.iter().enumerate() {
        let mut v = vec![Sexpr::str(format!("{name}_{}_1", i + 1))];
        v.extend(u.body.iter().map(sym_graphic));
        for p in &u.pins {
            let mut pv = vec![
                Sexpr::atom(pin_type_name(p.pin_type)),
                Sexpr::atom("line"),
                Sexpr::list(
                    "at",
                    vec![
                        Sexpr::num(p.at.x * GRID),
                        Sexpr::num(p.at.y * GRID),
                        Sexpr::num(rotation(p.direction)),
                    ],
                ),
                Sexpr::list("length", vec![Sexpr::num(p.length * GRID)]),
            ];
            if p.hidden {
                pv.push(Sexpr::list("hide", vec![Sexpr::atom("yes")]));
            }
            let font = || {
                Sexpr::list(
                    "effects",
                    vec![Sexpr::list(
                        "font",
                        vec![Sexpr::list("size", vec![Sexpr::num(1.27), Sexpr::num(1.27)])],
                    )],
                )
            };
            pv.push(Sexpr::list("name", vec![Sexpr::str(&p.name), font()]));
            pv.push(Sexpr::list("number", vec![Sexpr::str(&p.number), font()]));
            for a in &p.alternates {
                pv.push(Sexpr::list(
                    "alternate",
                    vec![
                        Sexpr::str(&a.name),
                        Sexpr::atom(pin_type_name(a.pin_type)),
                        Sexpr::atom("line"),
                    ],
                ));
            }
            v.push(Sexpr::list("pin", pv));
        }
        items.push(Sexpr::list("symbol", v));
        if let Some(alt) = &u.alternate_body {
            let mut v = vec![Sexpr::str(format!("{name}_{}_2", i + 1))];
            v.extend(alt.iter().map(sym_graphic));
            items.push(Sexpr::list("symbol", v));
        }
    }
    Sexpr::list("symbol", items)
}

pub struct KicadTarget;

impl Target for KicadTarget {
    fn id(&self) -> &'static str {
        "kicad"
    }
    fn label(&self) -> &'static str {
        "KiCad"
    }
    fn format(&self) -> &'static str {
        "KiCad 9/10 (footprint 20241229, symbol 20241209)"
    }
    fn evidence(&self) -> Vec<Evidence> {
        vec![
            Evidence::new(Method::RoundTrip, "KiCad library footprints and symbols"),
            Evidence::new(Method::Golden, "six reference parts"),
            Evidence::new(Method::Tool, "kicad-cli 10.0.9 fp and sym upgrade"),
        ]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            custom_pads: true,
            alternate_pins: true,
            parametric: false,
            models: vec!["step".into(), "wrl".into()],
        }
    }
    fn plan(&self, part: &PartBundle, _profile: &Profile) -> Fidelity {
        let mut f = common_losses(part, "KiCad");
        if let Some(fp) = &part.footprint
            && fp.graphics.iter().any(|d| d.layer.role == Role::Keepout)
        {
            f.lose(
                "keepout",
                &fp.name,
                "keepout outlines are not written as footprint graphics",
            );
        }
        f
    }
    fn write_library(&self, library: &Library, profile: &Profile) -> Vec<File> {
        let lib = safe_name(&profile.library);
        let mut files = Vec::new();
        for (i, fp) in library.footprints.iter().enumerate() {
            let users: Vec<_> = library.users(i).collect();
            let mut fp = fp.clone();
            fp.models = users
                .first()
                .map(|u| &u.models)
                .into_iter()
                .flatten()
                .map(|m| format!("${{KIPRJMOD}}/{lib}.3dshapes/{}", library.models[*m].0))
                .collect();
            if let Some(g) = &fp.generator {
                fp.description = format!(
                    "{} [generated by {}@{} {}]",
                    fp.description, g.name, g.version, g.params
                );
            }
            // A shared footprint belongs to no single part, so it carries no datasheet.
            let record = match users[..] {
                [only] => Some(&only.part.record),
                _ => None,
            };
            files.push(File {
                path: format!("{lib}.pretty/{}.kicad_mod", fp.name),
                media_type: "application/x-kicad-footprint".into(),
                bytes: write_footprint(&fp, record).into_bytes(),
            });
        }
        let symbols: Vec<Sexpr> = library
            .parts
            .iter()
            .filter_map(|p| {
                let fp = p
                    .footprint
                    .map(|i| format!("{lib}:{}", library.footprints[i].name));
                let sym = p.part.symbol.as_ref()?;
                Some(symbol_item(&p.name, sym, &p.part.record, fp.as_deref(), profile))
            })
            .collect();
        if !symbols.is_empty() {
            files.push(File {
                path: format!("{lib}.kicad_sym"),
                media_type: "application/x-kicad-symbol".into(),
                bytes: symbol_library(symbols).into_bytes(),
            });
        }
        for (name, bytes) in &library.models {
            files.push(File {
                path: format!("{lib}.3dshapes/{name}"),
                media_type: "model/step".into(),
                bytes: bytes.clone(),
            });
        }
        files
    }
}

#[cfg(test)]
mod tests;
