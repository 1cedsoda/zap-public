//! Package variants: outlines from `data/packages/outlines.toml`, limits around them, letters, lands.
//!
//! Ball grids and modules are the exception: the outline table holds none, so their grid is drawn here.

use crate::rng::Rng;
use zs_identity::{Family, Numbering, Outline, known_outlines};

/// How the package drawing and the pin drawing look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Dual,
    Quad,
    Ball,
    Transistor,
    Diode,
    Module,
    /// Drawn by the training sheets themselves; every dimension says what it measures.
    Free,
}

/// The letters a sheet gives its dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Letters {
    /// A, A1, b, c, D, E, E1, e, L.
    Jedec,
    /// E is the body and HE the lead span, bp and Lp the leads.
    Span,
    /// A, B, C and so on in an order of the sheet's own.
    Alphabet,
}

#[derive(Clone, Debug)]
pub struct Dim {
    /// Which line of the drawing it belongs to; JEDEC's letter.
    pub key: &'static str,
    /// As printed, with subscripts in the typesetter's markup.
    pub symbol: String,
    pub meaning: &'static str,
    pub min: Option<f64>,
    pub nom: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Package {
    pub shape: Shape,
    /// As printed in the pin table's head and the ordering table: `SOIC (8)`.
    pub printed: String,
    /// The maker's short code: `DW`.
    pub code: String,
    pub terminals: u32,
    pub outline: Option<Outline>,
    pub standard: Option<String>,
    pub dims: Vec<Dim>,
    pub lands: Vec<Dim>,
    /// Columns and rows of balls, or leads on the horizontal and the vertical sides of a quad.
    pub grid: (u32, u32),
    /// Body across and along, lead span, pitch, in millimetres.
    pub body: (f64, f64),
    pub span: f64,
    pub pitch: f64,
    pub ep: Option<(f64, f64)>,
}

pub fn round(v: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (v * k).round() / k
}

fn standard_of(o: &Outline) -> Option<String> {
    let s = o.standard()?;
    let word: Vec<&str> = s.split_whitespace().take(2).collect();
    (word.len() == 2 && word[0] == "JEDEC").then(|| word.join(" "))
}

/// What a kind of package is called by different houses.
fn spelling(rng: &mut Rng, o: &Outline, zh: bool) -> String {
    let n = o.terminals;
    let ep = o.exposed_pad.is_some();
    let word: String = match o.family {
        Family::So => match (o.body.0, o.pitch) {
            (b, _) if b > 7.0 && o.lead_span > 10.0 => (*rng.pick(&["SOIC-W", "SOW"])).into(),
            (_, Some(p)) if p > 0.9 => (*rng.pick(&["SOIC", "SOP", "SO"])).into(),
            (b, _) if b < 3.1 => (*rng.pick(&["MSOP", "VSSOP"])).into(),
            (b, _) if (5.2..5.4).contains(&b) || b < 4.0 => "SSOP".into(),
            _ if ep => "HTSSOP".into(),
            _ => "TSSOP".into(),
        },
        Family::Son => (*rng.pick(&["DFN", "WSON", "TDFN"])).into(),
        Family::Qfn => (*rng.pick(&["QFN", "VQFN", "WQFN"])).into(),
        Family::Qfp => (*rng.pick(&["LQFP", "LQFP", "TQFP"])).into(),
        _ => return o.label().split('_').next().unwrap_or_default().to_owned(),
    };
    if zh {
        return format!("{word}{n}");
    }
    match rng.below(4) {
        0 => format!("{word} ({n})"),
        1 => format!("{word}{n}"),
        2 if word.len() < 5 => format!("{n}-pin {word}"),
        _ => format!("{word}-{n}"),
    }
}

/// `BSC` values keep only the nominal.
pub fn exact(key: &'static str, meaning: &'static str, v: f64) -> Dim {
    Dim {
        key,
        symbol: String::new(),
        meaning,
        min: None,
        nom: Some(round(v, 3)),
        max: None,
    }
}

pub fn around(rng: &mut Rng, key: &'static str, meaning: &'static str, v: f64, tol: f64) -> Dim {
    // Tolerances of our own, so that a remembered drawing does not give the limits.
    let t = round(tol * rng.between(0.7, 1.3), 2).max(0.01);
    limits(key, meaning, v - t, v, v + t)
}

pub fn limits(key: &'static str, meaning: &'static str, min: f64, nom: f64, max: f64) -> Dim {
    Dim {
        key,
        symbol: String::new(),
        meaning,
        min: Some(round(min, 2)),
        nom: Some(round(nom, 2)),
        max: Some(round(max, 2)),
    }
}

/// Letters of a scheme for the keys of a drawing.
pub fn letters(rng: &mut Rng, dims: &mut [Dim], scheme: Letters) {
    let mut abc: Vec<char> = "ABCDEFGHJKLMNP".chars().collect();
    abc.truncate(dims.len().max(8));
    rng.shuffle(&mut abc);
    for (i, d) in dims.iter_mut().enumerate() {
        d.symbol = match scheme {
            Letters::Alphabet => abc[i].to_string(),
            Letters::Jedec => d.key.to_owned(),
            Letters::Span => match d.key {
                "E" if d.meaning == "lead_span" => "H_{E}",
                "E1" => "E",
                "D1" => "D",
                "D" if d.meaning == "lead_span" => "H_{D}",
                "b" => "b_{p}",
                "L" => "L_{p}",
                "A1" => "A_{1}",
                "D2" => "D_{h}",
                "E2" => "E_{h}",
                k => k,
            }
            .to_owned(),
        };
    }
}

pub struct Want {
    pub family: Family,
    pub min: u32,
    pub max: u32,
}

pub fn from_table(rng: &mut Rng, want: &Want, scheme: Letters, zh: bool) -> Package {
    let of: Vec<&Outline> = known_outlines()
        .filter(|o| o.family == want.family && (want.min..=want.max).contains(&o.terminals))
        // The pin drawings know equal sides only as the outline's own: a body that cannot hold its leads is out.
        .filter(|o| quad_sides(o).is_some())
        .collect();
    assert!(
        !of.is_empty(),
        "no outline of {:?} with {} to {}",
        want.family,
        want.min,
        want.max
    );
    let o = (*rng.pick(&of)).clone();
    build(rng, &o, scheme, zh)
}

/// Leads on the horizontal and the vertical sides of a quad; (0, 0) for everything else.
fn quad_sides(o: &Outline) -> Option<(u32, u32)> {
    if !matches!(o.family, Family::Qfn | Family::Qfp) {
        return Some((0, 0));
    }
    let half = o.terminals / 2;
    if !o.terminals.is_multiple_of(2) {
        return None;
    }
    let p = o.pitch?;
    if (o.body.0 - o.body.1).abs() < 0.01 {
        return o.terminals.is_multiple_of(4).then_some((half / 2, half / 2));
    }
    let nx = ((f64::from(half) * o.body.0 / (o.body.0 + o.body.1)).round() as u32).max(1);
    let ny = half - nx;
    let fits = |n: u32, side: f64| f64::from(n) * p <= side - 0.3;
    (fits(nx, o.body.0) && fits(ny, o.body.1)).then_some((nx, ny))
}

/// Whether the tab has a number of its own, beside three leads.
pub fn numbered_tab(o: &Outline) -> bool {
    matches!(o.family, Family::SotTab | Family::PowerTab) && o.pins() == 4
}
pub fn build(rng: &mut Rng, o: &Outline, scheme: Letters, zh: bool) -> Package {
    let shape = match o.family {
        Family::So | Family::Son => Shape::Dual,
        Family::Qfn | Family::Qfp => Shape::Quad,
        Family::Sod | Family::MoldedDiode | Family::Chip => Shape::Diode,
        _ => Shape::Transistor,
    };
    let leaded = o.family.leaded();
    let pitch = o.pitch.unwrap_or(0.0);
    let (across, along) = o.body;
    let big = across > 5.0;
    let mut dims = Vec::new();
    let height = match o.family {
        Family::So if pitch > 0.9 => 1.65,
        Family::So => 1.05,
        Family::Qfp => 1.5,
        Family::Son | Family::Qfn => 0.8,
        Family::PowerTab => 2.3,
        Family::MoldedDiode => 2.2,
        Family::SotTab | Family::Sot89 => 1.6,
        _ => 1.1,
    };
    dims.push(around(rng, "A", "height", height, 0.1));
    let standoff = if leaded { 0.1 } else { 0.03 };
    dims.push(limits(
        "A1",
        "standoff",
        0.0,
        standoff * 0.5,
        standoff + round(rng.between(0.0, 0.05), 2),
    ));
    let lead = match shape {
        Shape::Diode => across.min(along) * 0.55,
        _ if o.family == Family::PowerTab => 0.76,
        _ if o.family == Family::SotTab => 0.7,
        _ => (pitch * if leaded { 0.36 } else { 0.46 }).min(0.45),
    };
    dims.push(around(
        rng,
        "b",
        "lead_width",
        lead,
        if lead > 0.3 { 0.06 } else { 0.03 },
    ));
    if leaded && shape != Shape::Diode {
        dims.push(around(rng, "c", "lead_thickness", 0.15, 0.04));
    }
    let body_tol = if big { 0.15 } else { 0.1 };
    // Between two terminals the body's length runs from one to the other.
    let (first, second) = if shape == Shape::Diode {
        ("body_width", "body_length")
    } else {
        ("body_length", "body_width")
    };
    match (shape, leaded) {
        (Shape::Quad, true) => {
            dims.push(around(rng, "D", "lead_span", along + o.lead_span - across, 0.2));
            dims.push(around(rng, "D1", "body_length", along, body_tol));
        }
        _ => dims.push(around(rng, "D", first, along, body_tol)),
    }
    if leaded {
        dims.push(around(rng, "E", "lead_span", o.lead_span, 0.2));
        dims.push(around(rng, "E1", second, across, body_tol));
    } else {
        dims.push(around(rng, "E", "body_width", across, body_tol));
    }
    if let Some((x, y)) = o.exposed_pad {
        dims.push(around(rng, "D2", "pad_length", y, 0.1));
        dims.push(around(rng, "E2", "pad_width", x, 0.1));
    }
    if pitch > 0.0 {
        dims.push(exact("e", "pitch", pitch));
        if shape == Shape::Transistor {
            dims.push(exact(
                "e1",
                "other",
                pitch * if o.terminals == 8 { 3.0 } else { 2.0 },
            ));
        }
    }
    let foot = if leaded {
        ((o.lead_span - across) / 2.0 * 0.55).clamp(0.25, 1.4)
    } else {
        0.4_f64.min(across * 0.2)
    };
    dims.push(around(rng, "L", "lead_length", foot, 0.12_f64.min(foot * 0.3)));
    if scheme == Letters::Alphabet {
        // Such tables are sorted by their letters, not by what the letters mean.
        letters(rng, &mut dims, scheme);
        dims.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    } else {
        letters(rng, &mut dims, scheme);
    }

    let mut pkg = Package {
        shape,
        printed: spelling(rng, o, zh),
        code: String::new(),
        // The pad under the body is no lead; a sheet that says QFN24 counts 24. Nor is a tab, also where it has a number.
        terminals: o.pins() - u32::from(o.exposed_pad.is_some()) - u32::from(numbered_tab(o)),
        outline: Some(o.clone()),
        standard: standard_of(o),
        dims,
        lands: Vec::new(),
        grid: quad_sides(o).unwrap_or_default(),
        body: o.body,
        span: o.lead_span,
        pitch,
        ep: o.exposed_pad,
    };
    pkg.lands = lands(rng, &pkg, lead, foot);
    pkg
}

fn lands(rng: &mut Rng, p: &Package, lead: f64, foot: f64) -> Vec<Dim> {
    let length = round(
        foot + if p.span > p.body.0 + 0.1 { 0.65 } else { 0.35 } + rng.between(0.0, 0.15),
        2,
    );
    let width = round(
        if p.pitch > 0.0 {
            (lead + 0.08).min(p.pitch - 0.12)
        } else {
            lead + 0.2
        },
        2,
    );
    let centres = round(p.span + 0.3 - length + rng.between(0.0, 0.2), 2);
    let mut v = vec![
        exact("X", "pad_length", length),
        exact("Y", "pad_width", width),
        exact("C", "other", centres),
    ];
    if p.pitch > 0.0 {
        v.push(exact("P", "pitch", p.pitch));
    }
    for d in &mut v {
        d.symbol = d.key.to_owned();
    }
    v
}

pub fn ball_grid(rng: &mut Rng, scheme: Letters) -> Package {
    let pitch = *rng.pick(&[0.4, 0.5, 0.65, 0.8]);
    let nx = rng.range(5, 9) as u32;
    let ny = if rng.chance(0.6) {
        nx
    } else {
        rng.range(5, 9) as u32
    };
    grid(rng, scheme, pitch, nx, ny)
}

/// A square grid of more balls than the small sheets have.
pub fn large_grid(rng: &mut Rng, scheme: Letters, side: u32) -> Package {
    let pitch = *rng.pick(&[0.65, 0.8, 1.0]);
    grid(rng, scheme, pitch, side, side)
}

fn grid(rng: &mut Rng, scheme: Letters, pitch: f64, nx: u32, ny: u32) -> Package {
    let edge = rng.between(0.6, 1.1);
    let side = |n: u32| (((f64::from(n - 1) * pitch + edge) * 10.0).ceil()) / 10.0;
    let (across, along) = (side(nx), side(ny));
    let n = nx * ny;
    let mut dims = vec![
        around(rng, "A", "height", 0.9, 0.1),
        around(rng, "A1", "standoff", pitch * 0.4, 0.04),
        around(rng, "b", "lead_width", pitch * 0.55, 0.05),
        // Row A holds ball 1 and runs across the drawing.
        around(rng, "D", "body_width", along, 0.1),
        around(rng, "E", "body_length", across, 0.1),
        exact("e", "pitch", pitch),
        exact("e1", "other", f64::from(ny - 1) * pitch),
    ];
    letters(rng, &mut dims, scheme);
    let word = *rng.pick(&["FBGA", "VFBGA", "UFBGA", "DSBGA"]);
    let printed = if rng.chance(0.5) {
        format!("{word}{n}")
    } else {
        format!("{word} ({n})")
    };
    Package {
        shape: Shape::Ball,
        printed,
        code: String::new(),
        terminals: n,
        outline: None,
        standard: None,
        dims,
        lands: Vec::new(),
        grid: (nx, ny),
        body: (across, along),
        span: across,
        pitch,
        ep: None,
    }
}

/// A module on pins; `grid` is (0, pins).
pub fn module(rng: &mut Rng, pins: u32) -> Package {
    let pitch = *rng.pick(&[2.54, 5.08, 3.5, 2.0]);
    let rows = f64::from(pins.div_ceil(2));
    let along = round((rows - 1.0) * pitch + rng.between(4.0, 9.0), 1);
    let across = round(rng.between(14.0, 28.0), 1);
    let span = round(across - rng.between(3.0, 5.5), 2);
    let tol = 0.5;
    let fixed = |key, meaning, v: f64, t: f64| limits(key, meaning, v - t, v, v + t);
    let dims = vec![
        fixed("E", "body_width", across, tol),
        fixed("D", "body_length", along, tol),
        fixed("A", "height", round(rng.between(7.0, 12.0), 1), tol),
        exact("b", "lead_width", 1.0),
        fixed("e", "pitch", pitch, 0.1),
        // The pins stand under the body, so this is no span from lead tip to lead tip.
        fixed("E1", "other", span, 0.1),
        fixed("L", "lead_length", round(rng.between(3.0, 5.0), 1), tol),
    ];
    Package {
        shape: Shape::Module,
        printed: format!("DIP-{pins} module"),
        code: String::new(),
        terminals: pins,
        outline: None,
        standard: None,
        dims,
        lands: Vec::new(),
        grid: (0, pins),
        body: (across, along),
        span,
        pitch,
        ep: None,
    }
}

/// Where the leads of a transistor outline sit: number, position along the body, lower row, tab.
pub struct Lead {
    pub number: String,
    pub x: f64,
    pub lower: bool,
    pub tab: bool,
}

pub fn leads(p: &Package) -> Vec<Lead> {
    let Some(o) = &p.outline else {
        return Vec::new();
    };
    let at = |k: f64| 0.5 + k * p.pitch / p.body.1;
    let lead = |n: u32, k: f64, lower: bool| Lead {
        number: n.to_string(),
        x: at(k),
        lower,
        tab: false,
    };
    match (o.numbering, o.terminals) {
        (Numbering::TabIs(tab), n) => {
            let mut v: Vec<Lead> = match n {
                3 => vec![lead(1, -1.0, true), lead(3, 1.0, true)],
                _ => vec![lead(1, -1.0, true), lead(2, 0.0, true), lead(3, 1.0, true)],
            };
            v.push(Lead {
                number: tab.to_string(),
                x: 0.5,
                lower: false,
                tab: true,
            });
            v
        }
        (_, 3) => vec![lead(1, -1.0, true), lead(2, 1.0, true), lead(3, 0.0, false)],
        (_, 5) => vec![
            lead(1, -1.0, true),
            lead(2, 0.0, true),
            lead(3, 1.0, true),
            lead(4, 1.0, false),
            lead(5, -1.0, false),
        ],
        (_, n) => {
            let half = n / 2;
            let mid = (f64::from(half) - 1.0) / 2.0;
            (0..half)
                .map(|i| lead(i + 1, f64::from(i) - mid, true))
                .chain((0..half).map(|i| lead(half + i + 1, mid - f64::from(i), false)))
                .collect()
        }
    }
}
