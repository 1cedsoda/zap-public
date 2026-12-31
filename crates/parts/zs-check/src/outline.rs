//! The package outline of a library footprint, from its pads. A footprint's name is a hint: libraries file
//! two geometries under one name (`TSSOP-20` at three pitches) and one geometry under two (`TSSOP-8_3x3mm`
//! is an MSOP), while the pads and the drawn body are what gets soldered.

use crate::pad_bounds;
use zs_identity::{Family, Numbering, Outline, Resolved, Stated, known_outlines, resolve_name};
use zs_ir::{Footprint, Graphic, PadKind, Pt, Role};

/// How far a land may reach past the lead tip. IPC-7351 toe goals are 0.15 to 0.55 mm; libraries and
/// hand-soldering variants go to about 1 mm.
const TOE: (f64, f64) = (-0.15, 1.0);
/// The usual toe; of two outlines that both fit, the one nearer to it wins.
const USUAL_TOE: f64 = 0.35;
const PITCH_TOL: f64 = 0.03;
const BODY_TOL: f64 = 0.35;

#[derive(Clone, Debug)]
struct Land {
    number: String,
    lo: Pt,
    hi: Pt,
}

impl Land {
    fn at(&self) -> Pt {
        Pt::new((self.lo.x + self.hi.x) / 2.0, (self.lo.y + self.hi.y) / 2.0)
    }
    fn size(&self) -> Pt {
        Pt::new(self.hi.x - self.lo.x, self.hi.y - self.lo.y)
    }
    fn area(&self) -> f64 {
        self.size().x * self.size().y
    }
    /// Turned by 90°, so that rows drawn along x become the left and right columns.
    fn turned(&self) -> Land {
        Land {
            number: self.number.clone(),
            lo: Pt::new(-self.hi.y, self.lo.x),
            hi: Pt::new(-self.lo.y, self.hi.x),
        }
    }
}

/// What the pads say, in the axes of an outline: x across the lead rows.
#[derive(Clone, Debug)]
struct Measured {
    families: Vec<Family>,
    terminals: u32,
    pitch: Option<f64>,
    /// Outer extent of the lands across the body.
    outer: f64,
    body: Option<(f64, f64)>,
    pad: Option<(f64, f64)>,
    numbering: Option<Numbering>,
}

/// The geometry of a footprint beside what its name means.
#[derive(Clone, Debug)]
pub struct FootprintOutline {
    /// From the pads, or why they give none.
    pub geometry: Result<Outline, String>,
    pub name: Resolved,
}

impl FootprintOutline {
    /// The outline of the footprint: its geometry, else what the name says without an assumption.
    pub fn outline(&self) -> Option<&Outline> {
        self.geometry.as_ref().ok().or(match &self.name {
            Resolved::Unique(o) => Some(o),
            _ => None,
        })
    }

    /// Whether the name can mean the geometry; `None` when one of the two says nothing.
    pub fn agrees(&self) -> Option<bool> {
        let g = self.geometry.as_ref().ok()?;
        self.name.candidates().next()?;
        Some(self.name.admits(g))
    }
}

/// Derive the outline of a footprint from its pads and drawn body. `hint` is its library name.
pub fn outline_of_footprint(fp: &Footprint, hint: &str) -> FootprintOutline {
    let name = resolve_name(hint, &Stated::default());
    FootprintOutline {
        geometry: measure(fp).and_then(|m| matching(&m, &name)),
        name,
    }
}

