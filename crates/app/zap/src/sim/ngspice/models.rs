//! Vendor model text reduced to definitions. ngspice executes `.control` blocks and even comments that
//! start with `*#` (both can call a shell), `.include` and some code models read files, and `d_process`
//! starts programs. So this is a list of what may pass, not of what may not: anything unknown is refused,
//! comments are dropped, and ngspice gets the lines rebuilt from what was checked.

use std::collections::BTreeMap;

use zap_solvers::sim::{Element, SimError};

/// Dot lines that define something. `.global` is missing: it would join nodes across instances.
const CARDS: [&str; 9] = [
    ".model", ".subckt", ".ends", ".param", ".func", ".if", ".elseif", ".else", ".endif",
];

/// Model types: the built-in devices, then the code models without files, processes or foreign libraries
/// (`filesource`, `table2d`, `table3d`, `d_source`, `d_state`, `d_process` and `d_cosim` have them).
const TYPES: [&str; 70] = [
    "r",
    "c",
    "l",
    "sw",
    "csw",
    "d",
    "npn",
    "pnp",
    "lpnp",
    "njf",
    "pjf",
    "nmos",
    "pmos",
    "vdmos",
    "nmf",
    "pmf",
    "nhfet",
    "phfet",
    "urc",
    "ltra",
    "txl",
    "cpl",
    "gain",
    "summer",
    "mult",
    "divide",
    "limit",
    "climit",
    "ilimit",
    "pwl",
    "pwlts",
    "aswitch",
    "pswitch",
    "zener",
    "hyst",
    "d_dt",
    "int",
    "s_xfer",
    "slew",
    "core",
    "lcouple",
    "cmeter",
    "lmeter",
    "sine",
    "triangle",
    "square",
    "oneshot",
    "delay",
    "potentiometer",
    "memristor",
    "adc_bridge",
    "dac_bridge",
    "bidi_bridge",
    "d_and",
    "d_nand",
    "d_or",
    "d_nor",
    "d_xor",
    "d_xnor",
    "d_inverter",
    "d_buffer",
    "d_tristate",
    "d_pullup",
    "d_pulldown",
    "d_open_c",
    "d_open_e",
    "d_dff",
    "d_jkff",
    "d_dlatch",
    "d_srlatch",
];

/// What a name in the model text stands for.
#[derive(Debug, PartialEq, Eq)]
enum Definition {
    /// A subcircuit with its number of pins.
    Subcircuit(usize),
    /// A device model with its type.
    Device(String),
}

#[derive(Debug, Default)]
pub struct Models {
    lines: Vec<String>,
    /// By lower-case name, as SPICE compares them.
    definitions: BTreeMap<String, Definition>,
}

impl Models {
    pub fn parse(texts: &[String]) -> Result<Models, SimError> {
        let mut models = Models::default();
        for text in texts {
            models.add(text)?;
        }
        Ok(models)
    }

