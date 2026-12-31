//! Name rules that stand in for data the model does not carry yet: pin roles (until ports have roles or
//! fields that say so), rails (until nets carry a kind) and the two-terminal passives that get a small
//! symbol (until symbols are components). Each rule is a pure function of a name, so a renamed pin
//! or component is the only thing that changes its outcome.

use crate::{Path, Segment};

/// What a pin does, which decides the side of a generated box symbol it sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PinRole {
    /// Left side: signal flows in.
    Input,
    /// Right side: signal flows out.
    Output,
    /// Top side: positive supply.
    Supply,
    /// Bottom side: ground or negative return.
    Return,
}

/// The side of a symbol a pin leaves from. A pin's connection point lies outside the body on this side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    /// The unit direction away from the body, y up.
    pub fn outward(self) -> (i64, i64) {
        match self {
            Side::Left => (-1, 0),
            Side::Right => (1, 0),
            Side::Top => (0, 1),
            Side::Bottom => (0, -1),
        }
    }

    pub fn of_role(role: PinRole) -> Side {
        match role {
            PinRole::Input => Side::Left,
            PinRole::Output => Side::Right,
            PinRole::Supply => Side::Top,
            PinRole::Return => Side::Bottom,
        }
    }
}

/// The two-terminal parts drawn with a small dedicated symbol instead of a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PassiveKind {
    Resistor,
    Capacitor,
    /// An electrolytic or tantalum capacitor: `pos` and `neg`.
    PolarizedCapacitor,
    Inductor,
    /// A ferrite bead.
    Ferrite,
    Diode,
    /// A Schottky diode: the cathode bar ends in hooks.
    Schottky,
    Zener,
    /// A transient-voltage suppressor.
    Tvs,
    Led,
    /// A two-pin quartz crystal.
    Crystal,
}

/// A net drawn as supply or ground symbols at every pin instead of wires.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RailKind {
    Supply,
    Ground,
}

/// The last named step of a path (`vcc` for `u1.pwr.vcc`, `d` for `u1.d[3]`).
pub fn last_name(path: &Path) -> Option<&str> {
    path.segments().iter().rev().find_map(|segment| match segment {
        Segment::Name(name) => Some(name.as_str()),
        Segment::Index(_) | Segment::Key(_) | Segment::Made(_) => None,
    })
}

/// The words of a name, lowercase: split at `_`, `-`, `.`, between letters and digits and before an
/// uppercase letter that follows a lowercase one (`VoutSense2` is `vout sense 2`).
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut prev: Option<char> = None;
    for c in name.chars() {
        let boundary = match prev {
            None => true,
            Some(p) => {
                !p.is_ascii_alphanumeric()
                    || (p.is_ascii_alphabetic() != c.is_ascii_alphabetic())
                    || (p.is_ascii_lowercase() && c.is_ascii_uppercase())
            }
        };
        if c.is_ascii_alphanumeric() {
            match out.last_mut() {
                Some(w) if !boundary => w.push(c.to_ascii_lowercase()),
                _ => out.push(c.to_ascii_lowercase().to_string()),
            }
        }
        prev = Some(c);
    }
    out
}

/// Words that make a pin an output or an input when they are the first or the last word of its name.
const OUTPUT_WORDS: &[&str] = &[
    "out", "vout", "vo", "outp", "outn", "dout", "tx", "txd", "q", "pg", "pgood", "int", "irq", "fault",
];
const INPUT_WORDS: &[&str] = &[
    "in", "vin", "inp", "inn", "din", "rx", "rxd", "en", "enable", "clk", "cs", "rst", "reset", "fb", "adj",
    "sense", "ctrl",
];

