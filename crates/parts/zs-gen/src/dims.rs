use zs_identity::{Family, Outline};
use zs_ir::{IR_VERSION, Package, Pt};

/// What a land pattern and a body need beyond the outline: lead feet, height, tabs. The outline gives the
/// drawing; these are nominal values (JEDEC, EIAJ and maker drawings) for its family and size.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Dims {
    pub family: Family,
    /// Lands without an exposed pad, a tab included.
    pub terminals: u32,
    /// Lead pitch; for corner electrodes the row distance. Zero for two terminals.
    pub pitch: f64,
    /// Lead tip to lead tip across the package, or the outer extent of the electrodes.
    pub span: f64,
    /// Lead foot length that sits on the land.
    pub lead_len: f64,
    pub lead_w: f64,
    /// Body across and along the lead rows.
    pub body: Pt,
    pub height: f64,
    pub exposed_pad: Option<Pt>,
}

/// Bottom electrodes of SMD ceramic crystals and oscillators by terminal count and body size in mm:
/// (height, electrode centre x, electrode centre y, electrode length x, electrode width y).
/// Typical datasheet values; the electrodes sit inside the body outline.
fn crystal(n: u32, body: (f64, f64)) -> Option<(f64, f64, f64, f64, f64)> {
    let tenths = |v: f64| (v * 10.0).round() as u32;
    Some(match (n, (tenths(body.0), tenths(body.1))) {
        (2, (20, 12)) => (0.6, 0.7, 0.0, 0.5, 1.0),
        (2, (32, 15)) => (0.9, 1.2, 0.0, 0.8, 1.4),
        (2, (50, 32)) => (1.2, 1.75, 0.0, 1.5, 2.2),
        (2, (70, 50)) => (1.3, 2.5, 0.0, 2.0, 2.8),
        (4, (20, 16)) => (0.5, 0.7, 0.55, 0.6, 0.45),
        (4, (25, 20)) => (0.55, 0.875, 0.7, 0.75, 0.6),
        (4, (32, 25)) => (0.75, 1.1, 0.85, 1.0, 0.8),
        (4, (50, 32)) => (1.1, 1.65, 1.0, 1.2, 0.9),
        (4, (70, 50)) => (1.3, 2.75, 1.35, 1.5, 1.3),
        _ => return None,
    })
}

/// (lead foot, lead width, height) of a two-row gull-wing package.
fn so_leads(o: &Outline, pitch: f64) -> (f64, f64, f64) {
    let across = o.body.0;
    if pitch >= 1.0 {
        return match across {
            w if w < 4.6 => (0.835, 0.41, 1.75),
            w if w < 6.0 => (0.65, 0.41, 2.0),
            _ => (0.835, 0.41, 2.65),
        };
    }
    let fine = |wide: f64| match pitch {
        p if p >= 0.6 => wide,
        p if p >= 0.5 => 0.22,
        _ => 0.18,
    };
    match across {
        w if w < 2.7 => (0.25, 0.2, 0.9),
        w if w < 3.5 => (0.55, fine(0.3), 1.1),
        w if w < 4.2 => (0.6, fine(0.3), 1.5),
        w if w < 5.0 => (0.6, fine(0.25), 1.2),
        w if w < 6.0 => (0.75, fine(0.3), 2.0),
        // TSSOP on the 6.1 and 8 mm bodies, and MO-118 with its longer feet.
        _ if o.lead_span - across < 2.5 => (0.6, fine(0.25), 1.2),
        _ => (0.75, fine(0.25), 2.5),
    }
}

