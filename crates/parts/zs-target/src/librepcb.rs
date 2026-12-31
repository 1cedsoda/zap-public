//! LibrePCB library elements read into `zs-ir`: a package's default footprint, and a device with its
//! component and symbols as a symbol plus pin map. LibrePCB uses millimetres with y up, like the IR.
//! Pad corner radii are relative (0..1 of half the shorter side), so the IR ratio is half of it.

use std::collections::HashMap;
use zs_ir::geom::{self, Vertex};
use zs_ir::*;
use zs_sexpr::Sexpr;

mod write;
pub use write::LibrePcbTarget;
const GRID: f64 = 1.27;

fn layer(name: &str) -> Option<Layer> {
    let (side, rest) = match name.split_once('_') {
        Some(("top", r)) => (Side::Top, r),
        Some(("bot", r)) => (Side::Bottom, r),
        _ => return None,
    };
    let role = match rest {
        "legend" => Role::Silkscreen,
        "documentation" => Role::Fabrication,
        "package_outlines" => Role::Assembly,
        "courtyard" => Role::Courtyard,
        "copper" | "cu" => Role::Copper,
        "stop_mask" => Role::Mask,
        "solder_paste" => Role::Paste,
        _ => return None,
    };
    Some(Layer { role, side })
}

fn pos(s: &Sexpr) -> Option<Pt> {
    let n = s.nums("position");
    Some(Pt::new(*n.first()?, *n.get(1)?))
}

fn outline(s: &Sexpr) -> Vec<Vertex> {
    s.all("vertex")
        .filter_map(|v| {
            Some(Vertex {
                at: pos(v)?,
                curve: v.nums("angle").first().copied().unwrap_or(0.0),
            })
        })
        .collect()
}

fn vertices(s: &Sexpr) -> Vec<Pt> {
    geom::flatten(&outline(s), false)
}

/// A drawn path. Only one that returns to its first vertex encloses an area; courtyards and package
/// outlines are areas either way.
fn path(s: &Sexpr, layer: Layer) -> Vec<Graphic> {
    let width = s.nums("width").first().copied().unwrap_or(0.0);
    let fill = s.get("fill").and_then(|x| x.arg(0)) == Some("true");
    let mut v = outline(s);
    let returns = v.len() > 2 && v[0].at.dist(v[v.len() - 1].at) < 1e-6;
    if returns {
        v.pop();
    }
    if returns || fill || matches!(layer.role, Role::Courtyard | Role::Assembly) {
        return vec![Graphic::Poly {
            points: geom::flatten(&v, true),
            width,
            fill,
        }];
    }
    v.windows(2)
        .map(|w| match w[0].curve {
            0.0 => Graphic::Line {
                a: w[0].at,
                b: w[1].at,
                width,
            },
            curve => Graphic::Arc {
                start: w[0].at,
                mid: geom::arc_mid(w[0].at, w[1].at, curve),
                end: w[1].at,
                width,
            },
        })
        .collect()
}

/// The bore of a hole and, for a slot, its ends.
fn bore(h: &Sexpr) -> (f64, Vec<Pt>) {
    (
        h.nums("diameter").first().copied().unwrap_or(0.0),
        h.all("vertex").filter_map(pos).collect(),
    )
}

