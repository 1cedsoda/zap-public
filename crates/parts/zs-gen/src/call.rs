//! Which package of `std::package` draws an outline, as an expression of the type `Package`.

use zs_identity::{Family, Numbering, Outline};

use crate::dims::{Dims, dims};

/// Largest side of a body, in millimetres, whose terminations are short.
const SMALL: f64 = 1.9;

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.1001
}

fn mm(v: f64) -> String {
    let text = format!("{v:.3}");
    format!("{}mm", text.trim_end_matches('0').trim_end_matches('.'))
}

/// `, ep_width: .., ep_length: ..`, or nothing.
fn slug(d: &Dims) -> String {
    d.exposed_pad.map_or(String::new(), |ep| {
        format!(", ep_width: {}, ep_length: {}", mm(ep.x), mm(ep.y))
    })
}

/// What `GullWing` and `Qfp` have in common.
fn leads(d: &Dims) -> String {
    format!(
        "span: {}, foot: {}, lead: {}, height: {}{}",
        mm(d.span),
        mm(d.lead_len),
        mm(d.lead_w),
        mm(d.height),
        slug(d)
    )
}

fn gull_wing(d: &Dims) -> String {
    let (n, w, l, pitch) = (d.terminals, mm(d.body.x), mm(d.body.y), mm(d.pitch));
    format!(
        "GullWing {{ pins: {n}, width: {w}, length: {l}, pitch: {pitch}, {} }}",
        leads(d)
    )
}

/// Whether the pins of four sides follow from the sides: the longer one has more, one for each pitch.
fn has_four_sides(d: &Dims) -> bool {
    let half = f64::from(d.terminals) / 2.0;
    let more = (d.body.y - d.body.x) / d.pitch;
    let (beside, below) = ((half + more) / 2.0, (half - more) / 2.0);
    let whole = |v: f64| (v - v.round()).abs() < 0.1 && v >= 1.0;
    let fits = |n: f64, side: f64| (n - 1.0) * d.pitch < side;
    whole(beside) && whole(below) && fits(beside, d.body.y) && fits(below, d.body.x)
}

fn so(d: &Dims) -> Option<String> {
    let n = d.terminals;
    if !n.is_multiple_of(2) || n < 4 {
        return None;
    }
    let (across, along) = (d.body.x, d.body.y);
    if near(d.pitch, 1.27) && near(across, 3.9) {
        match d.exposed_pad {
            None => return Some(format!("Soic({n})")),
            Some(ep) if n == 8 => {
                let (w, l) = (mm(ep.x), mm(ep.y));
                return Some(format!("SoicEp8 {{ ep_width: {w}, ep_length: {l} }}"));
            }
            Some(_) => {}
        }
    }
    let tssop = match n {
        8 => Some(3.0),
        14 | 16 => Some(5.0),
        20 => Some(6.5),
        24 => Some(7.8),
        _ => None,
    };
    let is_tssop = (d.pitch - 0.65).abs() < 0.011
        && near(across, 4.4)
        && near(d.span, 6.4)
        && d.exposed_pad.is_none()
        && tssop.is_some_and(|l| near(l, along));
    Some(if is_tssop {
        format!("Tssop({n})")
    } else {
        gull_wing(d)
    })
}

fn son(d: &Dims) -> Option<String> {
    let n = d.terminals;
    // Std refuses a row of leads that is longer than the body.
    if !n.is_multiple_of(2) || f64::from(n / 2) * d.pitch > d.body.y + 0.15 {
        return None;
    }
    let short = if d.body.x < SMALL {
        ", terminal: 0.2mm .. 0.3mm"
    } else {
        ""
    };
    let (w, l, pitch) = (mm(d.body.x), mm(d.body.y), mm(d.pitch));
    Some(format!(
        "Dfn {{ pins: {n}, width: {w}, length: {l}, pitch: {pitch}{}{short} }}",
        slug(d)
    ))
}

fn qfn(d: &Dims) -> Option<String> {
    if !has_four_sides(d) {
        return None;
    }
    let (n, pitch) = (d.terminals, mm(d.pitch));
    let is_square = near(d.body.x, d.body.y) && f64::from(n / 4) * d.pitch <= d.body.x;
    Some(match d.exposed_pad {
        Some(ep) if is_square && near(ep.x, ep.y) => {
            let (body, ep) = (mm(d.body.x), mm(ep.x));
            format!("Qfn {{ pins: {n}, body: {body}, pitch: {pitch}, ep: {ep} }}")
        }
        _ => {
            let (w, l) = (mm(d.body.x), mm(d.body.y));
            format!(
                "QuadNoLead {{ pins: {n}, width: {w}, length: {l}, pitch: {pitch}{} }}",
                slug(d)
            )
        }
    })
}

