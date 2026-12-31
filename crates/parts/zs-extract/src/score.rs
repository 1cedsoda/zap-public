//! Accuracy against a gold entry, with the tolerances of the POC goal.

use crate::{Extraction, GoldEntry, Score};
use zs_identity::PackageName;
use zs_model::{Unit, Value};

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_uppercase()
}

pub(crate) fn same_package(a: &str, b: &str) -> bool {
    match (PackageName::parse(a), PackageName::parse(b)) {
        (Some(x), Some(y)) => x.name() == y.name(),
        _ => {
            let alnum = |s: &str| {
                s.chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
                    .to_uppercase()
            };
            alnum(a) == alnum(b)
        }
    }
}

fn near(a: f64, b: f64) -> bool {
    if b == 0.0 {
        a.abs() <= 1e-9
    } else {
        (a - b).abs() <= 0.02 * b.abs()
    }
}

fn near_opt(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => near(x, y),
        _ => false,
    }
}

/// Values within 2 %; ranges on both ends; text case-insensitively.
pub(crate) fn close(got: &Value, gold: &Value) -> bool {
    match (got, gold) {
        (Value::Quantity { value: a, unit: ua }, Value::Quantity { value: b, unit: ub }) => {
            ua == ub && near(*a, *b)
        }
        (
            Value::Range {
                min: a0,
                max: a1,
                unit: ua,
            },
            Value::Range {
                min: b0,
                max: b1,
                unit: ub,
            },
        ) => ua == ub && near_opt(*a0, *b0) && near_opt(*a1, *b1),
        (Value::Text { text: a }, Value::Text { text: b }) => a.trim().eq_ignore_ascii_case(b.trim()),
        _ => match (got.as_f64(), gold.as_f64()) {
            (Some(a), Some(b)) => near(a, b),
            _ => got == gold,
        },
    }
}

/// Pitch in mm of an extracted `pitch` value (stored in metres, the base unit).
fn pitch_mm(v: &Value) -> Option<f64> {
    match v {
        Value::Quantity {
            value,
            unit: Unit::Metre,
        } => Some(value * 1000.0),
        other => other.as_f64(),
    }
}

pub(crate) fn score(got: &Extraction, gold: &GoldEntry) -> Score {
    let pins_correct = gold
        .pins
        .iter()
        .filter(|(n, name)| {
            got.pins
                .iter()
                .any(|p| norm(&p.number) == norm(n) && crate::pin_role(&p.name) == crate::pin_role(name))
        })
        .count();
    let package_correct = got
        .values
        .iter()
        .filter(|v| v.property == "package")
        .find_map(|v| v.value.as_text())
        .is_some_and(|p| same_package(p, &gold.package));
    let pitch_correct = gold.pitch.map(|want| {
        got.values
            .iter()
            .filter(|v| v.property == "pitch")
            .find_map(|v| pitch_mm(&v.value))
            .is_some_and(|mm| (mm - want).abs() <= 0.01 + 1e-9)
    });
    let values_correct = gold
        .values
        .iter()
        .filter(|(prop, want)| {
            got.values
                .iter()
                .any(|v| &v.property == prop && close(&v.value, want))
        })
        .count();
    Score {
        pins_correct,
        pins_total: gold.pins.len(),
        package_correct,
        pitch_correct,
        values_correct,
        values_total: gold.values.len(),
    }
}