pub fn read_package(text: &str) -> Result<Footprint, String> {
    let s = zs_sexpr::parse(text).map_err(|e| e.to_string())?;
    if s.head() != Some("librepcb_package") {
        return Err("not a LibrePCB package".into());
    }
    let names: HashMap<&str, &str> = s
        .all("pad")
        .filter_map(|p| Some((p.arg(0)?, p.get("name")?.arg(0)?)))
        .collect();
    let fp_node = s.all("footprint").next().ok_or("package has no footprint")?;
    let mut fp = Footprint {
        ir: IR_VERSION,
        name: s
            .get("name")
            .and_then(|n| n.arg(0))
            .unwrap_or_default()
            .to_owned(),
        description: s
            .get("description")
            .and_then(|d| d.arg(0))
            .unwrap_or_default()
            .lines()
            .next()
            .unwrap_or("")
            .to_owned(),
        pads: vec![],
        graphics: vec![],
        pin1: None,
        generator: None,
        models: vec![],
    };
    for c in fp_node.args() {
        match c.head() {
            Some("pad") => {
                let side = if c.get("side").and_then(|x| x.arg(0)) == Some("bottom") {
                    Side::Bottom
                } else {
                    Side::Top
                };
                let number = c
                    .get("package_pad")
                    .and_then(|p| p.arg(0))
                    .and_then(|u| names.get(u))
                    .copied()
                    .unwrap_or("")
                    .to_owned();
                let size = c.nums("size");
                let size = Pt::new(*size.first().unwrap_or(&0.0), *size.get(1).unwrap_or(&0.0));
                let radius = c.nums("radius").first().copied().unwrap_or(0.0);
                let shape = match c.get("shape").and_then(|x| x.arg(0)) {
                    Some("roundrect") if radius >= 1.0 && (size.x - size.y).abs() < 1e-9 => PadShape::Circle,
                    Some("roundrect") if radius >= 1.0 => PadShape::Oval,
                    Some("roundrect") if radius > 0.0 => PadShape::RoundRect { ratio: radius / 2.0 },
                    Some("octagon") => PadShape::Polygon {
                        points: octagon(size),
                    },
                    Some("custom") => PadShape::Polygon { points: vertices(c) },
                    _ => PadShape::Rect,
                };
                let hole = c.get("hole");
                let ends = hole.map(bore);
                let drill = ends.as_ref().map(|(diameter, ends)| Drill {
                    diameter: *diameter,
                    slot: match ends[..] {
                        [a, b] => Some(a.dist(b) + diameter),
                        _ => None,
                    },
                    plated: true,
                });
                let mask = c.get("stop_mask");
                let masked = mask.and_then(|x| x.arg(0)) != Some("off");
                let mut layers = vec![Layer {
                    role: Role::Copper,
                    side,
                }];
                if hole.is_some() {
                    layers = vec![
                        Layer::top(Role::Copper),
                        Layer {
                            role: Role::Copper,
                            side: Side::Bottom,
                        },
                        Layer::top(Role::Mask),
                        Layer {
                            role: Role::Mask,
                            side: Side::Bottom,
                        },
                    ];
                } else {
                    layers.push(Layer {
                        role: Role::Mask,
                        side,
                    });
                    if c.get("solder_paste").and_then(|x| x.arg(0)) != Some("off") {
                        layers.push(Layer {
                            role: Role::Paste,
                            side,
                        });
                    }
                }
                layers.retain(|l| masked || l.role != Role::Mask);
                let pad = Pad {
                    number,
                    kind: if hole.is_some() {
                        PadKind::ThroughHole
                    } else {
                        PadKind::Smd
                    },
                    shape,
                    at: pos(c).unwrap_or(Pt::new(0.0, 0.0)),
                    size,
                    rotation: c.nums("rotation").first().copied().unwrap_or(0.0),
                    layers,
                    drill,
                    mask_margin: mask.and_then(|m| m.argf(0)),
                    paste_margin: None,
                };
                // The IR runs slots along the pad's x axis.
                let upright = matches!(&ends, Some((_, e)) if e.len() == 2
                    && (e[0].x - e[1].x).abs() < (e[0].y - e[1].y).abs());
                fp.pads.push(if upright { pad.quarter_turned() } else { pad });
            }
            Some("polygon") => {
                let Some(l) = c.get("layer").and_then(|x| x.arg(0)).and_then(layer) else {
                    continue;
                };
                fp.graphics
                    .extend(path(c, l).into_iter().map(|graphic| Drawn { layer: l, graphic }));
            }
            Some("circle") => {
                let Some(l) = c.get("layer").and_then(|x| x.arg(0)).and_then(layer) else {
                    continue;
                };
                let d = c.nums("diameter").first().copied().unwrap_or(0.0);
                fp.graphics.push(Drawn {
                    layer: l,
                    graphic: Graphic::Circle {
                        center: pos(c).unwrap_or(Pt::new(0.0, 0.0)),
                        radius: d / 2.0,
                        width: c.nums("width").first().copied().unwrap_or(0.0),
                        fill: c.get("fill").and_then(|x| x.arg(0)) == Some("true"),
                    },
                });
            }
            Some("hole") => {
                let (d, ends) = bore(c);
                let b = geom::Bounds::of(ends.iter().copied());
                let at = if b.is_empty() {
                    Pt::new(0.0, 0.0)
                } else {
                    b.center()
                };
                let slot = match ends[..] {
                    [a, b] => Some((a.dist(b) + d, (b.y - a.y).atan2(b.x - a.x).to_degrees())),
                    _ => None,
                };
                fp.pads.push(Pad {
                    number: String::new(),
                    kind: PadKind::NpThroughHole,
                    shape: if slot.is_some() {
                        PadShape::Oval
                    } else {
                        PadShape::Circle
                    },
                    at,
                    size: Pt::new(slot.map_or(d, |s| s.0), d),
                    rotation: slot.map_or(0.0, |s| s.1),
                    layers: vec![],
                    drill: Some(Drill {
                        diameter: d,
                        slot: slot.map(|s| s.0),
                        plated: false,
                    }),
                    mask_margin: None,
                    paste_margin: None,
                });
            }
            _ => {}
        }
    }
    fp.pin1 = fp.pads.iter().find(|p| p.number == "1").map(|p| p.at);
    Ok(fp)
}