/// Lands that are larger than the electrodes: by 0.2 mm on each side at the corners, by 0.1 mm at the ends.
fn crystal(d: &Dims) -> String {
    let grown = if d.terminals == 4 { 0.4 } else { 0.2 };
    let y = if d.terminals == 4 {
        format!(", y: {}", mm(d.pitch / 2.0))
    } else {
        String::new()
    };
    format!(
        "Crystal {{ pins: {}, length: {}, width: {}, height: {}, land_length: {}, land_width: {}, x: {}{y} }}",
        d.terminals,
        mm(d.body.x),
        mm(d.body.y),
        mm(d.height),
        mm(d.lead_len + grown),
        mm(d.lead_w + grown),
        mm((d.span - d.lead_len) / 2.0)
    )
}

/// The call and its number of pads; `None` where no package of std has these pads. A chip gets the body of a capacitor.
pub fn std_call(o: &Outline) -> Option<String> {
    let d = &dims(o)?;
    let is = |l: f64, w: f64| near(d.body.x, l) && near(d.body.y, w);
    let is_cathode_first = o.numbering == Numbering::Polarized { cathode: 1 };
    let tab = match o.numbering {
        Numbering::TabIs(n) => n,
        _ => 0,
    };
    let n = d.terminals;
    match o.family {
        Family::Chip => {
            let sizes = [
                (0.4, 0.2, "I01005"),
                (0.6, 0.3, "I0201"),
                (1.0, 0.5, "I0402"),
                (1.6, 0.8, "I0603"),
                (2.0, 1.25, "I0805"),
                (3.2, 1.6, "I1206"),
                (3.2, 2.5, "I1210"),
                (4.5, 3.2, "I1812"),
                (5.0, 2.5, "I2010"),
                (6.3, 3.2, "I2512"),
            ];
            let close = |a: f64, b: f64| (a - b).abs() <= 0.0501 * b.max(1.0);
            let of = |(l, w, _): &&(f64, f64, &str)| close(d.body.x, *l) && close(d.body.y, *w);
            Some(format!("ChipCap({})", sizes.iter().find(of)?.2))
        }
        Family::Crystal if n == 4 && is(3.2, 2.5) => Some("Crystal3225".into()),
        Family::Crystal => Some(crystal(d)),
        Family::Sod | Family::MoldedDiode if !is_cathode_first => None,
        Family::Sod | Family::MoldedDiode => {
            // Makers state the body of a SOD-123 between 2.6 and 2.8 mm; the flat leads of a SOD-123F end earlier.
            let known = [
                (2.7, 1.6, 3.7, "Sod123"),
                (2.6, 1.6, 3.5, "Sod123F"),
                (1.7, 1.3, 2.5, "Sod323"),
                (1.2, 0.8, 1.6, "Sod523"),
                (4.3, 2.6, 5.2, "Sma"),
                (4.3, 3.6, 5.4, "Smb"),
                (6.9, 5.9, 7.95, "Smc"),
                (3.5, 2.55, 4.65, "Smaf"),
                (4.3, 3.6, 5.3, "Smbf"),
            ];
            // The body decides, and the span between two of one body.
            let off = |(_, _, span, _): &&(f64, f64, f64, &str)| ((d.span - span).abs() * 1000.0) as i64;
            let of = |(l, w, span, _): &&(f64, f64, f64, &str)| is(*l, *w) && (d.span - span).abs() < 0.151;
            Some(known.iter().filter(of).min_by_key(off)?.3.to_owned())
        }
        // `Sot23` has the body of MO-178; the narrower TO-236 goes by its dimensions.
        Family::Sot if near(d.pitch, 0.95) && matches!(n, 3 | 5 | 6) && near(d.body.x, 1.6) => {
            Some(format!("Sot23({n})"))
        }
        Family::Sot | Family::SotFlat => matches!(n, 3 | 5 | 6 | 8).then(|| gull_wing(d)),
        Family::SotTab => match tab {
            4 => Some("Sot223".into()),
            2 => Some("Sot223Tab2".into()),
            _ => None,
        },
        Family::Sot89 => matches!(n, 3 | 5).then(|| format!("Sot89({n})")),
        Family::PowerTab => match (d.body.y < 7.0, tab) {
            (true, 2) => Some("To252".into()),
            (true, 4) => Some("To252Tab4".into()),
            (false, 2) => Some("To263 {}".into()),
            (false, 4) => Some("To263 { tab: 4 }".into()),
            _ => None,
        },
        Family::So => so(d),
        Family::Son => son(d),
        Family::Qfn => qfn(d),
        Family::Qfp => has_four_sides(d).then(|| {
            let (w, l, pitch) = (mm(d.body.x), mm(d.body.y), mm(d.pitch));
            format!(
                "Qfp {{ pins: {n}, width: {w}, length: {l}, pitch: {pitch}, {} }}",
                leads(d)
            )
        }),
    }
}
