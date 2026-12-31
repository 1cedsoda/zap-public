//! What every [`CadKernel`] must answer (docs 11, "Ports"): models of our own whose measures are known, compared
//! with tolerances, and files it must refuse. `tools/occt/conformance.py` draws the files.

use std::time::Duration;

use zap_base::num::Nm;

use crate::cad::align::{SeatRule, Up, by_seating_plane};
use crate::cad::{CadKernel, Model, SCHEMA, Tessellation};

/// A file with what is known about it.
#[derive(Clone, Copy, Debug)]
pub struct Case {
    pub name: &'static str,
    pub step: &'static [u8],
    /// The box in the file's coordinates, in micrometers.
    pub min: [i64; 3],
    pub max: [i64; 3],
    /// In mm³, with the relative error the tessellation of round faces may leave.
    pub volume: f64,
    pub tolerance: f64,
    /// Every color, sorted, with how many parts have it.
    pub colors: &'static [([u8; 3], usize)],
    /// The direction away from the board and what the part rests on, with the height of that plane in the file.
    pub up: Up,
    pub rule: SeatRule,
    pub seat: i64,
}

/// The files with their measures.
pub fn cases() -> Vec<Case> {
    vec![
        // An SO-8 in millimeters, `+z` up, off the origin: a housing with a white mark as one colored face, and
        // eight instances of one lead, four of them turned, standing 0.1 mm below it.
        Case {
            name: "so8",
            step: include_bytes!("conformance/so8.step"),
            min: [7_000, -2_450, 500],
            max: [13_000, 2_450, 2_000],
            volume: 3.9 * 4.9 * 1.4 + 8.0 * 0.35 * 0.4,
            tolerance: 1e-6,
            colors: &[([40, 40, 40], 1), ([200, 200, 205], 8), ([255, 255, 255], 1)],
            up: Up::PosZ,
            rule: SeatRule::Contacts,
            seat: 500,
        },
        // A pin header 1x4 in inches, `+y` up, with round pins 3 mm through the board.
        Case {
            name: "header_inch",
            step: include_bytes!("conformance/header_inch.step"),
            min: [-5_080, -3_000, -1_270],
            max: [5_080, 8_540, 1_270],
            volume: 10.16 * 2.54 * 2.54 + 4.0 * 0.32 * 0.32 * core::f64::consts::PI * 11.54,
            tolerance: 0.01,
            colors: &[([48, 48, 54], 1), ([212, 175, 55], 4)],
            up: Up::PosY,
            rule: SeatRule::Housing,
            seat: 0,
        },
    ]
}

/// Imports `case` and says what is wrong with the answer.
pub fn check(kernel: &dyn CadKernel, case: &Case, timeout: Duration) -> Result<Model, String> {
    let fail = |what: String| Err(format!("{}: {what}", case.name));
    let model = kernel
        .import(case.step, &Tessellation::default(), timeout)
        .map_err(|e| format!("{}: {e} {}", case.name, e.detail()))?;
    if model.schema != SCHEMA {
        return fail(format!("schema {}", model.schema));
    }
    if kernel.engine().ok().as_ref() != Some(&model.engine) {
        return fail(format!("the answer is from {:?}", model.engine));
    }
    let near = |a: Nm, um: i64| (a.0 - um * 1000).abs() <= 1000;
    let Some((min, max)) = model.bounds() else {
        return fail("no vertex".to_owned());
    };
    if (0..3).any(|k| !near(min[k], case.min[k]) || !near(max[k], case.max[k])) {
        return fail(format!("the box is {min:?} to {max:?}"));
    }
    // Positive only when the triangles look outward, so a turned or mirrored instance shows here too.
    let volume = volume(&model);
    if (volume - case.volume).abs() > case.tolerance * case.volume {
        return fail(format!("the volume is {volume} mm^3, expected {}", case.volume));
    }
    let mut colors: Vec<([u8; 3], usize)> = Vec::new();
    for part in &model.parts {
        let Some([r, g, b, 255]) = part.color else {
            return fail(format!("`{}` has the color {:?}", part.name, part.color));
        };
        match colors.iter_mut().find(|(c, _)| *c == [r, g, b]) {
            Some((_, n)) => *n += 1,
            None => colors.push(([r, g, b], 1)),
        }
    }
    colors.sort_unstable();
    if colors != case.colors {
        return fail(format!("the colors are {colors:?}"));
    }
    let Some(aligned) = by_seating_plane(&model, case.up) else {
        return fail("no seating plane".to_owned());
    };
    if aligned.seat.rule != case.rule || !near(aligned.seat.height, case.seat) {
        return fail(format!("it rests on {:?}", aligned.seat));
    }
    Ok(model)
}

/// The volume the triangles enclose, in mm³.
fn volume(model: &Model) -> f64 {
    let mut six = 0.0;
    for part in &model.parts {
        for t in part.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| {
                part.positions
                    .get(i as usize)
                    .map_or([0.0; 3], |p| p.map(Nm::to_mm_f64))
            });
            six += a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0]);
        }
    }
    six / 6.0
}

/// Checks that the kernel refuses what holds no model instead of answering with nothing.
pub fn check_refusals(kernel: &dyn CadKernel, timeout: Duration) -> Result<(), String> {
    let coarse = Tessellation {
        chord: Nm::ZERO,
        ..Tessellation::default()
    };
    let so8 = cases().first().map_or(&[][..], |c| c.step);
    for (name, step, tessellation, code) in [
        ("an empty file", &b""[..], Tessellation::default(), "cad.invalid"),
        (
            "an archive",
            b"PK\x03\x04",
            Tessellation::default(),
            "cad.invalid",
        ),
        ("no tolerance", so8, coarse, "cad.invalid"),
    ] {
        match kernel.import(step, &tessellation, timeout) {
            Err(e) if e.code() == code => {}
            Err(e) => return Err(format!("{name}: {} instead of {code}", e.code())),
            Ok(_) => return Err(format!("{name}: answered instead of {code}")),
        }
    }
    Ok(())
}
