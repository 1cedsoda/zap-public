use std::collections::{BTreeMap, BTreeSet};

use crate::sim::{Analysis, Element, Kind, Probe, Request, SCHEMA, SimError, Wave};

/// The most axis points an analysis may ask for.
pub const MAX_POINTS: f64 = 2e6;

impl Request {
    /// Checks what no engine should have to: finite and sensible numbers, names that exist and are unique,
    /// a bounded number of points. Every adapter calls this first. Model text is the adapter's to check.
    pub fn validate(&self) -> Result<(), SimError> {
        if self.schema != SCHEMA {
            return Err(SimError::schema(u64::from(self.schema)));
        }
        let mut elements: BTreeMap<&str, &Element> = BTreeMap::new();
        let mut nodes: BTreeSet<&str> = BTreeSet::new();
        for element in &self.circuit.elements {
            check_element(element)?;
            nodes.extend(element.nodes.iter().map(String::as_str));
            if elements.insert(&element.name, element).is_some() {
                return invalid(format!("two elements are named `{}`", element.name));
            }
        }
        if !nodes.contains(self.circuit.ground.as_str()) {
            return invalid(format!(
                "no element is at the ground node `{}`",
                self.circuit.ground
            ));
        }

        if self.probes.is_empty() {
            return invalid("no probes".to_owned());
        }
        for (i, probe) in self.probes.iter().enumerate() {
            if self.probes[..i].contains(probe) {
                return invalid(format!("the probe {probe:?} is there twice"));
            }
            match probe {
                Probe::Voltage { node } if *node == self.circuit.ground => {
                    return invalid(format!("`{node}` is ground, its voltage is 0"));
                }
                Probe::Voltage { node } if !nodes.contains(node.as_str()) => {
                    return invalid(format!("a probe names the unknown node `{node}`"));
                }
                Probe::Current { element } if !elements.contains_key(element.as_str()) => {
                    return invalid(format!("a probe names the unknown element `{element}`"));
                }
                Probe::Voltage { .. } | Probe::Current { .. } => {}
            }
        }

        self.check_analysis(&elements)?;
        let options = &self.options;
        if !(options.temperature_celsius > -273.15 && options.temperature_celsius < 1e4) {
            return invalid("the temperature is out of range".to_owned());
        }
        if !(options.relative_tolerance > 0.0 && options.relative_tolerance < 1.0) {
            return invalid("the relative tolerance is not between 0 and 1".to_owned());
        }
        if options.seed == 0 || i32::try_from(options.seed).is_err() {
            return invalid("the seed is not between 1 and 2147483647".to_owned());
        }
        Ok(())
    }

    fn check_analysis(&self, elements: &BTreeMap<&str, &Element>) -> Result<(), SimError> {
        let points = match &self.analysis {
            Analysis::OperatingPoint => 1.0,
            Analysis::DcSweep {
                source,
                from,
                to,
                step,
            } => {
                let swept = elements.get(source.as_str()).map(|e| &e.kind);
                if !matches!(
                    swept,
                    Some(Kind::VoltageSource { .. } | Kind::CurrentSource { .. })
                ) {
                    return invalid(format!("the sweep names no independent source: `{source}`"));
                }
                finite(source, &[*from, *to, *step])?;
                let points = (to - from) / step;
                if points.is_nan() || points < 0.0 {
                    return invalid("the sweep's step does not lead from its start to its end".to_owned());
                }
                points
            }
            Analysis::Ac {
                from_hertz,
                to_hertz,
                points_per_decade,
            } => {
                finite("the frequency range", &[*from_hertz, *to_hertz])?;
                if !(*from_hertz > 0.0 && to_hertz >= from_hertz && *points_per_decade > 0) {
                    return invalid("the frequency range is empty".to_owned());
                }
                zap_base::num::math::log10(to_hertz / from_hertz) * f64::from(*points_per_decade)
            }
            Analysis::Transient { stop, max_step } => {
                positive("the transient's stop time", *stop)?;
                positive("the transient's step", *max_step)?;
                stop / max_step
            }
        };
        if points > MAX_POINTS {
            return invalid(format!(
                "the analysis asks for {points:.0} points, more than {MAX_POINTS:.0}"
            ));
        }
        Ok(())
    }
}

fn check_element(element: &Element) -> Result<(), SimError> {
    let name = &element.name;
    let terminals = match &element.kind {
        Kind::Resistor { ohms } => {
            finite(name, &[*ohms])?;
            // SPICE engines replace a zero by a value of their own.
            if ohms.abs() <= 0.0 {
                return invalid(format!("`{name}` has no resistance"));
            }
            Some(2)
        }
        Kind::Capacitor { farads } => {
            positive(name, *farads)?;
            Some(2)
        }
        Kind::Inductor { henries } => {
            positive(name, *henries)?;
            Some(2)
        }
        Kind::VoltageSource { wave, ac } | Kind::CurrentSource { wave, ac } => {
            finite(name, &[*ac])?;
            check_wave(name, wave)?;
            Some(2)
        }
        Kind::VoltageGain { gain: factor } | Kind::Transconductance { siemens: factor } => {
            finite(name, &[*factor])?;
            Some(4)
        }
        Kind::Model { params, .. } => {
            for value in params.values() {
                finite(name, &[*value])?;
            }
            None
        }
    };
    match terminals {
        Some(n) if element.nodes.len() != n => invalid(format!(
            "`{name}` has {} nodes instead of {n}",
            element.nodes.len()
        )),
        None if element.nodes.is_empty() => invalid(format!("`{name}` has no nodes")),
        _ => Ok(()),
    }
}

fn check_wave(name: &str, wave: &Wave) -> Result<(), SimError> {
    match wave {
        Wave::Dc { value } => finite(name, &[*value]),
        Wave::Pulse {
            from,
            to,
            delay,
            rise,
            fall,
            width,
            period,
        } => {
            finite(name, &[*from, *to, *delay])?;
            // SPICE engines replace zero times by values that depend on the analysis.
            for time in [rise, fall, width, period] {
                positive(name, *time)?;
            }
            if *delay < 0.0 || rise + width + fall > *period {
                return invalid(format!("the pulse of `{name}` does not fit into its period"));
            }
            Ok(())
        }
        Wave::Linear { points } => {
            for (time, value) in points {
                finite(name, &[*time, *value])?;
            }
            let rising = points.windows(2).all(|w| w[0].0 < w[1].0);
            if points.is_empty() || !rising || points[0].0 < 0.0 {
                return invalid(format!("the points of `{name}` are not in rising time from 0"));
            }
            Ok(())
        }
        Wave::Sine {
            offset,
            amplitude,
            hertz,
        } => {
            finite(name, &[*offset, *amplitude])?;
            positive(name, *hertz)
        }
    }
}

fn finite(name: &str, values: &[f64]) -> Result<(), SimError> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        invalid(format!("`{name}` has a value that is no finite number"))
    }
}

fn positive(name: &str, value: f64) -> Result<(), SimError> {
    finite(name, &[value])?;
    if value > 0.0 {
        Ok(())
    } else {
        invalid(format!("`{name}` has a value that is not above 0"))
    }
}

#[track_caller]
fn invalid(detail: String) -> Result<(), SimError> {
    Err(SimError::invalid(detail))
}