/// The body as drawn on the fabrication layer. KiCad draws the body outline, LibrePCB filled leads beside an
/// unfilled body polygon with the line inside.
fn body(fp: &Footprint) -> Option<(Pt, Pt)> {
    let mut lines: Option<(Pt, Pt)> = None;
    let mut poly: Option<(Pt, Pt)> = None;
    let mut filled: Vec<Pt> = Vec::new();
    let area = |(a, b): (Pt, Pt)| (b.x - a.x) * (b.y - a.y);
    // KiCad's 0.1 mm fabrication line is centred on the edge, LibrePCB's 0.2 mm line inside it.
    let inside = |width: f64| if width > 0.15 { width / 2.0 } else { 0.0 };
    for g in &fp.graphics {
        if g.layer.role != Role::Fabrication {
            continue;
        }
        let bounds = |pts: &[Pt], grow: f64| {
            let f = |init: f64, get: fn(&Pt) -> f64, pick: fn(f64, f64) -> f64| {
                pts.iter().map(get).fold(init, pick)
            };
            (
                Pt::new(
                    f(f64::MAX, |p| p.x, f64::min) - grow,
                    f(f64::MAX, |p| p.y, f64::min) - grow,
                ),
                Pt::new(
                    f(f64::MIN, |p| p.x, f64::max) + grow,
                    f(f64::MIN, |p| p.y, f64::max) + grow,
                ),
            )
        };
        match &g.graphic {
            Graphic::Line { a, b, width } | Graphic::Rect { a, b, width, .. } => {
                let (lo, hi) = bounds(&[*a, *b], inside(*width));
                lines = Some(match lines {
                    None => (lo, hi),
                    Some((l, h)) => bounds(&[lo, hi, l, h], 0.0),
                });
            }
            Graphic::Poly {
                points,
                width,
                fill: false,
            } if points.len() > 2 => {
                let b = bounds(points, inside(*width));
                if poly.is_none_or(|p| area(b) > area(p)) {
                    poly = Some(b);
                }
            }
            Graphic::Poly {
                points, fill: true, ..
            } => filled.extend(points),
            _ => {}
        }
    }
    // LibrePCB draws a chip as two filled electrodes with a line between them at each side.
    if let (Some(l), None) = (&mut lines, poly) {
        for p in filled {
            l.0 = Pt::new(l.0.x.min(p.x), l.0.y.min(p.y));
            l.1 = Pt::new(l.1.x.max(p.x), l.1.y.max(p.y));
        }
    }
    match (lines, poly) {
        (Some(l), Some(p)) => Some(if area(p) * 2.0 > area(l) { p } else { l }),
        (l, p) => l.or(p),
    }
}

fn number(l: &Land) -> Option<u32> {
    l.number.parse().ok()
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// Smallest distance between neighbours of a row.
fn step(mut at: Vec<f64>) -> Option<f64> {
    at.sort_by(f64::total_cmp);
    at.windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d > 0.05)
        .min_by(f64::total_cmp)
}

fn measure(fp: &Footprint) -> Result<Measured, String> {
    let mut lands: Vec<Land> = fp
        .copper_pads()
        .filter(|p| !p.number.is_empty() && p.drill.is_none() && p.kind == PadKind::Smd)
        .filter(|p| {
            p.layers
                .iter()
                .any(|l| l.role == Role::Copper && l.side == zs_ir::Side::Top)
        })
        .map(|p| {
            let (lo, hi) = pad_bounds(p);
            Land {
                number: p.number.clone(),
                lo,
                hi,
            }
        })
        .collect();
    if lands.len() < 2 {
        return Err("no surface-mount lands".into());
    }
    let body = body(fp);
    if lands.len() == 2 {
        return two(&lands, body);
    }
    if let Some(m) = under_the_body(&lands, body) {
        return Ok(m);
    }
    // Before the exposed pad: a DPAK's tab reaches under the middle too.
    if let Some(m) = with_tab(&lands) {
        return m;
    }
    let pad = take_exposed_pad(&mut lands)?;
    rows(lands, pad, body)
}

fn two(lands: &[Land], body: Option<(Pt, Pt)>) -> Result<Measured, String> {
    let (a, b) = (lands[0].at(), lands[1].at());
    let along_x = (a.x - b.x).abs() >= (a.y - b.y).abs();
    let extent = |f: fn(&Pt) -> f64| {
        let hi = lands.iter().map(|l| f(&l.hi)).fold(f64::MIN, f64::max);
        let lo = lands.iter().map(|l| f(&l.lo)).fold(f64::MAX, f64::min);
        hi - lo
    };
    let named: Vec<&str> = lands.iter().map(|l| l.number.as_str()).collect();
    let polar = named.contains(&"A") && (named.contains(&"C") || named.contains(&"K"));
    if !polar && !(named.contains(&"1") && named.contains(&"2")) {
        return Err(format!("two lands numbered {named:?}"));
    }
    let size = body.map(|(lo, hi)| (hi.x - lo.x, hi.y - lo.y));
    Ok(Measured {
        families: vec![Family::Chip, Family::Crystal, Family::Sod, Family::MoldedDiode],
        terminals: 2,
        pitch: None,
        outer: if along_x { extent(|p| p.x) } else { extent(|p| p.y) },
        body: size.map(|(x, y)| if along_x { (x, y) } else { (y, x) }),
        pad: None,
        // `1`/`2` do not say whether the part has a cathode; the outline that fits does.
        numbering: None,
    })
}

