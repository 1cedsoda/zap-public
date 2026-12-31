//! A request as ngspice netlist. Nodes are `n1`, `n2`, .. and elements a letter with a number, whatever the
//! design calls them; [`Names`] leads back.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zap_solvers::sim::{Analysis, Element, Kind, Probe, Request, SimError, Wave};

use crate::sim::ngspice::models::Models;

#[derive(Debug)]
pub struct Deck {
    pub text: String,
    pub names: Names,
}

/// ngspice names and design names of one deck.
#[derive(Debug, Default)]
pub struct Names {
    /// Design node to ngspice node; ground is `0`.
    nodes: BTreeMap<String, String>,
    /// Design element to ngspice element.
    elements: BTreeMap<String, String>,
    /// ngspice name of a node, element or current sensor to the design's.
    design: BTreeMap<String, String>,
}

impl Names {
    /// The vector ngspice returns for a probe.
    pub fn vector(&self, probe: &Probe) -> Option<String> {
        match probe {
            Probe::Voltage { node } => Some(format!("v({})", self.nodes.get(node)?)),
            Probe::Current { element } => Some(format!("i({})", sensor(self.elements.get(element)?))),
        }
    }

    /// A line of ngspice's log with our names in place of its.
    pub fn in_design_terms(&self, line: &str) -> String {
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
        let mut out = String::new();
        let mut rest = line;
        while let Some(first) = rest.chars().next() {
            let end = rest.find(|c| is_word(c) != is_word(first)).unwrap_or(rest.len());
            let (word, after) = rest.split_at(end);
            match self.design.get(&word.to_ascii_lowercase()) {
                Some(name) => {
                    let _ = write!(out, "`{name}`");
                }
                None => out.push_str(word),
            }
            rest = after;
        }
        out
    }
}

/// The 0 V source in series with the first terminal of an element whose current is asked for.
fn sensor(element: &str) -> String {
    format!("vsense_{element}")
}

impl Deck {
    /// The netlist of a valid request ([`Request::validate`]).
    pub fn new(request: &Request) -> Result<Deck, SimError> {
        let circuit = &request.circuit;
        let models = Models::parse(&circuit.models)?;
        let mut names = Names::default();
        names.nodes.insert(circuit.ground.clone(), "0".to_owned());
        // The first line is the title.
        let mut text = "* zap\n".to_owned();
        let mut line = |l: String| {
            text.push_str(&l);
            text.push('\n');
        };
        let options = &request.options;
        line(format!(
            ".options temp={:e} reltol={:e} seed={}",
            options.temperature_celsius, options.relative_tolerance, options.seed
        ));
        for definition in models.lines() {
            line(definition.clone());
        }

        for (i, element) in circuit.elements.iter().enumerate() {
            let (letter, value) = value(element, &models)?;
            let spice = format!("{letter}{}", i + 1);
            let mut nodes: Vec<String> = element.nodes.iter().map(|n| node(&mut names, n)).collect();
            let sensed = request
                .probes
                .iter()
                .any(|p| matches!(p, Probe::Current { element: e } if *e == element.name));
            if sensed && let Some(first) = nodes.first_mut() {
                let sensor = sensor(&spice);
                let inner = format!("sense{}", i + 1);
                line(format!("{sensor} {first} {inner} 0"));
                names.design.insert(sensor, element.name.clone());
                names.design.insert(inner.clone(), element.name.clone());
                *first = inner;
            }
            line(format!("{spice} {} {value}", nodes.join(" ")));
            names.design.insert(spice.clone(), element.name.clone());
            names.elements.insert(element.name.clone(), spice);
        }

        let vectors: Vec<String> = request.probes.iter().filter_map(|p| names.vector(p)).collect();
        line(format!(".save {}", vectors.join(" ")));
        line(match &request.analysis {
            Analysis::OperatingPoint => ".op".to_owned(),
            Analysis::DcSweep {
                source,
                from,
                to,
                step,
            } => {
                let source = names.elements.get(source).map_or("", String::as_str);
                format!(".dc {source} {from:e} {to:e} {step:e}")
            }
            Analysis::Ac {
                from_hertz,
                to_hertz,
                points_per_decade,
            } => format!(".ac dec {points_per_decade} {from_hertz:e} {to_hertz:e}"),
            Analysis::Transient { stop, max_step } => {
                format!(".tran {max_step:e} {stop:e} 0 {max_step:e}")
            }
        });
        line(".end".to_owned());
        Ok(Deck { text, names })
    }
}

fn node(names: &mut Names, design: &str) -> String {
    if let Some(spice) = names.nodes.get(design) {
        return spice.clone();
    }
    // Ground is in the map from the start, so the first other node is 1.
    let spice = format!("n{}", names.nodes.len());
    names.nodes.insert(design.to_owned(), spice.clone());
    names.design.insert(spice.clone(), design.to_owned());
    spice
}

/// The element's SPICE letter and what follows its nodes.
fn value(element: &Element, models: &Models) -> Result<(char, String), SimError> {
    Ok(match &element.kind {
        Kind::Resistor { ohms } => ('r', format!("{ohms:e}")),
        Kind::Capacitor { farads } => ('c', format!("{farads:e}")),
        Kind::Inductor { henries } => ('l', format!("{henries:e}")),
        Kind::VoltageSource { wave: w, ac } => ('v', format!("{} ac {ac:e}", wave(w))),
        Kind::CurrentSource { wave: w, ac } => ('i', format!("{} ac {ac:e}", wave(w))),
        Kind::VoltageGain { gain } => ('e', format!("{gain:e}")),
        Kind::Transconductance { siemens } => ('g', format!("{siemens:e}")),
        Kind::Model { model, params } => {
            let letter = models.letter(element, model)?;
            let mut value = model.clone();
            for (name, number) in params {
                let mut chars = name.chars();
                let named = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
                if !named {
                    return Err(SimError::invalid(format!(
                        "`{}` has a parameter with the name `{name}`",
                        element.name
                    )));
                }
                let _ = write!(value, " {name}={number:e}");
            }
            (letter, value)
        }
    })
}

fn wave(wave: &Wave) -> String {
    match wave {
        Wave::Dc { value } => format!("dc {value:e}"),
        Wave::Pulse {
            from,
            to,
            delay,
            rise,
            fall,
            width,
            period,
        } => format!("pulse({from:e} {to:e} {delay:e} {rise:e} {fall:e} {width:e} {period:e})"),
        Wave::Linear { points } => {
            // ngspice leaves the value before the first point open.
            let start = points.first().filter(|(t, _)| *t > 0.0).map(|(_, v)| (0.0, *v));
            let numbers: Vec<String> = start
                .iter()
                .chain(points)
                .map(|(t, v)| format!("{t:e} {v:e}"))
                .collect();
            format!("pwl({})", numbers.join(" "))
        }
        Wave::Sine {
            offset,
            amplitude,
            hertz,
        } => format!("sin({offset:e} {amplitude:e} {hertz:e})"),
    }
}
