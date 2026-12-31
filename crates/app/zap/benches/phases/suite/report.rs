//! Median, minimum and maximum per phase, as a table or as JSON. Times are printed in milliseconds with
//! microsecond resolution.

use std::time::Duration;

use super::run::{Measurement, Phase};

/// Median, minimum and maximum of some samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    pub median: Duration,
    pub min: Duration,
    pub max: Duration,
}

impl Stats {
    /// `None` without samples. The median of an even count is the mean of the two middle samples.
    pub fn of(samples: &[Duration]) -> Option<Stats> {
        let mut sorted = samples.to_vec();
        sorted.sort();
        let n = sorted.len();
        let (min, max) = (*sorted.first()?, *sorted.last()?);
        let median = if n % 2 == 1 {
            sorted[n / 2]
        } else {
            (sorted[n / 2 - 1] + sorted[n / 2]) / 2
        };
        Some(Stats { median, min, max })
    }
}

/// `d` in milliseconds with three decimals.
pub fn ms(d: Duration) -> String {
    let us = d.as_micros();
    format!("{}.{:03}", us / 1000, us % 1000)
}

/// The human-readable report.
pub fn table(measurements: &[Measurement]) -> String {
    let mut out = String::new();
    let repeat = measurements.first().map_or(0, |m| m.repeat);
    out.push_str(&format!(
        "zap-bench: wall clock, {repeat} repetition(s) per size, milliseconds (median / min / max)\n\n"
    ));
    out.push_str(&format!(
        "{:<8} {:>6} {:>5} {:>7} {:>9} {:>6} {:>5} {:>6} {:>8} {:>7}\n",
        "size", "blocks", "files", "lines", "instances", "nets", "rects", "tracks", "warnings", "errors"
    ));
    for m in measurements {
        out.push_str(&format!(
            "{:<8} {:>6} {:>5} {:>7} {:>9} {:>6} {:>5} {:>6} {:>8} {:>7}\n",
            m.size.name,
            m.size.shape.blocks,
            m.files,
            m.lines,
            m.instances,
            m.nets,
            m.size.rects,
            m.size.tracks,
            m.warnings,
            m.errors.len()
        ));
    }
    out.push('\n');
    out.push_str(&format!(
        "{:<8} {:<14} {:>11} {:>11} {:>11}\n",
        "size", "phase", "median", "min", "max"
    ));
    for m in measurements {
        for phase in Phase::ALL {
            let Some(stats) = m.samples.get(&phase).and_then(|s| Stats::of(s)) else {
                continue;
            };
            out.push_str(&format!(
                "{:<8} {:<14} {:>11} {:>11} {:>11}\n",
                m.size.name,
                phase.name(),
                ms(stats.median),
                ms(stats.min),
                ms(stats.max)
            ));
        }
    }
    for m in measurements {
        let runs = m.runs;
        out.push_str(&format!(
            "\n{}: the edit of one file ran {} files, {} units, {} fragments again\n",
            m.size.name, runs.parsed, runs.units, runs.fragments
        ));
        if let Some(s) = m.sheets {
            out.push_str(&format!(
                "{}: its {} sheets have {} crossings, {} squares of wire, {} labelled nets, {} backward pairs, {} squares \
                 of area\n",
                m.size.name,
                m.size.shape.blocks + 1,
                s.crossings,
                s.wire,
                s.labelled,
                s.backward,
                s.area
            ));
        }
        for error in &m.errors {
            out.push_str(&format!("{}: error: {error}\n", m.size.name));
        }
    }
    out
}

/// The report as one JSON object: `{"repeat": k, "sizes": [..]}`, phases in report order, times in
/// milliseconds.
pub fn json(measurements: &[Measurement]) -> String {
    let repeat = measurements.first().map_or(0, |m| m.repeat);
    let sizes: Vec<String> = measurements.iter().map(size_json).collect();
    format!("{{\"repeat\":{repeat},\"sizes\":[{}]}}\n", sizes.join(","))
}

fn size_json(m: &Measurement) -> String {
    let mut phases = Vec::new();
    for phase in Phase::ALL {
        let Some(samples) = m.samples.get(&phase) else {
            continue;
        };
        let Some(stats) = Stats::of(samples) else {
            continue;
        };
        let all: Vec<String> = samples.iter().map(|d| ms(*d)).collect();
        phases.push(format!(
            "\"{}\":{{\"median_ms\":{},\"min_ms\":{},\"max_ms\":{},\"samples_ms\":[{}]}}",
            phase.name(),
            ms(stats.median),
            ms(stats.min),
            ms(stats.max),
            all.join(",")
        ));
    }
    let errors: Vec<String> = m.errors.iter().map(|e| string(e)).collect();
    let sheets = m.sheets.map_or_else(
        || "null".to_owned(),
        |s| {
            format!(
                "{{\"crossings\":{},\"wire\":{},\"labelled\":{},\"backward\":{},\"area\":{}}}",
                s.crossings, s.wire, s.labelled, s.backward, s.area
            )
        },
    );
    format!(
        "{{\"name\":{},\"blocks\":{},\"block_files\":{},\"channels\":{},\"files\":{},\"lines\":{},\"bytes\":{},\
         \"instances\":{},\"nets\":{},\"rects\":{},\"tracks\":{},\"warnings\":{},\"errors\":[{}],\
         \"edit_runs\":{{\"parsed\":{},\"units\":{},\"fragments\":{}}},\"sheets\":{sheets},\"phases\":{{{}}}}}",
        string(&m.size.name),
        m.size.shape.blocks,
        m.size.shape.modules(),
        m.size.shape.channels,
        m.files,
        m.lines,
        m.bytes,
        m.instances,
        m.nets,
        m.size.rects,
        m.size.tracks,
        m.warnings,
        errors.join(","),
        m.runs.parsed,
        m.runs.units,
        m.runs.fragments,
        phases.join(",")
    )
}

/// `text` as a JSON string literal.
pub fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