/// SOT-89: the land of pin 2 runs from the lead row under the body to the tab.
fn under_the_body(lands: &[Land], body: Option<(Pt, Pt)>) -> Option<Measured> {
    let leads: Vec<&Land> = lands.iter().filter(|l| l.number != "2").collect();
    // From the lead row on: a DPAK's tab, also numbered 2, starts well away from it.
    let row = leads.iter().map(|l| l.hi.x).fold(f64::MAX, f64::min);
    let crosses = lands
        .iter()
        .any(|l| l.number == "2" && l.lo.x <= row + 0.1 && l.hi.x > 0.0);
    let numbers: Vec<u32> = leads.iter().filter_map(|l| number(l)).collect();
    let n = match numbers.as_slice() {
        [1, 3] | [3, 1] => 3,
        v if v.len() == 4 && [1, 3, 4, 5].iter().all(|n| v.contains(n)) => 5,
        _ => return None,
    };
    if !crosses {
        return None;
    }
    let left: Vec<f64> = leads
        .iter()
        .filter(|l| l.at().x < 0.0)
        .map(|l| l.at().y)
        .collect();
    let lo = lands.iter().map(|l| l.lo.x).fold(f64::MAX, f64::min);
    let hi = lands.iter().map(|l| l.hi.x).fold(f64::MIN, f64::max);
    Some(Measured {
        families: vec![Family::Sot89],
        terminals: n,
        pitch: step(left).map(|d| d / 2.0),
        outer: hi - lo,
        body: body.map(|(a, b)| (b.x - a.x, b.y - a.y)),
        pad: None,
        numbering: Some(Numbering::TabIs(2)),
    })
}

/// Remove the land in the middle that the others surround.
fn take_exposed_pad(lands: &mut Vec<Land>) -> Result<Option<(f64, f64)>, String> {
    let highest = lands.iter().filter_map(number).max();
    let central = |l: &Land| {
        let (c, s) = (l.at(), l.size());
        let last = number(l).is_none() || number(l) == highest || number(l) == Some(0);
        last && c.x.abs() < s.x / 2.0 && c.y.abs() < s.y / 2.0
    };
    let mut names: Vec<String> = lands
        .iter()
        .filter(|l| central(l))
        .map(|l| l.number.clone())
        .collect();
    names.dedup();
    let Some(name) = names.first().cloned() else {
        return Ok(None);
    };
    let (pads, rest): (Vec<Land>, Vec<Land>) = lands.drain(..).partition(|l| l.number == name);
    *lands = rest;
    if lands.len() < 4 {
        return Err("a land in the middle of fewer than four leads".into());
    }
    let hi = |f: fn(&Land) -> f64| pads.iter().map(f).fold(f64::MIN, f64::max);
    let lo = |f: fn(&Land) -> f64| pads.iter().map(f).fold(f64::MAX, f64::min);
    Ok(Some((
        hi(|l| l.hi.x) - lo(|l| l.lo.x),
        hi(|l| l.hi.y) - lo(|l| l.lo.y),
    )))
}

/// A row of leads and one wide land across from it (SOT-223, DPAK).
fn with_tab(lands: &[Land]) -> Option<Result<Measured, String>> {
    let tab = lands.iter().max_by(|a, b| a.area().total_cmp(&b.area()))?;
    let leads: Vec<&Land> = lands.iter().filter(|l| !std::ptr::eq(*l, tab)).collect();
    if leads.len() < 2 || tab.area() < 2.0 * median(leads.iter().map(|l| l.area()).collect()) {
        return None;
    }
    // All leads on one line, the tab away from it.
    let across = |f: fn(&Pt) -> f64| {
        let first = f(&leads[0].at());
        leads.iter().all(|l| (f(&l.at()) - first).abs() < 0.3) && (f(&tab.at()) - first).abs() > 1.0
    };
    let turn = match (across(|p| p.x), across(|p| p.y)) {
        (true, _) => false,
        (_, true) => true,
        _ => return None,
    };
    let get = |p: &Pt| if turn { p.y } else { p.x };
    let along = |p: &Pt| if turn { p.x } else { p.y };
    let outer = lands.iter().map(|l| get(&l.hi)).fold(f64::MIN, f64::max)
        - lands.iter().map(|l| get(&l.lo)).fold(f64::MAX, f64::min);
    let at: Vec<f64> = leads.iter().map(|l| along(&l.at())).collect();
    let spacing = step(at)?;
    let numbers: Vec<u32> = leads.iter().filter_map(|l| number(l)).collect();
    let Some(tab_number) = number(tab) else {
        return Some(Err(format!("the tab is numbered {}", tab.number)));
    };
    // Without the middle lead the two that are left stand two pitches apart.
    let pitch = if leads.len() == 2 { spacing / 2.0 } else { spacing };
    if numbers.len() != leads.len() {
        return Some(Err("leads without a number".into()));
    }
    Some(Ok(Measured {
        families: vec![Family::SotTab, Family::PowerTab],
        terminals: leads.len() as u32 + 1,
        pitch: Some(pitch),
        outer,
        // Libraries draw tab and leads into the body here, so it measures nothing.
        body: None,
        pad: None,
        numbering: Some(Numbering::TabIs(tab_number)),
    }))
}