fn octagon(size: Pt) -> Vec<Pt> {
    let (w, h) = (size.x / 2.0, size.y / 2.0);
    let c = w.min(h) * (1.0 - 1.0 / 2f64.sqrt());
    vec![
        Pt::new(-w + c, h),
        Pt::new(w - c, h),
        Pt::new(w, h - c),
        Pt::new(w, -h + c),
        Pt::new(w - c, -h),
        Pt::new(-w + c, -h),
        Pt::new(-w, -h + c),
        Pt::new(-w, h - c),
    ]
}

fn direction(rot: f64) -> Direction {
    match ((rot.round() as i64 % 360) + 360) % 360 {
        90 => Direction::Up,
        180 => Direction::Left,
        270 => Direction::Down,
        _ => Direction::Right,
    }
}

/// A device as symbol and pin map. `package` is the device's package file, for pad names.
pub fn read_device(
    device: &str,
    component: &str,
    symbols: &[&str],
    package: &str,
) -> Result<(Symbol, PinMap), String> {
    let dev = zs_sexpr::parse(device).map_err(|e| e.to_string())?;
    let cmp = zs_sexpr::parse(component).map_err(|e| e.to_string())?;
    let pkg = zs_sexpr::parse(package).map_err(|e| e.to_string())?;
    let pad_names: HashMap<&str, &str> = pkg
        .all("pad")
        .filter_map(|p| Some((p.arg(0)?, p.get("name")?.arg(0)?)))
        .collect();
    // signal → pad names
    let mut signal_pads: HashMap<&str, Vec<String>> = HashMap::new();
    for p in dev.all("pad") {
        let (Some(pad), Some(sig)) = (p.arg(0), p.get("signal").and_then(|s| s.arg(0))) else {
            continue;
        };
        if let Some(n) = pad_names.get(pad) {
            signal_pads.entry(sig).or_default().push((*n).to_owned());
        }
    }
    for v in signal_pads.values_mut() {
        v.sort_by(|a, b| natural(a, b));
    }
    let signals: HashMap<&str, (&str, &str)> = cmp
        .all("signal")
        .filter_map(|s| {
            Some((
                s.arg(0)?,
                (
                    s.get("name")?.arg(0)?,
                    s.get("role").and_then(|r| r.arg(0)).unwrap_or("passive"),
                ),
            ))
        })
        .collect();
    let syms: Vec<Sexpr> = symbols.iter().filter_map(|t| zs_sexpr::parse(t).ok()).collect();
    let variant = cmp.all("variant").next().ok_or("component has no variant")?;
    let mut units = Vec::new();
    let mut entries = Vec::new();
    for (gi, gate) in variant.all("gate").enumerate() {
        let Some(sym_uuid) = gate.get("symbol").and_then(|s| s.arg(0)) else {
            continue;
        };
        let Some(sym) = syms.iter().find(|s| s.arg(0) == Some(sym_uuid)) else {
            continue;
        };
        let gate_pins: HashMap<&str, &str> = gate
            .all("pin")
            .filter_map(|p| Some((p.arg(0)?, p.get("signal")?.arg(0)?)))
            .collect();
        let mut body = Vec::new();
        for poly in sym.all("polygon") {
            let pts: Vec<Pt> = vertices(poly)
                .into_iter()
                .map(|p| Pt::new(p.x / GRID, p.y / GRID))
                .collect();
            let w = poly.nums("width").first().copied().unwrap_or(0.15) / GRID;
            let fill = poly.get("fill").and_then(|x| x.arg(0)) == Some("true");
            body.push(Graphic::Poly {
                points: pts,
                width: w,
                fill,
            });
        }
        for c in sym.all("circle") {
            let d = c.nums("diameter").first().copied().unwrap_or(0.0) / GRID;
            let at = pos(c).unwrap_or(Pt::new(0.0, 0.0));
            body.push(Graphic::Circle {
                center: Pt::new(at.x / GRID, at.y / GRID),
                radius: d / 2.0,
                width: c.nums("width").first().copied().unwrap_or(0.15) / GRID,
                fill: c.get("fill").and_then(|x| x.arg(0)) == Some("true"),
            });
        }
        let mut pins = Vec::new();
        for p in sym.all("pin") {
            let Some(uuid) = p.arg(0) else { continue };
            let signal = gate_pins.get(uuid).copied();
            let (name, role) = signal
                .and_then(|s| signals.get(s))
                .copied()
                .unwrap_or((p.get("name").and_then(|n| n.arg(0)).unwrap_or(""), "passive"));
            let pads = signal
                .and_then(|s| signal_pads.get(s))
                .cloned()
                .unwrap_or_default();
            let number = pads.first().cloned().unwrap_or_else(|| name.to_owned());
            let at = pos(p).unwrap_or(Pt::new(0.0, 0.0));
            pins.push(Pin {
                number: number.clone(),
                name: name.to_owned(),
                pin_type: match role {
                    "input" => PinType::Input,
                    "output" => PinType::Output,
                    "inout" => PinType::Bidirectional,
                    "power" => PinType::PowerIn,
                    "opendrain" => PinType::OpenCollector,
                    _ => PinType::Passive,
                },
                at: Pt::new(at.x / GRID, at.y / GRID),
                direction: direction(p.nums("rotation").first().copied().unwrap_or(0.0)),
                length: p.nums("length").first().copied().unwrap_or(2.54) / GRID,
                hidden: false,
                alternates: vec![],
            });
            entries.push(PinMapEntry { pin: number, pads });
        }
        units.push(SymbolUnit {
            name: format!("{}", (b'A' + gi.min(25) as u8) as char),
            body,
            pins,
            alternate_body: None,
        });
    }
    let symbol = Symbol {
        ir: IR_VERSION,
        name: dev
            .get("name")
            .and_then(|n| n.arg(0))
            .unwrap_or_default()
            .to_owned(),
        reference: cmp.get("prefix").and_then(|p| p.arg(0)).unwrap_or("U").to_owned(),
        value: dev
            .get("name")
            .and_then(|n| n.arg(0))
            .unwrap_or_default()
            .to_owned(),
        description: dev
            .get("description")
            .and_then(|n| n.arg(0))
            .unwrap_or_default()
            .lines()
            .next()
            .unwrap_or("")
            .to_owned(),
        units,
    };
    Ok((
        symbol,
        PinMap {
            ir: IR_VERSION,
            entries,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sot23_5_package() {
        let t = std::fs::read_to_string(format!(
            "{}/tests/fixtures/librepcb-sot23-5.lp",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let fp = read_package(&t).unwrap();
        assert_eq!(fp.terminals(), vec!["1", "2", "3", "4", "5"]);
        let p1 = fp.pads.iter().find(|p| p.number == "1").unwrap();
        assert!((p1.at.x + 1.4).abs() < 1e-9 && (p1.at.y - 0.95).abs() < 1e-9);
        assert_eq!(p1.shape, PadShape::RoundRect { ratio: 0.25 });
        assert!(fp.graphics.iter().any(|g| g.layer.role == Role::Courtyard));
    }
}
