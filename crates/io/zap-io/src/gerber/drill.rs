//! Excellon 2 drill files (one per [`DrillSet`]) with the Gerber X2 attributes as `; #@!` comments, as
//! KiCad writes them. Coordinates and tool sizes are millimeters with an explicit decimal point, so no
//! zero suppression or digit format has to be guessed by the reader. Slots are routed (`G00` to the start,
//! `M15` plunge, `G01` to the end, `M16` retract), which more readers take than the canned `G85`.

use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};

use crate::gerber::Software;
use crate::gerber::fmt::{comment, mm};
use crate::gerber::model::{DrillFunction, DrillSet};

#[cfg(test)]
mod tests;

fn xy(p: Point2) -> String {
    format!("X{}Y{}", dec(p.x), dec(p.y))
}

/// Millimeters that always carry a decimal point (`32.0`, `0.65`): without one, readers fall back to an
/// implied digit format and misplace the value.
fn dec(v: Nm) -> String {
    let text = mm(v);
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

/// The drill file of `set`. Tools are numbered by increasing diameter (then function); holes keep their
/// order within a tool.
pub fn write(set: &DrillSet, software: &Software) -> String {
    let mut tools: BTreeMap<(Nm, DrillFunction, Option<&str>), Vec<usize>> = BTreeMap::new();
    for (i, hole) in set.holes.iter().enumerate() {
        let tool = (hole.diameter, hole.function, hole.protection);
        tools.entry(tool).or_default().push(i);
    }
    let mut out = String::from("M48\n");
    out.push_str(&format!(
        "; #@! TF.GenerationSoftware,{},{},{}\n",
        comment(&software.vendor),
        comment(&software.application),
        comment(&software.version)
    ));
    out.push_str(&format!("; #@! TF.FileFunction,{}\n", set.file_function()));
    out.push_str("; #@! TF.FilePolarity,Positive\n");
    out.push_str("FMAT,2\nMETRIC\n");
    let plating = if set.plated { "Plated" } else { "NonPlated" };
    let class = set.class();
    for (n, (diameter, function, protection)) in tools.keys().enumerate() {
        let protection = protection.map(|p| format!(",{p}")).unwrap_or_default();
        out.push_str(&format!(
            "; #@! TA.AperFunction,{plating},{class},{}{protection}\n",
            function.attribute()
        ));
        out.push_str(&format!("T{}C{}\n", n + 1, dec(*diameter)));
    }
    out.push_str("G90\n%\nG05\n");
    for (n, holes) in tools.values().enumerate() {
        out.push_str(&format!("T{}\n", n + 1));
        for i in holes {
            let hole = &set.holes[*i];
            match hole.end {
                Some(end) => out.push_str(&format!("G00{}\nM15\nG01{}\nM16\nG05\n", xy(hole.at), xy(end))),
                None => out.push_str(&format!("{}\n", xy(hole.at))),
            }
        }
    }
    out.push_str("M30\n");
    out
}
