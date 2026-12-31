//! A `.kicad_pcb` file (KiCad 6 to 9, and 10's net names) as plain data: copper layers, nets, footprints
//! with their pads (and the footprint's own S-expression for the library form), tracks, arcs, vias,
//! zones and the board outline on `Edge.Cuts`. Coordinates are KiCad's (+y down).

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm};
use zap_model::ViaKind;

use crate::kicad::error::KicadError;
use crate::kicad::sch::Pt;
use crate::kicad::sexpr::Sexpr;

#[cfg(test)]
pub(crate) mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PadType {
    Smd,
    ThruHole,
    NpThruHole,
    /// Copper only (an edge connector finger without mask opening rules of its own).
    Connect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcbPad {
    pub number: String,
    pub kind: PadType,
    /// `rect`, `roundrect`, `circle`, `oval`, `trapezoid`, `custom`.
    pub shape: String,
    /// In the footprint frame as the board file stores it (for a bottom part already flipped).
    pub at: Pt,
    /// As the board file stores it: including the footprint's rotation.
    pub angle: Angle,
    pub net: Option<String>,
    /// The layers as the board file lists them (`F.Cu`, `*.Mask`, ..).
    pub layers: Vec<String>,
    /// Width and height before the pad's rotation.
    pub size: (Nm, Nm),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcbFootprint {
    /// `Library:Name`.
    pub lib_id: String,
    pub reference: String,
    pub value: String,
    pub at: Pt,
    pub angle: Angle,
    pub bottom: bool,
    pub pads: Vec<PcbPad>,
    /// The footprint as it stands in the board file.
    pub sexpr: Sexpr,
    /// A symbol path (`/uuid`) when the footprint belongs to a schematic symbol.
    pub path: String,
}

impl PcbFootprint {
    /// The footprint's name without its library.
    pub fn name(&self) -> &str {
        self.lib_id.rsplit(':').next().unwrap_or(&self.lib_id)
    }

    /// A pad's center on the board (KiCad coordinates): the footprint's position plus its local position
    /// turned by the footprint's rotation (counterclockwise on screen).
    pub fn pad_center(&self, pad: &PcbPad) -> Pt {
        let (x, y) = rotate((pad.at.x, pad.at.y), self.angle);
        Pt {
            x: self.at.x + x,
            y: self.at.y + y,
        }
    }
}

/// `(x, y)` in screen coordinates (+y down) turned counterclockwise as seen on screen, rounded to the
/// nanometer (exact for multiples of 90 degrees).
pub fn rotate((x, y): (i64, i64), angle: Angle) -> (i64, i64) {
    match angle.quarter_turns() {
        Some(0) => (x, y),
        Some(1) => (y, -x),
        Some(2) => (-x, -y),
        Some(3) => (-y, x),
        _ => {
            let r = angle.to_radians_f64();
            let (s, c) = (zap_base::num::math::sin(r), zap_base::num::math::cos(r));
            let (fx, fy) = (x as f64, y as f64);
            (round(fx * c + fy * s), round(-fx * s + fy * c))
        }
    }
}

fn round(v: f64) -> i64 {
    zap_base::num::round::round_f64_to_i64(v).unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub start: Pt,
    pub end: Pt,
    /// An arc's middle point; `None` for a straight segment.
    pub mid: Option<Pt>,
    pub width: Nm,
    pub layer: String,
    pub net: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcbVia {
    pub at: Pt,
    pub size: Nm,
    pub drill: Nm,
    pub kind: ViaKind,
    pub layers: (String, String),
    pub net: Option<String>,
    /// The solder mask leaves it free.
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    pub net: Option<String>,
    pub layers: Vec<String>,
    pub outline: Vec<Pt>,
    /// What is cut out of the area itself, before anything is poured.
    pub holes: Vec<Vec<Pt>>,
    /// Areas with their holes that it keeps out of besides.
    pub off: Vec<(Vec<Pt>, Vec<Vec<Pt>>)>,
    pub clearance: Nm,
    /// `None`: thermal reliefs (the default); `yes` solid, `no` not connected.
    pub pads: Option<String>,
    pub thermal_gap: Nm,
    pub thermal_width: Nm,
    pub priority: i64,
    /// Pieces that reach nothing of the net stay.
    pub islands: bool,
    /// A rule area (keepout); it pours nothing.
    pub keepout: bool,
}

/// A drawing on `Edge.Cuts`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edge {
    Line(Pt, Pt),
    Arc { start: Pt, mid: Pt, end: Pt },
    Circle { center: Pt, end: Pt },
    Rect(Pt, Pt),
    Poly(Vec<Pt>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    pub version: u32,
    /// Copper layer names in stackup order (`F.Cu`, `In1.Cu`, .., `B.Cu`).
    pub copper: Vec<String>,
    /// How many copper layers the Zap board gets: every one, or the two or four of a standard stackup.
    pub zap_layers: u8,
    /// Net number to name (KiCad 9 and before).
    pub nets: BTreeMap<i64, String>,
    pub footprints: Vec<PcbFootprint>,
    pub tracks: Vec<Track>,
    pub vias: Vec<PcbVia>,
    pub zones: Vec<Zone>,
    pub edges: Vec<Edge>,
    /// `setup (pad_to_mask_clearance)`: the board's solder mask expansion.
    pub mask_margin: Nm,
    pub paste_margin: Nm,
    pub thickness: Option<Nm>,
}

fn pt(node: &Sexpr) -> Option<Pt> {
    Some(Pt::new(node.mm(0)?, node.mm(1)?))
}

fn child_pt(node: &Sexpr, head: &str) -> Option<Pt> {
    node.child(head).and_then(pt)
}

impl Board {
    pub fn parse(root: &Sexpr) -> Result<Board, KicadError> {
        if root.head() != Some("kicad_pcb") {
            return Err(KicadError::format(
                "kicad_pcb".to_owned(),
                root.head().unwrap_or("").to_owned(),
            ));
        }
        let mut b = Board {
            version: root.value("version").and_then(|v| v.parse().ok()).unwrap_or(0),
            ..Board::default()
        };
        if let Some(layers) = root.child("layers") {
            for layer in layers.items().iter().skip(1) {
                if let Some(name) = layer.arg(0)
                    && name.ends_with(".Cu")
                {
                    b.copper.push(name.to_owned());
                }
            }
        }
        b.zap_layers = if b.copper.len() > 2 { 4 } else { 2 };
        if let Some(t) = root.child("general").and_then(|g| g.child("thickness")) {
            b.thickness = t.mm(0);
        }
        if let Some(setup) = root.child("setup") {
            b.mask_margin = setup
                .child("pad_to_mask_clearance")
                .and_then(|c| c.mm(0))
                .unwrap_or(Nm::ZERO);
            b.paste_margin = setup
                .child("pad_to_paste_clearance")
                .and_then(|c| c.mm(0))
                .unwrap_or(Nm::ZERO);
        }
        for net in root.children("net") {
            if let (Some(n), Some(name)) = (net.arg(0).and_then(|n| n.parse().ok()), net.arg(1)) {
                b.nets.insert(n, name.to_owned());
            }
        }
        for item in root.items().iter().skip(1) {
            match item.head() {
                Some("footprint" | "module") => {
                    if let Some(fp) = b.footprint(item) {
                        b.footprints.push(fp);
                    }
                }
                Some(head @ ("segment" | "arc")) => {
                    let (Some(start), Some(end)) = (child_pt(item, "start"), child_pt(item, "end")) else {
                        continue;
                    };
                    b.tracks.push(Track {
                        start,
                        end,
                        mid: if head == "arc" {
                            child_pt(item, "mid")
                        } else {
                            None
                        },
                        width: item.child("width").and_then(|w| w.mm(0)).unwrap_or(Nm::ZERO),
                        layer: item.value("layer").unwrap_or("F.Cu").to_owned(),
                        net: b.net(item),
                    });
                }
                Some("via") => {
                    let Some(at) = child_pt(item, "at") else { continue };
                    let layers = item.child("layers");
                    let layers = (
                        layers.and_then(|l| l.arg(0)).unwrap_or("F.Cu").to_owned(),
                        layers.and_then(|l| l.arg(1)).unwrap_or("B.Cu").to_owned(),
                    );
                    let outer = |name: &str| name == "F.Cu" || name == "B.Cu";
                    // Until version 9, `blind` stood for buried vias too.
                    let kind = match item.arg(0) {
                        Some("micro") => ViaKind::Micro,
                        Some("blind" | "buried") if outer(&layers.0) || outer(&layers.1) => ViaKind::Blind,
                        Some("blind" | "buried") => ViaKind::Buried,
                        _ => ViaKind::Through,
                    };
                    b.vias.push(PcbVia {
                        at,
                        size: item.child("size").and_then(|s| s.mm(0)).unwrap_or(Nm::ZERO),
                        drill: item.child("drill").and_then(|s| s.mm(0)).unwrap_or(Nm::ZERO),
                        kind,
                        layers,
                        net: b.net(item),
                        open: false,
                    });
                }
                Some("zone") => b.zones.push(b.zone(item)),
                Some(head @ ("gr_line" | "gr_arc" | "gr_circle" | "gr_rect" | "gr_poly")) => {
                    if item.value("layer") != Some("Edge.Cuts") {
                        continue;
                    }
                    if let Some(e) = edge(head, item) {
                        b.edges.push(e);
                    }
                }
                _ => {}
            }
        }
        // Edge cuts drawn inside footprints (a castellated module's outline) are part of the board edge.
        for fp in &b.footprints {
            for item in fp.sexpr.items().iter().skip(1) {
                let Some(head) = item.head() else { continue };
                let Some(kind) = head.strip_prefix("fp_") else {
                    continue;
                };
                if item.value("layer") != Some("Edge.Cuts") {
                    continue;
                }
                let place = |p: Pt| {
                    let (x, y) = rotate((p.x, p.y), fp.angle);
                    Pt {
                        x: fp.at.x + x,
                        y: fp.at.y + y,
                    }
                };
                if let Some(e) = edge(&format!("gr_{kind}"), item) {
                    b.edges.push(match e {
                        Edge::Line(a, c) => Edge::Line(place(a), place(c)),
                        Edge::Arc { start, mid, end } => Edge::Arc {
                            start: place(start),
                            mid: place(mid),
                            end: place(end),
                        },
                        Edge::Circle { center, end } => Edge::Circle {
                            center: place(center),
                            end: place(end),
                        },
                        Edge::Rect(a, c) => Edge::Poly(vec![
                            place(a),
                            place(Pt { x: c.x, y: a.y }),
                            place(c),
                            place(Pt { x: a.x, y: c.y }),
                        ]),
                        Edge::Poly(ps) => Edge::Poly(ps.into_iter().map(place).collect()),
                    });
                }
            }
        }
        Ok(b)
    }

    /// The net of an item: `(net 3)` by number, `(net 3 "GND")`, or KiCad 10's `(net "GND")`.
    fn net(&self, node: &Sexpr) -> Option<String> {
        let net = node.child("net")?;
        let first = net.arg(0)?;
        let name = match (first.parse::<i64>(), net.arg(1)) {
            (Ok(_), Some(name)) => name.to_owned(),
            (Ok(n), None) => self.nets.get(&n)?.clone(),
            (Err(_), _) => first.to_owned(),
        };
        (!name.is_empty()).then_some(name)
    }

    fn footprint(&self, node: &Sexpr) -> Option<PcbFootprint> {
        let at = node.child("at")?;
        let props: BTreeMap<&str, &str> = node
            .children("property")
            .filter_map(|p| Some((p.arg(0)?, p.arg(1)?)))
            .collect();
        let text = |kind: &str| {
            node.children("fp_text")
                .find(|t| t.arg(0) == Some(kind))
                .and_then(|t| t.arg(1))
        };
        let pads = node
            .children("pad")
            .filter_map(|p| {
                let pat = p.child("at")?;
                Some(PcbPad {
                    number: p.arg(0).unwrap_or("").to_owned(),
                    kind: match p.arg(1)? {
                        "smd" => PadType::Smd,
                        "thru_hole" => PadType::ThruHole,
                        "np_thru_hole" => PadType::NpThruHole,
                        _ => PadType::Connect,
                    },
                    shape: p.arg(2).unwrap_or("rect").to_owned(),
                    at: pt(pat)?,
                    angle: pat.angle(2).unwrap_or(Angle::ZERO),
                    net: self.net(p),
                    size: (
                        p.child("size").and_then(|s| s.mm(0)).unwrap_or(Nm::ZERO),
                        p.child("size").and_then(|s| s.mm(1)).unwrap_or(Nm::ZERO),
                    ),
                    layers: p
                        .child("layers")
                        .map(|l| {
                            l.items()
                                .iter()
                                .skip(1)
                                .filter_map(Sexpr::text)
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default(),
                })
            })
            .collect();
        Some(PcbFootprint {
            lib_id: node.arg(0).unwrap_or("").to_owned(),
            reference: props
                .get("Reference")
                .copied()
                .or_else(|| text("reference"))
                .unwrap_or("")
                .to_owned(),
            value: props
                .get("Value")
                .copied()
                .or_else(|| text("value"))
                .unwrap_or("")
                .to_owned(),
            at: pt(at)?,
            angle: at.angle(2).unwrap_or(Angle::ZERO),
            bottom: node.value("layer") == Some("B.Cu"),
            pads,
            sexpr: node.clone(),
            path: node.value("path").unwrap_or("").to_owned(),
        })
    }

    fn zone(&self, node: &Sexpr) -> Zone {
        let mut layers: Vec<String> = Vec::new();
        if let Some(l) = node.value("layer") {
            layers.push(l.to_owned());
        }
        if let Some(ls) = node.child("layers") {
            layers.extend(
                ls.items()
                    .iter()
                    .skip(1)
                    .filter_map(Sexpr::text)
                    .map(str::to_owned),
            );
        }
        let connect = node.child("connect_pads");
        let fill = node.child("fill");
        let mut net = self.net(node);
        if net.is_none() {
            net = node
                .value("net_name")
                .filter(|n| !n.is_empty())
                .map(str::to_owned);
        }
        Zone {
            net,
            layers,
            outline: node
                .child("polygon")
                .and_then(|p| p.child("pts"))
                .map(|p| p.children("xy").filter_map(pt).collect())
                .unwrap_or_default(),
            holes: Vec::new(),
            clearance: connect
                .and_then(|c| c.child("clearance"))
                .and_then(|c| c.mm(0))
                .unwrap_or(Nm(500_000)),
            pads: connect
                .and_then(|c| c.arg(0))
                .filter(|a| *a == "yes" || *a == "no")
                .map(str::to_owned),
            thermal_gap: fill
                .and_then(|f| f.child("thermal_gap"))
                .and_then(|c| c.mm(0))
                .unwrap_or(Nm(500_000)),
            thermal_width: fill
                .and_then(|f| f.child("thermal_bridge_width"))
                .and_then(|c| c.mm(0))
                .unwrap_or(Nm(500_000)),
            islands: false,
            off: Vec::new(),
            priority: node.value("priority").and_then(|p| p.parse().ok()).unwrap_or(0),
            keepout: node.child("keepout").is_some(),
        }
    }
}

fn edge(head: &str, item: &Sexpr) -> Option<Edge> {
    Some(match head {
        "gr_line" => Edge::Line(child_pt(item, "start")?, child_pt(item, "end")?),
        "gr_arc" => match child_pt(item, "mid") {
            Some(mid) => Edge::Arc {
                start: child_pt(item, "start")?,
                mid,
                end: child_pt(item, "end")?,
            },
            // KiCad 6: `start` is the center, `end` the start point, `angle` the sweep.
            None => {
                let center = child_pt(item, "start")?;
                let from = child_pt(item, "end")?;
                let sweep = item.child("angle").and_then(|a| a.angle(0))?;
                let at = |a: Angle| {
                    let (x, y) = rotate((from.x - center.x, from.y - center.y), Angle(-a.0));
                    Pt {
                        x: center.x + x,
                        y: center.y + y,
                    }
                };
                Edge::Arc {
                    start: from,
                    mid: at(Angle(sweep.0 / 2)),
                    end: at(sweep),
                }
            }
        },
        "gr_circle" => Edge::Circle {
            center: child_pt(item, "center")?,
            end: child_pt(item, "end")?,
        },
        "gr_rect" => Edge::Rect(child_pt(item, "start")?, child_pt(item, "end")?),
        "gr_poly" => Edge::Poly(item.child("pts")?.children("xy").filter_map(pt).collect()),
        _ => return None,
    })
}