/// Two or four rows of leads.
fn rows(
    mut lands: Vec<Land>,
    mut pad: Option<(f64, f64)>,
    body: Option<(Pt, Pt)>,
) -> Result<Measured, String> {
    let mut body = body.map(|(a, b)| (b.x - a.x, b.y - a.y));
    let n = lands.len() as u32;
    let column = |lands: &[Land], f: fn(&Pt) -> f64| {
        // Two rows: every centre as far out as the farthest one.
        let far = lands.iter().map(|l| f(&l.at()).abs()).fold(0.0, f64::max);
        far > 0.2 && lands.iter().all(|l| f(&l.at()).abs() > far - 0.3)
    };
    let (by_x, by_y) = (column(&lands, |p| p.x), column(&lands, |p| p.y));
    // Four corners stand in two rows both ways; the wider way is across.
    let extent =
        |lands: &[Land], f: fn(&Pt) -> f64| lands.iter().map(|l| f(&l.at()).abs()).fold(0.0, f64::max);
    let turn = match (by_x, by_y) {
        (true, true) => extent(&lands, |p| p.y) > extent(&lands, |p| p.x),
        (false, true) => true,
        _ => false,
    };
    if turn {
        lands = lands.iter().map(Land::turned).collect();
        body = body.map(|(x, y)| (y, x));
        pad = pad.map(|(x, y)| (y, x));
    }
    let ccw = counter_clockwise(&lands)?;
    let outer = lands.iter().map(|l| l.hi.x).fold(f64::MIN, f64::max)
        - lands.iter().map(|l| l.lo.x).fold(f64::MAX, f64::min);
    if !ccw {
        return Err("lands are not numbered counter-clockwise".into());
    }
    let side = |right: bool| -> Vec<f64> {
        lands
            .iter()
            .filter(|l| (l.at().x > 0.0) == right)
            .map(|l| l.at().y)
            .collect()
    };
    let (families, pitch) = if by_x || by_y {
        let (left, right) = (side(false), side(true));
        let spacing = step(left).into_iter().chain(step(right)).min_by(f64::total_cmp);
        match n {
            // The single lead stands between the other two.
            3 => (vec![Family::Sot, Family::SotFlat], spacing.map(|d| d / 2.0)),
            4 => (vec![Family::Crystal, Family::So, Family::Son], spacing),
            _ => (
                vec![Family::Sot, Family::SotFlat, Family::So, Family::Son],
                spacing,
            ),
        }
    } else {
        let edge = extent(&lands, |p| p.x) - 0.3;
        let left = lands
            .iter()
            .filter(|l| l.at().x < -edge)
            .map(|l| l.at().y)
            .collect();
        (vec![Family::Qfn, Family::Qfp], step(left))
    };
    Ok(Measured {
        families,
        terminals: n,
        pitch,
        outer,
        body,
        pad,
        numbering: Some(Numbering::CounterClockwise),
    })
}

/// Whether the numbers rise counter-clockwise from land 1.
fn counter_clockwise(lands: &[Land]) -> Result<bool, String> {
    let mut by_angle: Vec<(f64, u32)> = Vec::new();
    for l in lands {
        let n = number(l).ok_or_else(|| format!("a land is numbered {:?}", l.number))?;
        by_angle.push((l.at().y.atan2(l.at().x), n));
    }
    by_angle.sort_by(|a, b| a.0.total_cmp(&b.0));
    let numbers: Vec<u32> = by_angle.iter().map(|(_, n)| *n).collect();
    let mut sorted = numbers.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.len() != numbers.len() {
        return Err("several leads share a number".into());
    }
    let first = numbers.iter().position(|n| *n == sorted[0]).unwrap_or_default();
    let turned: Vec<u32> = numbers[first..]
        .iter()
        .chain(&numbers[..first])
        .copied()
        .collect();
    Ok(turned == sorted)
}

