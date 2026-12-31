//! PCBWay's assembly files: the parts list with the columns its page asks for
//! (<https://www.pcbway.com/assembly-file-requirements.html>, read 2026-12-28) and the placement file with those of the sample
//! linked there. PCBWay buys by manufacturer and number, so no line needs an offer of its own.
//!
//! The rotation is that of IPC-7351 as seen from the top on both sides, as PCBWay's help describes it. The file also has the
//! place of the first pad (`Pad X`, `Pad Y`), from which anybody sees how a part is turned.

use std::collections::{BTreeMap, BTreeSet};

use crate::gerber::bom::BomLine;
use crate::gerber::fmt::{csv, degrees, mm};
use crate::gerber::model::PlacedPart;

#[cfg(test)]
mod tests;

pub const BOM_HEADER: &str = "Line#,Quantity,Reference Designator,Part Number,Part Description,Package,Type,\
                              Manufacturer Name,Manufacturer Part Number,Distributor,Distributor Part Number";
pub const CPL_HEADER: &str = "Designator,Footprint,Mid X,Mid Y,Ref X,Ref Y,Pad X,Pad Y,TB,Rotation,Comment";

/// The parts list and the placement file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assembly {
    pub bom: String,
    pub cpl: String,
}

/// The files for `lines`; `parts` gives their placements.
pub fn assembly(lines: &[BomLine], parts: &[PlacedPart]) -> Assembly {
    let placed: BTreeMap<&str, &PlacedPart> = parts.iter().map(|p| (p.reference.as_str(), p)).collect();
    let mut bom = format!("{BOM_HEADER}\n");
    for (i, line) in lines.iter().enumerate() {
        let first = line.references.first().and_then(|r| placed.get(r.as_str()));
        let mount = match first {
            Some(p) if p.tht && p.smd => "Hybrid",
            Some(p) if p.tht => "Thru-hole",
            _ => "Surface mount",
        };
        let value = line
            .value
            .as_ref()
            .map_or(line.part.as_str(), |v| v.text.as_str());
        let supply = line.supply.as_ref();
        let of = |text: Option<&String>| csv(text.map_or("", String::as_str));
        bom.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{}\n",
            i + 1,
            line.references.len(),
            csv(&line.references.join(",")),
            of(line.mpn.as_ref()),
            csv(value),
            csv(&line.footprint),
            csv(mount),
            of(line.manufacturer.as_ref()),
            of(line.mpn.as_ref()),
            of(supply.map(|s| &s.distributor)),
            of(supply.map(|s| &s.sku)),
        ));
    }
    let listed: BTreeSet<&str> = lines
        .iter()
        .flat_map(|l| &l.references)
        .map(String::as_str)
        .collect();
    let mut rows: Vec<&PlacedPart> = parts
        .iter()
        .filter(|p| listed.contains(p.reference.as_str()))
        .collect();
    rows.sort_by(|a, b| zap_model::refdes::compare(&a.reference, &b.reference));
    let mut cpl = format!("{CPL_HEADER}\n");
    for p in rows {
        let (x, y) = (mm(p.position.x), mm(p.position.y));
        let pad = p.first_pin().map_or(p.position, |pin| pin.at);
        cpl.push_str(&format!(
            "{},{},{x}mm,{y}mm,{x}mm,{y}mm,{}mm,{}mm,{},{},{}\n",
            csv(&p.reference),
            csv(&p.footprint),
            mm(pad.x),
            mm(pad.y),
            if p.side.is_bottom() { "B" } else { "T" },
            degrees(p.ipc_rotation()),
            csv(&p.value)
        ));
    }
    Assembly { bom, cpl }
}
