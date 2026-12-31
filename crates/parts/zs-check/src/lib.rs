//! Checks over artifacts and current values. Each returns a [`CheckResult`]; a failing check becomes a
//! review item, never a silent fix.

pub mod card;
mod outline;

pub use outline::{FootprintOutline, outline_of_footprint};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zs_ir::{Footprint, Pad, PadShape, Pt, Symbol};
use zs_model::{Unit, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Warn,
    Fail,
    Skip,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckResult {
    pub check: String,
    pub status: Status,
    pub detail: String,
    pub data: serde_json::Value,
}

impl CheckResult {
    fn new(check: &str, status: Status, detail: impl Into<String>) -> CheckResult {
        CheckResult {
            check: check.into(),
            status,
            detail: detail.into(),
            data: serde_json::Value::Null,
        }
    }
}

/// Symbol pins, footprint terminals and the package's terminal count agree.
pub fn terminal_count(
    symbol: Option<&Symbol>,
    footprint: Option<&Footprint>,
    package_terminals: Option<u32>,
) -> CheckResult {
    let pins = symbol.map(|s| s.pin_numbers());
    let pads = footprint.map(|f| f.terminals());
    match (pins, pads) {
        (Some(pins), Some(pads)) => {
            let missing: Vec<&String> = pins.iter().filter(|p| !pads.contains(p)).collect();
            let unused: Vec<&String> = pads.iter().filter(|p| !pins.contains(p)).collect();
            let mut r = if missing.is_empty() && unused.is_empty() {
                CheckResult::new(
                    "terminal_count",
                    Status::Pass,
                    format!("{} pins, {} pads", pins.len(), pads.len()),
                )
            } else if missing.is_empty() {
                CheckResult::new(
                    "terminal_count",
                    Status::Warn,
                    format!("pads without pin: {unused:?}"),
                )
            } else {
                CheckResult::new(
                    "terminal_count",
                    Status::Fail,
                    format!("pins without pad: {missing:?}; pads without pin: {unused:?}"),
                )
            };
            if let Some(n) = package_terminals
                && n as usize != pads.len()
                && r.status == Status::Pass
            {
                r = CheckResult::new(
                    "terminal_count",
                    Status::Warn,
                    format!("footprint has {} terminals, package says {n}", pads.len()),
                );
            }
            r
        }
        _ => CheckResult::new("terminal_count", Status::Skip, "needs symbol and footprint"),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agreement {
    pub matched: usize,
    pub missing: Vec<String>,
    pub extra: Vec<String>,
    pub max_offset: f64,
    pub max_size_delta: f64,
    /// Lands whose size differs beyond [`size_tol`].
    pub oversize: Vec<String>,
    pub rotation: f64,
    pub per_pad: BTreeMap<String, (f64, f64)>,
}

pub const OFFSET_TOL: f64 = 0.25;
/// Land size tolerance per axis: 0.4 mm or a quarter of the larger of the two, whichever is more. Libraries
/// pick different density levels and vendor patterns, and the toe and heel goals of those differ by a
/// fixed amount per side, which is a large share of a small land and a small share of a large one: KiCad's
/// SMA land is 2.5 mm long, LibrePCB's 1.7 mm.
pub const SIZE_TOL: f64 = 0.4;
pub const SIZE_TOL_REL: f64 = 0.25;

/// The size tolerance for one axis of two lands.
pub fn size_tol(a: f64, b: f64) -> f64 {
    SIZE_TOL.max(SIZE_TOL_REL * a.max(b))
}

fn rotate(p: Pt, deg: f64) -> Pt {
    let (s, c) = deg.to_radians().sin_cos();
    Pt::new(p.x * c - p.y * s, p.x * s + p.y * c)
}

/// Pad names mapped onto numbers, to compare the lands and not the naming; the sources keep their names.
/// Two-terminal polarized parts by function (LibrePCB writes `C`/`A`, some vendors `K`/`A`): IPC-7351 and
/// KiCad put the cathode on pad 1. LibrePCB's `ExposedPad` is the number after the last lead.
fn canonical_number(number: &str, terminals: &[String]) -> String {
    let polarized = terminals.len() == 2
        && terminals.iter().any(|t| t == "A")
        && terminals.iter().any(|t| t == "C" || t == "K");
    match number {
        "C" | "K" if polarized => "1".into(),
        "A" if polarized => "2".into(),
        "ExposedPad" => {
            let last = terminals.iter().filter_map(|t| t.parse::<u32>().ok()).max();
            last.map_or_else(|| number.to_owned(), |n| (n + 1).to_string())
        }
        n => n.to_owned(),
    }
}
/// Copper extent of a pad in footprint coordinates: its rectangle, and its polygon for custom pads.
fn pad_bounds(p: &Pad) -> (Pt, Pt) {
    let (hx, hy) = (p.size.x / 2.0, p.size.y / 2.0);
    let mut local = vec![
        Pt::new(-hx, -hy),
        Pt::new(hx, -hy),
        Pt::new(hx, hy),
        Pt::new(-hx, hy),
    ];
    if let PadShape::Polygon { points } = &p.shape {
        local.extend(points.iter().copied());
    }
    let mut lo = Pt::new(f64::MAX, f64::MAX);
    let mut hi = Pt::new(f64::MIN, f64::MIN);
    for q in local {
        let r = rotate(q, p.rotation);
        let q = Pt::new(round6(p.at.x + r.x), round6(p.at.y + r.y));
        lo = Pt::new(lo.x.min(q.x), lo.y.min(q.y));
        hi = Pt::new(hi.x.max(q.x), hi.y.max(q.y));
    }
    (lo, hi)
}

fn round6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// The land of each terminal: centre and size of the union of its copper pads. A tab listed with its pin
/// (SOT-89 pin 2), a custom pad's polygon and an exposed pad split into several pads all count as one land.
fn lands(fp: &Footprint) -> BTreeMap<String, (Pt, Pt)> {
    let terms = fp.terminals();
    let mut out: BTreeMap<String, (Pt, Pt)> = BTreeMap::new();
    for p in fp.copper_pads().filter(|p| !p.number.is_empty()) {
        let (lo, hi) = pad_bounds(p);
        let e = out.entry(canonical_number(&p.number, &terms)).or_insert((lo, hi));
        e.0 = Pt::new(e.0.x.min(lo.x), e.0.y.min(lo.y));
        e.1 = Pt::new(e.1.x.max(hi.x), e.1.y.max(hi.y));
    }
    out.into_iter()
        .map(|(n, (lo, hi))| {
            (
                n,
                (
                    Pt::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0),
                    Pt::new(hi.x - lo.x, hi.y - lo.y),
                ),
            )
        })
        .collect()
}

/// The shift of `b` that brings its lands closest to those of `a`. Where the origin lies says nothing about the lands:
/// for a power tab one library takes the middle of the body, another that of the pads.
fn shift(a: &BTreeMap<String, (Pt, Pt)>, b: &BTreeMap<String, (Pt, Pt)>, rot: f64) -> Pt {
    let (mut lo, mut hi) = (Pt::new(f64::MAX, f64::MAX), Pt::new(f64::MIN, f64::MIN));
    for (n, (ca, _)) in a {
        let Some((cb, _)) = b.get(n) else { continue };
        let cb = rotate(*cb, rot);
        let d = Pt::new(ca.x - cb.x, ca.y - cb.y);
        lo = Pt::new(lo.x.min(d.x), lo.y.min(d.y));
        hi = Pt::new(hi.x.max(d.x), hi.y.max(d.y));
    }
    if lo.x > hi.x {
        return Pt::new(0.0, 0.0);
    }
    Pt::new(round6((lo.x + hi.x) / 2.0), round6((lo.y + hi.y) / 2.0))
}

fn agreement_at(a: &BTreeMap<String, (Pt, Pt)>, b: &BTreeMap<String, (Pt, Pt)>, rot: f64) -> Agreement {
    let by = shift(a, b, rot);
    let mut per_pad = BTreeMap::new();
    let mut missing = Vec::new();
    let mut oversize = Vec::new();
    let mut max_offset: f64 = 0.0;
    let mut max_size: f64 = 0.0;
    let quarter = ((rot / 90.0).round() as i64).rem_euclid(2) == 1;
    for (n, (ca, sa)) in a {
        let Some((cb, sb)) = b.get(n) else {
            missing.push(n.clone());
            continue;
        };
        let cb = rotate(*cb, rot);
        let off = ca.dist(Pt::new(cb.x + by.x, cb.y + by.y));
        let sb = if quarter { Pt::new(sb.y, sb.x) } else { *sb };
        let ds = (sa.x - sb.x).abs().max((sa.y - sb.y).abs());
        if (sa.x - sb.x).abs() > size_tol(sa.x, sb.x) || (sa.y - sb.y).abs() > size_tol(sa.y, sb.y) {
            oversize.push(n.clone());
        }
        max_offset = max_offset.max(off);
        max_size = max_size.max(ds);
        per_pad.insert(n.clone(), (off, ds));
    }
    let mut extra: Vec<String> = b.keys().filter(|n| !a.contains_key(*n)).cloned().collect();
    for v in [&mut missing, &mut extra, &mut oversize] {
        v.sort_by(|x, y| zs_ir::natural(x, y));
    }
    Agreement {
        matched: per_pad.len(),
        missing,
        extra,
        max_offset,
        max_size_delta: max_size,
        oversize,
        rotation: rot,
        per_pad,
    }
}

/// Compare two footprints land by land, trying the four right-angle rotations of `b` and keeping the best.
/// A land the other footprint lacks fails; one only the other has (an exposed pad left out) warns.
pub fn footprint_agreement(check: &str, a: &Footprint, b: &Footprint) -> CheckResult {
    let (la, lb) = (lands(a), lands(b));
    let best = [0.0, 90.0, 180.0, 270.0]
        .into_iter()
        .map(|r| agreement_at(&la, &lb, r))
        .min_by(|x, y| {
            (x.missing.len(), x.max_offset)
                .partial_cmp(&(y.missing.len(), y.max_offset))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .expect("four rotations");
    let within = best.max_offset <= OFFSET_TOL && best.oversize.is_empty();
    let status = if !best.missing.is_empty() || best.matched == 0 || !within {
        Status::Fail
    } else if best.rotation == 0.0 && best.extra.is_empty() {
        Status::Pass
    } else {
        Status::Warn
    };
    let detail = format!(
        "{} pads matched, max centre offset {:.3} mm, max size difference {:.3} mm{}{}{}",
        best.matched,
        best.max_offset,
        best.max_size_delta,
        if best.rotation != 0.0 {
            format!(", other footprint rotated by {}°", best.rotation)
        } else {
            String::new()
        },
        if best.missing.is_empty() {
            String::new()
        } else {
            format!(", missing {:?}", best.missing)
        },
        if best.extra.is_empty() {
            String::new()
        } else {
            format!(", only in the other {:?}", best.extra)
        },
    );
    let mut r = CheckResult::new(check, status, detail);
    r.data = serde_json::to_value(&best).expect("agreement serializes");
    r
}

/// Pin 1 exists and sits where the convention puts it: the left half, upper half for dual rows.
pub fn pin1(fp: &Footprint) -> CheckResult {
    let terms = fp.terminals();
    if terms.len() <= 2 {
        return CheckResult::new("pin1", Status::Skip, "two-terminal part");
    }
    // Libraries put the origin of a through-hole footprint on pin 1, so the middle of the pads counts.
    let centre = fp
        .copper_pads()
        .fold(zs_ir::geom::Bounds::EMPTY, |b, p| b.union(p.bounds()))
        .center();
    let left = |p: &Pad| p.at.x < centre.x - 1e-6;
    match fp.pads.iter().find(|p| p.number == "1" || p.number == "A1") {
        None => CheckResult::new("pin1", Status::Fail, "no pad 1"),
        Some(p) if left(p) && p.at.y >= centre.y - 1e-6 => {
            CheckResult::new("pin1", Status::Pass, "pin 1 top left")
        }
        // 4-pad crystals and oscillators count counter-clockwise from the lower left corner.
        Some(p) if left(p) && terms.len() == 4 && corner_layout(fp) => {
            CheckResult::new("pin1", Status::Pass, "pin 1 lower left of a corner layout")
        }
        Some(p) => CheckResult::new(
            "pin1",
            Status::Warn,
            format!("pin 1 at ({:.2}, {:.2}), not top left", p.at.x, p.at.y),
        ),
    }
}

/// Four pads, one in each quadrant: the land pattern of SMD crystals and oscillators.
fn corner_layout(fp: &Footprint) -> bool {
    let pads: Vec<&Pad> = fp.copper_pads().collect();
    pads.len() == 4
        && [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .iter()
            .all(|(sx, sy)| pads.iter().any(|p| p.at.x * sx > 0.0 && p.at.y * sy > 0.0))
}

/// Current values that cannot all be true together.
pub fn ratings(values: &BTreeMap<String, Value>) -> CheckResult {
    let q = |k: &str| {
        values.get(k).and_then(|v| match v {
            Value::Quantity { value, .. } => Some(*value),
            Value::Range { max, .. } => *max,
            _ => None,
        })
    };
    let mut problems = Vec::new();
    let limit = ["supply_voltage.abs_max", "supply_voltage.recommended"]
        .into_iter()
        .find_map(|k| Some((k, q(k)?)));
    if let (Some(vout), Some((k, vin))) = (q("output_voltage.nominal"), limit)
        && vout >= vin
    {
        problems.push(format!("output_voltage.nominal {vout} V not below {k} {vin} V"));
    }
    if let (Some(limit), Some(top)) = (q("supply_voltage.abs_max"), q("supply_voltage.recommended"))
        && top > limit
    {
        problems.push(format!(
            "supply_voltage.recommended {top} V above supply_voltage.abs_max {limit} V"
        ));
    }
    for (k, v) in values {
        match v {
            Value::Quantity { value, unit }
                if *value < 0.0
                    && !matches!(unit, Unit::Celsius | Unit::Decibel)
                    && !k.starts_with("attr.") =>
            {
                problems.push(format!("{k} is negative"));
            }
            Value::Range {
                min: Some(a),
                max: Some(b),
                ..
            } if a > b => problems.push(format!("{k} range is inverted")),
            Value::Range {
                min: Some(a),
                max: Some(b),
                unit: Unit::Celsius,
            } if *a < -80.0 || *b > 260.0 => {
                problems.push(format!("{k} temperature range {a}..{b} °C is implausible"))
            }
            _ => {}
        }
    }
    if problems.is_empty() {
        CheckResult::new(
            "ratings",
            Status::Pass,
            format!("{} values plausible", values.len()),
        )
    } else {
        CheckResult::new("ratings", Status::Fail, problems.join("; "))
    }
}

/// Members of one series agree on what the series fixes (package, pin count).
pub fn series_consistency(members: &[(String, BTreeMap<String, Value>)], fixed: &[&str]) -> CheckResult {
    let mut diffs = Vec::new();
    for f in fixed {
        let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (m, vals) in members {
            if let Some(v) = vals.get(*f) {
                seen.entry(v.to_string()).or_default().push(m.clone());
            }
        }
        if seen.len() > 1 {
            diffs.push(format!("{f}: {seen:?}"));
        }
    }
    if members.len() < 2 {
        CheckResult::new("series", Status::Skip, "fewer than two members")
    } else if diffs.is_empty() {
        CheckResult::new("series", Status::Pass, format!("{} members agree", members.len()))
    } else {
        CheckResult::new("series", Status::Warn, diffs.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_ir::*;

    fn fp(pads: &[(&str, f64, f64)]) -> Footprint {
        Footprint {
            ir: 0,
            name: "t".into(),
            description: String::new(),
            pads: pads
                .iter()
                .map(|(n, x, y)| Pad {
                    number: (*n).into(),
                    kind: PadKind::Smd,
                    shape: PadShape::Rect,
                    at: Pt::new(*x, *y),
                    size: Pt::new(1.0, 0.6),
                    rotation: 0.0,
                    layers: vec![Layer::top(Role::Copper)],
                    drill: None,
                    mask_margin: None,
                    paste_margin: None,
                })
                .collect(),
            graphics: vec![],
            pin1: None,
            generator: None,
            models: vec![],
        }
    }

    #[test]
    fn agreement_within_tolerance_and_rotation() {
        let a = fp(&[("1", -1.0, 0.95), ("2", -1.0, -0.95), ("3", 1.0, 0.0)]);
        let b = fp(&[("1", -1.1, 0.95), ("2", -1.1, -0.95), ("3", 1.1, 0.0)]);
        assert_eq!(footprint_agreement("x", &a, &b).status, Status::Pass);
        let c = fp(&[("1", 1.0, -0.95), ("2", 1.0, 0.95), ("3", -1.0, 0.0)]);
        let r = footprint_agreement("x", &a, &c);
        assert_eq!(r.status, Status::Warn);
        assert!(r.detail.contains("180"));
        assert_eq!(pin1(&a).status, Status::Pass);
    }

    #[test]
    fn ratings_catch_impossible_values() {
        let mut v = BTreeMap::new();
        v.insert("output_voltage.nominal".to_owned(), Value::qty(3.3, Unit::Volt));
        v.insert("supply_voltage.abs_max".to_owned(), Value::qty(6.0, Unit::Volt));
        assert_eq!(ratings(&v).status, Status::Pass);
        v.insert("supply_voltage.abs_max".to_owned(), Value::qty(3.0, Unit::Volt));
        assert_eq!(ratings(&v).status, Status::Fail);
        v.insert("supply_voltage.abs_max".to_owned(), Value::qty(6.0, Unit::Volt));
        v.insert(
            "supply_voltage.recommended".to_owned(),
            Value::qty(36.0, Unit::Volt),
        );
        assert_eq!(ratings(&v).status, Status::Fail);
    }
}