/// How badly an outline fits, or `None` when a dimension rules it out. An outline the name can mean
/// (`named`) gets more room: drawn bodies are nominal here, maximal there.
fn misfit(m: &Measured, o: &Outline, named: bool) -> Option<f64> {
    if !m.families.contains(&o.family)
        || o.terminals != m.terminals
        || o.exposed_pad.is_some() != m.pad.is_some()
        || m.numbering.is_some_and(|n| n != o.numbering)
    {
        return None;
    }
    // LibrePCB spreads the rows of a SOT-353 to 0.75 mm; the next pitch of that shape is 0.5 or 0.95 mm.
    let pitch_tol = if named && o.family == Family::Sot {
        0.16
    } else {
        PITCH_TOL
    };
    if let (Some(a), Some(b)) = (m.pitch, o.pitch)
        && (a - b).abs() > pitch_tol * b
    {
        return None;
    }
    let toe = (m.outer - o.lead_span) / 2.0;
    if !(TOE.0..=TOE.1).contains(&toe) {
        return None;
    }
    let mut off = (toe - USUAL_TOE).abs() / 2.0;
    if let Some((x, y)) = m.body {
        let (dx, dy) = ((x - o.body.0).abs(), (y - o.body.1).abs());
        let (least, share) = if named { (0.45, 0.15) } else { (BODY_TOL, 0.1) };
        if dx > least.max(share * o.body.0) || dy > least.max(share * o.body.1) {
            return None;
        }
        off += dx + dy;
    }
    Some(off)
}

/// The outline that fits the measured lands: one the name can mean where it fits about as well as any
/// other, else the best known one, else one built from the drawn body.
fn matching(m: &Measured, name: &Resolved) -> Result<Outline, String> {
    let named: Vec<&Outline> = name.candidates().collect();
    fn best<'a>(
        m: &Measured,
        named: bool,
        it: impl Iterator<Item = &'a Outline>,
    ) -> Option<(f64, &'a Outline)> {
        it.filter_map(|o| Some((misfit(m, o, named)?, o)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }
    let known = best(m, false, known_outlines());
    // The hint settles near ties (0.635 and 0.65 mm). Two lands alone do not tell a chip from a diode or a
    // crystal, so there a name that fits at all decides.
    let tie = if m.terminals == 2 { 1.0 } else { 0.15 };
    let mut found = match (best(m, true, named.into_iter()), known) {
        (Some((a, o)), Some((b, _))) if a <= b + tie => o.clone(),
        (_, Some((_, o))) | (Some((_, o)), None) => o.clone(),
        (None, None) => built(m)?,
    };
    if found.exposed_pad.is_some() {
        found.exposed_pad = m.pad;
    }
    Ok(found)
}

fn built(m: &Measured) -> Result<Outline, String> {
    let body = m
        .body
        .ok_or("no known outline has these lands, and no body is drawn")?;
    if !m.terminals.is_multiple_of(2) {
        return Err("no known outline has these lands".into());
    }
    let round = |v: f64| (v * 20.0).round() / 20.0;
    let body = (round(body.0), round(body.1));
    let toe = (m.outer - body.0) / 2.0;
    let families: Vec<Family> = m
        .families
        .iter()
        .copied()
        .filter(|f| matches!(f, Family::So | Family::Son | Family::Qfn | Family::Qfp))
        // Lands that end near the body belong to a no-lead package.
        .filter(|f| f.leaded() == (toe > 0.75))
        .collect();
    let family = *families.first().ok_or("no known outline has these lands")?;
    let o = Outline::from_body(family, m.terminals, body, m.pitch, m.pad)
        .ok_or("no known outline has these lands")?;
    let toe = (m.outer - o.lead_span) / 2.0;
    if !(TOE.0..=TOE.1).contains(&toe) {
        return Err(format!(
            "lands reach {:.2} mm across, which fits no lead span of a {} mm body",
            m.outer, body.0
        ));
    }
    Ok(o)
}