/// `None` for an outline whose lead dimensions no rule knows.
pub(crate) fn dims(o: &Outline) -> Option<Dims> {
    let n = o.terminals;
    let (x, y) = o.body;
    let pitch = o.pitch.unwrap_or(0.0);
    let d = |lead_len, lead_w, height| Dims {
        family: o.family,
        terminals: n,
        pitch,
        span: o.lead_span,
        lead_len,
        lead_w,
        body: Pt::new(x, y),
        height,
        exposed_pad: o.exposed_pad.map(|(a, b)| Pt::new(a, b)),
    };
    Some(match o.family {
        Family::Chip => {
            let (height, terminal) = match x {
                l if l < 0.5 => (0.13, 0.1),
                l if l < 0.8 => (0.3, 0.15),
                l if l < 1.3 => (0.35, 0.25),
                l if l < 1.8 => (0.45, 0.3),
                l if l < 2.6 => (0.6, 0.4),
                l if l < 4.0 => (0.6, 0.5),
                _ => (0.6, 0.6),
            };
            d(terminal, y, height)
        }
        // Span is the outer extent of the electrodes along x, pitch the row distance of 4-pad parts.
        Family::Crystal => {
            let (h, cx, cy, tx, ty) = crystal(n, o.body)?;
            Dims {
                pitch: 2.0 * cy,
                span: 2.0 * cx + tx,
                ..d(tx, ty, h)
            }
        }
        Family::Sod => match o.lead_span {
            s if (s - 3.7).abs() < 0.05 => d(0.6, 0.6, 1.15),
            s if (s - 3.5).abs() < 0.05 => d(0.7, 0.9, 0.95),
            s if (s - 2.5).abs() < 0.05 => d(0.35, 0.3, 0.95),
            s if (s - 1.6).abs() < 0.05 => d(0.25, 0.3, 0.6),
            // SMAF and SMBF as MDD draws them.
            s if (s - 4.65).abs() < 0.05 => d(1.0, 1.45, 1.05),
            s if (s - 5.3).abs() < 0.05 => d(1.0, 2.05, 1.2),
            _ => return None,
        },
        Family::MoldedDiode => d(
            1.2,
            match y {
                w if w < 3.0 => 1.4,
                w if w < 4.5 => 2.0,
                _ => 3.0,
            },
            2.3,
        ),
        Family::Sot => match (pitch >= 0.9, n) {
            (true, 3) if o.lead_span < 2.6 => d(0.4, 0.4, 1.0),
            (true, _) => d(0.45, 0.4, 1.1),
            (false, 8) => d(0.45, 0.3, 1.1),
            (false, 3) => d(0.3, 0.3, 0.95),
            (false, _) => d(0.3, 0.25, 0.95),
        },
        // Nominal datasheet dimensions (onsemi, Nexperia, Diodes).
        Family::SotFlat => d(
            0.2,
            0.22,
            match n {
                3 if o.lead_span > 1.4 => 0.8,
                3 => 0.5,
                _ => 0.55,
            },
        ),
        // JEDEC TO-261AA: lead span 6.7 to 7.3, tab lead 3.0 wide.
        Family::SotTab => d(0.9, 0.7, 1.6),
        // JEDEC TO-243AA: pins 1 to 3 on one side, pin 2 widens into the tab that leaves the other side; the
        // lead span runs from the pin tips to the tab tip. With five leads (Ricoh, Diodes `R5`) pins 1 and 3
        // are on one side, 4 and 5 on the other, and lead 2 runs across under the body.
        Family::Sot89 if n == 5 => d(0.8, 0.42, 1.5),
        Family::Sot89 => d(0.5, 0.45, 1.5),
        // Three lead positions on one side, the tab across. The span runs from the lead tips to the tab tip.
        Family::PowerTab if o.lead_span < 12.0 => d(1.5, 0.76, 2.3),
        Family::PowerTab => d(3.0, 0.81, 4.4),
        Family::So => {
            let (lead_len, lead_w, height) = so_leads(o, pitch);
            d(lead_len, lead_w, height)
        }
        Family::Son => d(
            if x < 1.9 { 0.3 } else { 0.4 },
            match pitch {
                p if p >= 0.6 => 0.3,
                p if p >= 0.5 => 0.25,
                _ => 0.2,
            },
            0.8,
        ),
        Family::Qfn => d(
            if x < 1.9 { 0.3 } else { 0.4 },
            match pitch {
                p if p >= 0.6 => 0.3,
                p if p >= 0.45 => 0.25,
                p if p >= 0.4 => 0.2,
                _ => 0.17,
            },
            0.85,
        ),
        Family::Qfp => d(
            0.6,
            match pitch {
                p if p >= 0.8 => 0.37,
                p if p >= 0.6 => 0.3,
                p if p >= 0.5 => 0.22,
                _ => 0.18,
            },
            1.6,
        ),
    })
}

/// The package description of an outline, or `None` when no family rule knows its leads.
pub fn package(o: &Outline) -> Option<Package> {
    let d = dims(o)?;
    // The IR's length is the side the pins run along, except for bodies that lie between two terminals.
    let (length, width) = if crate::body::along_x(o.family) {
        (d.body.x, d.body.y)
    } else {
        (d.body.y, d.body.x)
    };
    Some(Package {
        ir: IR_VERSION,
        name: o.label(),
        outline: o.form(),
        family: o.family.code().to_owned(),
        terminals: o.pins(),
        pitch: o.pitch,
        body_length: Some(length),
        body_width: Some(width),
        height: Some(d.height),
        exposed_pad: d.exposed_pad,
        std: crate::call::std_call(o),
        standards: o.standard().map(str::to_owned).into_iter().collect(),
    })
}
