//! The component layers of Gerber X3 (Ucamco's Gerber Layer Format 2026.05, sections 5.6.10 and 6.9): for each side with
//! parts a file of its own, `Component,L1,Top` and `Component,L2,Bot`, that says what is placed where. A reader that only
//! makes the bare board leaves them out.
//!
//! Each part is a flash at its origin with its characteristics (`.CRot`, `.CMfr`, `.CMPN`, ..), its courtyard as a closed
//! line, and a flash at each pin, a diamond at the first. The pins say how the part is turned without any convention.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zap_base::num::Point2;
use zap_geom::layers::Side;

use crate::gerber::Software;
use crate::gerber::bom::BomLine;
use crate::gerber::fmt::{degrees, gerber_field, mm};
use crate::gerber::model::{FabData, PlacedPart};

#[cfg(test)]
mod tests;

/// The D-codes of the four apertures the format prescribes.
const MAIN: u32 = 10;
const COURTYARD: u32 = 11;
const FIRST_PIN: u32 = 12;
const PIN: u32 = 13;

/// A component layer as a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentLayer {
    /// What follows the name of the board: `pnp_top`, as KiCad calls it.
    pub suffix: &'static str,
    /// The value of `%TF.FileFunction`.
    pub function: String,
    pub text: String,
}

/// The component layers of `data`. `lines` is the parts list by instance path, for what is bought.
pub fn layers(data: &FabData, lines: &[BomLine], software: &Software) -> Vec<ComponentLayer> {
    let mut bought: BTreeMap<&str, &BomLine> = BTreeMap::new();
    for line in lines {
        bought.extend(line.references.iter().map(|path| (path.as_str(), line)));
    }
    let of = |side: Side| {
        let parts = data.parts.iter().filter(|p| p.side == side);
        let parts: Vec<&PlacedPart> = parts.collect();
        if parts.is_empty() {
            return None;
        }
        let (suffix, function) = match side.is_bottom() {
            false => ("pnp_top", "Component,L1,Top".to_owned()),
            true => ("pnp_bottom", format!("Component,L{},Bot", data.copper_count)),
        };
        let mut text = header(&function, software);
        for part in parts {
            component(&mut text, part, bought.get(part.path.as_str()).copied());
        }
        text.push_str("M02*\n");
        Some(ComponentLayer {
            suffix,
            function,
            text,
        })
    };
    [Side::Top, Side::Bottom].into_iter().filter_map(of).collect()
}

fn header(function: &str, software: &Software) -> String {
    format!(
        "%TF.GenerationSoftware,{},{},{}*%\n%TF.SameCoordinates,Original*%\n%TF.FileFunction,{function}*%\n\
         %TF.FilePolarity,Positive*%\n%TF.Part,Single*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\n\
         %TA.AperFunction,ComponentMain*%\n%ADD{MAIN}C,0.300*%\n\
         %TA.AperFunction,ComponentOutline,Courtyard*%\n%ADD{COURTYARD}C,0.100*%\n\
         %TA.AperFunction,ComponentPin*%\n%ADD{FIRST_PIN}P,0.360X4X0.0*%\n%ADD{PIN}C,0.1*%\n%TD.AperFunction*%\n",
        gerber_field(&software.vendor),
        gerber_field(&software.application),
        gerber_field(&software.version)
    )
}

fn at(p: Point2) -> String {
    format!("X{}Y{}", p.x.0, p.y.0)
}

/// What is known of the part beside its place, as attributes with their values.
fn characteristics(part: &PlacedPart, line: Option<&BomLine>) -> Vec<(&'static str, Vec<String>)> {
    let supply = line.and_then(|l| l.supply.as_ref());
    let one = |text: Option<&String>| text.cloned().map(|t| vec![t]);
    let mount = match (part.tht, part.smd) {
        (true, _) => "TH",
        (false, true) => "SMD",
        (false, false) => "Other",
    };
    let height = (part.height.0 > 0).then(|| vec![mm(part.height)]);
    let sold = supply.filter(|s| !s.distributor.is_empty() && !s.sku.is_empty());
    let all = [
        ("CRot", Some(vec![degrees(part.ipc_rotation())])),
        ("CMfr", one(line.and_then(|l| l.manufacturer.as_ref()))),
        ("CMPN", one(line.and_then(|l| l.mpn.as_ref()))),
        ("CVal", Some(vec![part.value.clone()])),
        ("CMnt", Some(vec![mount.to_owned()])),
        ("CFtp", Some(vec![part.footprint.clone()])),
        ("CHgt", height),
        ("CSup", sold.map(|s| vec![s.distributor.clone(), s.sku.clone()])),
    ];
    let said = |values: &Vec<String>| values.iter().all(|v| !v.is_empty());
    all.into_iter()
        .filter_map(|(name, values)| Some((name, values.filter(said)?)))
        .collect()
}

fn component(out: &mut String, part: &PlacedPart, line: Option<&BomLine>) {
    let reference = gerber_field(&part.reference);
    let _ = writeln!(out, "D{MAIN}*\n%TO.C,{reference}*%");
    let known = characteristics(part, line);
    for (name, values) in &known {
        let values: Vec<String> = values.iter().map(|v| gerber_field(v)).collect();
        let _ = writeln!(out, "%TO.{name},{}*%", values.join(","));
    }
    let _ = writeln!(out, "{}D03*", at(part.position));
    for (name, _) in &known {
        let _ = writeln!(out, "%TD.{name}*%");
    }
    if let [first, rest @ ..] = part.courtyard.as_slice()
        && rest.len() > 1
    {
        let _ = writeln!(out, "D{COURTYARD}*\n{}D02*", at(*first));
        for p in rest.iter().chain([first]) {
            let _ = writeln!(out, "{}D01*", at(*p));
        }
    }
    out.push_str("%TD.C*%\n");
    let first = part.first_pin();
    for pin in &part.pins {
        let is_first = first.is_some_and(|first| std::ptr::eq(first, pin));
        let code = if is_first { FIRST_PIN } else { PIN };
        let _ = write!(out, "D{code}*\n%TO.P,{reference},{}", gerber_field(&pin.pad));
        if let Some(name) = &pin.pin {
            let _ = write!(out, ",{}", gerber_field(name));
        }
        let net = match pin.net.is_empty() {
            true => "N/C".to_owned(),
            false => gerber_field(&pin.net),
        };
        let _ = writeln!(out, "*%\n%TO.N,{net}*%\n{}D03*\n%TD.P*%\n%TD.N*%", at(pin.at));
    }
}
