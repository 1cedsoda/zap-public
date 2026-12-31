//! What the design and its schematic files state, as realization options: positions, wires, labels,
//! anchors from [`SchLayout`], hosts from purposes, and pin roles from meanings. Every front end
//! (command line, editor server) builds its options here, so they agree.

use std::collections::{BTreeMap, BTreeSet};

use crate::{LabelStyle, Path, Purpose, SchLayout};
use zap_base::color::Rgba;

use crate::schematic::{Fixed, FixedWire, LabelKind, Near, Options, PinRole, SymbolStyle};

/// A quarter-turn count from microdegrees (a multiple of 90 degrees, checked by the evaluator).
fn quarters(udeg: i64) -> u8 {
    u8::try_from(udeg.div_euclid(90_000_000).rem_euclid(4)).unwrap_or(0)
}

/// The options a schematic file states, plus the hosts the purposes imply (a part `for Decoupling(u1.vdd)`
/// is hosted by `u1`); everything else is the default. Stated anchors win over purposes.
pub fn stated_options(stated: &SchLayout, purposes: &[Purpose]) -> Options {
    let mut options = Options::default();
    for (path, placed) in &stated.placements {
        options.placements.insert(
            path.clone(),
            Fixed {
                at: placed.position,
                quarter_turns: stated.turned.contains(path).then(|| quarters(placed.rotation.0)),
                mirror: placed.mirror.is_some(),
            },
        );
    }
    for (path, near) in &stated.near {
        options.near.insert(
            path.clone(),
            Near {
                anchor: near.anchor.clone(),
                quarter_turns: near.rotation.map(|r| quarters(r.0)),
                mirror: near.mirror,
            },
        );
    }
    options.wires = stated
        .wires
        .iter()
        .map(|w| FixedWire {
            from: w.from.clone(),
            to: w.to.clone(),
            via: w.via.clone(),
        })
        .collect();
    for label in &stated.labels {
        let kind = match label.style {
            LabelStyle::Name => LabelKind::Net,
            LabelStyle::Input => LabelKind::Input,
            LabelStyle::Output => LabelKind::Output,
            LabelStyle::Bidirectional => LabelKind::Bidirectional,
            LabelStyle::NoConnect => LabelKind::NoConnect,
            LabelStyle::Ground => LabelKind::Ground,
            LabelStyle::Power => LabelKind::Supply,
        };
        options.labels.insert(label.target.clone(), kind);
    }
    options.net_colors = stated
        .colors
        .iter()
        .filter_map(|(net, color)| Some((net.to_string(), Rgba::from_css(color)?)))
        .collect();
    options.net_widths = stated
        .widths
        .iter()
        .map(|(net, w)| (net.to_string(), *w))
        .collect();
    options.symbol_styles = stated
        .symbol_styles
        .iter()
        .map(|(path, style)| {
            let color = style.color.as_deref().and_then(Rgba::from_css);
            let width = style.width;
            (path.clone(), SymbolStyle { color, width })
        })
        .collect();
    options.expanded = stated.expanded.iter().cloned().collect();
    options.relations = stated.relations.iter().map(|(rule, _)| rule.clone()).collect();
    // The first argument of a purpose is what the part serves (`Decoupling(of: Pin)`, `PullUp(of: Net)`).
    for purpose in purposes {
        if let Some(target) = purpose.args.first() {
            options
                .hosts
                .entry(purpose.part.clone())
                .or_insert_with(|| target.clone());
        }
    }
    options
}

/// Pin roles from the meanings of each pin (`pin_meanings`): a return (ground, shield, earth) goes to the
/// bottom; a supply goes on top, unless the pin provides the voltage (`providers`: a regulator's output),
/// which puts it on the right with the outputs; `Output` and `Dac` right; `Input`, `Reset`, `Sense`,
/// `Feedback` and `Adc` left. Pins whose meanings say none of this are left to the name rules.
pub fn roles_from_meanings(
    pin_meanings: &BTreeMap<Path, Vec<String>>,
    providers: &BTreeSet<Path>,
) -> BTreeMap<Path, PinRole> {
    let mut out = BTreeMap::new();
    for (pin, meanings) in pin_meanings {
        let has = |m: &str| meanings.iter().any(|x| x == m);
        let role = if has("Return") || has("Earth") || has("Shield") {
            Some(PinRole::Return)
        } else if has("Supply") {
            Some(if providers.contains(pin) {
                PinRole::Output
            } else {
                PinRole::Supply
            })
        } else if has("Output") || has("Dac") {
            Some(PinRole::Output)
        } else if has("Input") || has("Reset") || has("Sense") || has("Feedback") || has("Adc") {
            Some(PinRole::Input)
        } else {
            None
        };
        if let Some(role) = role {
            out.insert(pin.clone(), role);
        }
    }
    out
}
