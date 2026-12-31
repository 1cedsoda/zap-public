//! ngspice's raw file, as server mode writes it to standard output: a text header mixed with messages, then
//! `Binary:` and little-endian doubles, point by point. The header's number of points is always 0 there; the
//! true one is in the last line of standard error (`@@@ <offset> <points>`).

use zap_solvers::sim::{Analysis, Axis, Quantity, Request, SimError, Trace};

use crate::sim::ngspice::deck::Names;

const BINARY: &[u8] = b"Binary:\n";
/// What ngspice writes between the numbers about four times a second: this, a number and a carriage return.
const PROGRESS: &[u8] = b" Reference value : ";
/// Longer than any number there.
const PROGRESS_NUMBER: usize = 24;

/// The vectors of one analysis.
#[derive(Debug, PartialEq)]
pub struct Table {
    pub complex: bool,
    pub names: Vec<String>,
    /// Per vector the (real, imaginary) values.
    pub columns: Vec<Vec<(f64, f64)>>,
}

/// The number of points a complete run reported.
pub fn points(log: &str) -> Option<usize> {
    let line = log.lines().rev().find(|l| l.starts_with("@@@"))?;
    line.split_whitespace()
        .nth(2)?
        .parse()
        .ok()
        .filter(|points| *points > 0)
}

/// `data` without the reports of progress in it. A piece of numbers that looks like one makes the length wrong, which
/// is refused.
fn without_progress(mut data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    while let Some(at) = data.windows(PROGRESS.len()).position(|w| w == PROGRESS) {
        let number = &data[at + PROGRESS.len()..];
        let end = number.iter().take(PROGRESS_NUMBER).position(|b| *b == b'\r');
        let Some(end) = end else { break };
        out.extend_from_slice(&data[..at]);
        data = &number[end + 1..];
    }
    out.extend_from_slice(data);
    out
}
pub fn parse(output: &[u8], points: usize) -> Result<Table, SimError> {
    let start = output
        .windows(BINARY.len())
        .position(|w| w == BINARY)
        .ok_or_else(|| SimError::bad_output("no data".to_owned()))?;
    let header = String::from_utf8_lossy(&output[..start]);
    let complex = header
        .lines()
        .any(|l| l.strip_prefix("Flags:").is_some_and(|f| f.contains("complex")));
    let mut names = Vec::new();
    for line in header.lines() {
        // `<tab>0<tab>time<tab>time`; messages between the header lines look different.
        let mut fields = line.split('\t');
        if let (Some(""), Some(index), Some(name)) = (fields.next(), fields.next(), fields.next())
            && index.parse() == Ok(names.len())
        {
            names.push(name.to_ascii_lowercase());
        }
    }
    let numbers = if complex { 2 } else { 1 };
    let data = without_progress(&output[start + BINARY.len()..]);
    let expected = points
        .checked_mul(names.len() * numbers * 8)
        .filter(|n| *n > 0 && *n == data.len());
    if expected.is_none() {
        return Err(SimError::bad_output(format!(
            "{} bytes for {points} points of {} vectors",
            data.len(),
            names.len()
        )));
    }
    let mut columns = vec![Vec::with_capacity(points); names.len()];
    let mut values = data
        .as_chunks::<8>()
        .0
        .iter()
        .map(|bytes| f64::from_le_bytes(*bytes));
    for _ in 0..points {
        for column in &mut columns {
            let real = values.next().unwrap_or(f64::NAN);
            let imaginary = if complex {
                values.next().unwrap_or(f64::NAN)
            } else {
                0.0
            };
            if !(real.is_finite() && imaginary.is_finite()) {
                return Err(SimError::engine_failed(
                    "the solution has values that are no finite numbers".to_owned(),
                ));
            }
            column.push((real, imaginary));
        }
    }
    Ok(Table {
        complex,
        names,
        columns,
    })
}

/// The axis and the probes' traces out of the table.
pub fn traces(
    table: &Table,
    request: &Request,
    names: &Names,
) -> Result<(Option<Axis>, Vec<Trace>), SimError> {
    let quantity = match request.analysis {
        Analysis::OperatingPoint => None,
        Analysis::DcSweep { .. } => Some(Quantity::Sweep),
        Analysis::Ac { .. } => Some(Quantity::Frequency),
        Analysis::Transient { .. } => Some(Quantity::Time),
    };
    let real = |column: &[(f64, f64)]| column.iter().map(|v| v.0).collect::<Vec<f64>>();
    // The scale is always the first vector.
    let axis = match (quantity, table.columns.first()) {
        (Some(quantity), Some(column)) => Some(Axis {
            quantity,
            values: real(column),
        }),
        _ => None,
    };
    let traces = request
        .probes
        .iter()
        .map(|probe| {
            let vector = names.vector(probe).unwrap_or_default();
            let column = table
                .names
                .iter()
                .position(|n| *n == vector)
                .and_then(|i| table.columns.get(i))
                .ok_or_else(|| SimError::bad_output(format!("no vector `{vector}` for {probe:?}")))?;
            Ok(Trace {
                probe: probe.clone(),
                real: real(column),
                imaginary: if table.complex {
                    column.iter().map(|v| v.1).collect()
                } else {
                    Vec::new()
                },
            })
        })
        .collect::<Result<_, SimError>>()?;
    Ok((axis, traces))
}