    /// The checked lines, one definition statement each.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    fn add(&mut self, text: &str) -> Result<(), SimError> {
        // The names of the open `.subckt`s.
        let mut open: Vec<String> = Vec::new();
        for line in logical_lines(text)? {
            let lower = line.to_ascii_lowercase();
            let words: Vec<&str> = lower.split_whitespace().collect();
            let Some(first) = words.first().copied() else {
                continue;
            };
            if lower.contains("file=") || lower.contains("file \"") || lower.contains('`') {
                return refused(&line, "names a file or a command");
            }
            if first == ".end" {
                continue;
            }
            if first.starts_with('.') {
                if !CARDS.contains(&first) {
                    return refused(&line, "is no definition");
                }
                match first {
                    ".subckt" => {
                        let Some(name) = words.get(1) else {
                            return refused(&line, "has no name");
                        };
                        let pins = words[2..]
                            .iter()
                            .take_while(|w| !w.contains('=') && !w.ends_with(':'))
                            .count();
                        if open.is_empty() {
                            self.define(name, Definition::Subcircuit(pins))?;
                        }
                        open.push((*name).to_owned());
                    }
                    ".ends" => {
                        if open.pop().is_none() {
                            return refused(&line, "closes no `.subckt`");
                        }
                    }
                    ".model" => {
                        let kind = words.get(2).map(|w| w.split('(').next().unwrap_or(w));
                        let (Some(name), Some(kind)) = (words.get(1), kind) else {
                            return refused(&line, "has no name or type");
                        };
                        if !TYPES.contains(&kind) {
                            return refused(&line, "has a type that is not supported");
                        }
                        if open.is_empty() {
                            self.define(name, Definition::Device(kind.to_owned()))?;
                        }
                    }
                    _ => {}
                }
            } else {
                // `n` devices need a compiled model library.
                if !first.starts_with(|c: char| c.is_ascii_lowercase() && c != 'n') {
                    return refused(&line, "is no element");
                }
                if open.is_empty() {
                    return refused(&line, "is an element outside of a `.subckt`");
                }
            }
            self.lines.push(line);
        }
        match open.last() {
            Some(name) => Err(SimError::model_refused(format!(
                "the subcircuit `{name}` has no `.ends`"
            ))),
            None => Ok(()),
        }
    }

    fn define(&mut self, name: &str, definition: Definition) -> Result<(), SimError> {
        if self.definitions.insert(name.to_owned(), definition).is_some() {
            return Err(SimError::model_refused(format!("`{name}` is defined twice")));
        }
        Ok(())
    }

    /// The letter an element with `model` starts with, after checking that the model exists and fits.
    pub fn letter(&self, element: &Element, model: &str) -> Result<char, SimError> {
        let nodes = element.nodes.len();
        let (letter, fits) = match self.definitions.get(&model.to_ascii_lowercase()) {
            Some(Definition::Subcircuit(pins)) => ('x', nodes == *pins),
            Some(Definition::Device(kind)) => match kind.as_str() {
                "d" => ('d', nodes == 2),
                "npn" | "pnp" | "lpnp" => ('q', (3..=4).contains(&nodes)),
                "nmos" | "pmos" => ('m', nodes == 4),
                "vdmos" => ('m', nodes == 3),
                "njf" | "pjf" => ('j', nodes == 3),
                "nmf" | "pmf" => ('z', nodes == 3),
                "sw" => ('s', nodes == 4),
                other => {
                    return Err(SimError::model_refused(format!(
                        "`{}` uses `{model}` of type `{other}`, which only works inside a subcircuit",
                        element.name
                    )));
                }
            },
            None => {
                return Err(SimError::model_refused(format!(
                    "`{}` uses the model `{model}`, which no model text defines",
                    element.name
                )));
            }
        };
        if !fits {
            return Err(SimError::model_refused(format!(
                "`{}` has {nodes} nodes, which does not fit the model `{model}`",
                element.name
            )));
        }
        Ok(letter)
    }
}

/// The statements of `text`: continuation lines (`+`) joined, comments dropped, no space around `=`.
fn logical_lines(text: &str) -> Result<Vec<String>, SimError> {
    let mut lines: Vec<String> = Vec::new();
    for physical in text.lines() {
        let mut line = physical.trim();
        if line.starts_with('*') {
            continue;
        }
        if let Some(end) = line.find(';') {
            line = line[..end].trim_end();
        }
        // `$` starts a comment only after a space; it is a valid character inside names.
        if let Some(end) = line.find(" $").or_else(|| line.find("\t$")) {
            line = line[..end].trim_end();
        }
        if line.is_empty() || line.starts_with('$') {
            continue;
        }
        if !line
            .chars()
            .all(|c| c == '\t' || c == ' ' || c.is_ascii_graphic())
        {
            return refused(line, "has characters SPICE does not know");
        }
        match line.strip_prefix('+') {
            Some(more) => {
                let Some(last) = lines.last_mut() else {
                    return refused(line, "continues nothing");
                };
                last.push(' ');
                last.push_str(more.trim());
            }
            None => lines.push(line.to_owned()),
        }
    }
    Ok(lines
        .iter()
        .map(|l| l.split('=').map(str::trim).collect::<Vec<_>>().join("="))
        .collect())
}

#[track_caller]
fn refused<T>(line: &str, why: &str) -> Result<T, SimError> {
    let shown: String = line.chars().take(80).collect();
    Err(SimError::model_refused(format!("`{shown}` {why}")))
}