/// The role a pin or net name suggests, case-insensitively; `None` when it suggests none.
///
/// Ground wins over everything (`gnd_sense` is still ground), then supply, then output, then input, so
/// `vout` is an output and `vin` an input rather than supplies. Outputs and inputs are recognized by whole
/// words at the start or end of the name (`en_n`, `out1`, `VinSense`), never inside a word, so `drain`,
/// `pin`, `domain` or `timeout` suggest nothing; a wrong guess moves pins more than no guess.
pub fn role_from_name(name: &str) -> Option<PinRole> {
    let lower = name.to_ascii_lowercase();
    let n = lower.as_str();
    if n.contains("gnd") || n.starts_with("vss") || matches!(n, "ground" | "0v" | "v-") {
        return Some(PinRole::Return);
    }
    if n.starts_with("vcc")
        || n.starts_with("vdd")
        || matches!(
            n,
            "vbat" | "vbus" | "vsys" | "v+" | "vee" | "pwr" | "vpwr" | "supply" | "avdd" | "dvdd" | "vio"
        )
        || is_voltage_name(n)
    {
        return Some(PinRole::Supply);
    }
    let words = words(name);
    let alpha: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|w| w.starts_with(|c: char| c.is_ascii_alphabetic()))
        .collect();
    let ends = [alpha.first(), alpha.last()];
    let at_end = |set: &[&str]| ends.into_iter().flatten().any(|w| set.contains(w));
    if at_end(OUTPUT_WORDS) {
        return Some(PinRole::Output);
    }
    if at_end(INPUT_WORDS) {
        return Some(PinRole::Input);
    }
    None
}

/// `3v3`, `5v`, `+12v`, `1v8`, `v5`: a rail named by its voltage.
fn is_voltage_name(n: &str) -> bool {
    let s = n.trim_start_matches('+');
    let s = match s.strip_prefix('v') {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => {
            return rest.chars().all(|c| c.is_ascii_digit() || c == 'v') && rest.matches('v').count() <= 1;
        }
        _ => s,
    };
    let Some((volts, fraction)) = s.split_once('v') else {
        return false;
    };
    !volts.is_empty()
        && volts.chars().all(|c| c.is_ascii_digit())
        && fraction.chars().all(|c| c.is_ascii_digit())
}

/// The rail a net name makes, if any.
pub fn rail_from_name(name: &str) -> Option<RailKind> {
    match role_from_name(name)? {
        PinRole::Supply => Some(RailKind::Supply),
        PinRole::Return => Some(RailKind::Ground),
        PinRole::Input | PinRole::Output => None,
    }
}

/// Recognizes two-terminal passives by component name, case-insensitively: a full word as prefix
/// (`Resistor0603`, `CapacitorMlcc`, `PolarizedCapacitor`, `Ferrite`, `Zener`, `Tvs`, `Crystal`) or a short
/// name on its own (`R`, `Res`, `C`, `Cap`, `L`, `Ind`, `D`, `FB`, `Y`). `Crystal4` (four pads) is not one.
///
/// The fallback for parts without a `symbol` parameter (`std::symbol::Symbol`), which says it instead.
pub fn passive_kind(component: &str) -> Option<PassiveKind> {
    let lower = component.to_ascii_lowercase();
    let n = lower.as_str();
    // `Led0603`, `Led_Red`, but not `LedDriver`.
    let led = n
        .strip_prefix("led")
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphabetic()));
    let starts = |words: &[&str]| words.iter().any(|w| n.starts_with(w));
    if led {
        Some(PassiveKind::Led)
    } else if starts(&["polarizedcapacitor", "electrolytic", "tantalum"]) || matches!(n, "cpol" | "ecap") {
        Some(PassiveKind::PolarizedCapacitor)
    } else if starts(&["ferrite"]) || matches!(n, "fb" | "bead") {
        Some(PassiveKind::Ferrite)
    } else if starts(&["zener"]) {
        Some(PassiveKind::Zener)
    } else if starts(&["tvs"]) {
        Some(PassiveKind::Tvs)
    } else if (starts(&["crystal", "xtal"]) && !n.ends_with('4')) || n == "y" {
        Some(PassiveKind::Crystal)
    } else if matches!(n, "r" | "res") || n.starts_with("resistor") {
        Some(PassiveKind::Resistor)
    } else if matches!(n, "c" | "cap") || n.starts_with("capacitor") {
        Some(PassiveKind::Capacitor)
    } else if matches!(n, "l" | "ind") || n.starts_with("inductor") {
        Some(PassiveKind::Inductor)
    } else if n == "d" || n.starts_with("diode") {
        Some(PassiveKind::Diode)
    } else {
        None
    }
}

/// Whether a pin name marks the anode or positive end (`a`, `anode`, `p`, `pos`, `plus`) or the cathode or
/// negative end (`k`, `c`, `cathode`, `n`, `neg`, `minus`) of a polarized part; `None` for anything else.
pub fn is_anode(name: &str) -> Option<bool> {
    match name.to_ascii_lowercase().as_str() {
        "a" | "anode" | "p" | "pos" | "plus" | "+" => Some(true),
        "k" | "c" | "cathode" | "n" | "neg" | "minus" | "-" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
