//! JLCPCB's assembly files: the BOM (`Comment, Designator, Footprint, LCSC Part #`) and the placement
//! file it calls CPL (`Designator, Mid X, Mid Y, Layer, Rotation`), from the same BOM lines and placed
//! parts as the generic files. A line JLCPCB cannot place (no LCSC part number: a hand-soldered header, a
//! generic part without a lock) is left out of both and reported, so the upload has no part without a
//! match.
//!
//! Rotation: JLCPCB rotates its own library footprint, whose zero is not always the IPC/KiCad zero our
//! footprints share. [`ROTATION_OFFSETS`] is KiBot's table of those offsets (`docs/06-production.typ`): collected by its users from JLCPCB's placement preview, not published by
//! JLCPCB. Checked pad by pad against JLCPCB's own library footprints (JLCEDA/EasyEDA official library,
//! <https://easyeda.com>) for the families of the sensor-node example: chips and LEDs 0, SOT-23-3/5 180,
//! SOIC-8 270. Two parts differ from their family, the RP2040 (LQFN-56: 0) and the USBLC6-2SC6
//! (SOT-23-6 with pin 1 bottom left: 270); a part gives its own offset with `cpl_rotation`
//! ([`CPL_ROTATION_PARAM`]). Every placement still has to be checked in that preview before an order is
//! confirmed.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::Angle;
use zap_model::{Design, Path};

use crate::gerber::bom::BomLine;
use crate::gerber::fmt::{csv, degrees, mm};
use crate::gerber::model::PlacedPart;
use crate::gerber::{Assembler, StageParts};

#[cfg(test)]
mod tests;

pub const BOM_HEADER: &str = "Comment,Designator,Footprint,LCSC Part #";
pub const CPL_HEADER: &str = "Designator,Mid X,Mid Y,Layer,Rotation";

/// A part's own CPL rotation offset in degrees (`cpl_rotation: Int`), replacing its family's entry
/// in [`ROTATION_OFFSETS`]: for a part whose library footprint at the assembler is turned differently from
/// the family's usual one.
pub const CPL_ROTATION_PARAM: &str = "cpl_rotation";

/// Footprint name prefix and the degrees JLCPCB's footprint of that family is turned against ours
/// (KiBot's internal list of rotations, the entries our generated families can produce). The longest
/// matching prefix wins; a footprint without one keeps its rotation.
pub const ROTATION_OFFSETS: &[(&str, i64)] = &[
    ("DFN-", 270),
    ("LQFP-", 270),
    ("MSOP-", 270),
    ("QFN-", 270),
    ("SO-", 270),
    ("SOIC-", 270),
    ("SOP-", 270),
    ("SOT-223", 180),
    ("SOT-23", 180),
    ("SOT-353", 180),
    ("SOT-363", 180),
    ("SOT-89", 180),
    ("SSOP-", 270),
    ("TQFP-", 270),
    ("TSOT-23", 180),
    ("TSSOP-", 270),
];

/// The offset [`ROTATION_OFFSETS`] gives a footprint, in degrees.
pub fn rotation_offset(footprint: &str) -> i64 {
    ROTATION_OFFSETS
        .iter()
        .filter(|(prefix, _)| footprint.starts_with(prefix))
        .max_by_key(|(prefix, _)| prefix.len())
        .map_or(0, |(_, offset)| *offset)
}

/// Whether somebody compared how JLCPCB turns this footprint: the families of the table, and the chips and LEDs, which
/// are turned as ours. The offset 0 of any other one is a guess.
pub fn is_offset_known(footprint: &str) -> bool {
    let is_chip = ["C_", "L_", "LED_", "R_"]
        .iter()
        .any(|p| footprint.starts_with(p));
    is_chip && footprint.contains("Metric") || ROTATION_OFFSETS.iter().any(|(p, _)| footprint.starts_with(p))
}

/// The footprints among `lines` (by instance path) that JLCPCB places in `stages` and whose rotation is a guess, with the
/// parts that have them.
pub fn guessed_rotations<'a>(
    design: &Design,
    lines: &'a [BomLine],
    stages: &[StageParts],
) -> BTreeMap<&'a str, Vec<Path>> {
    let mut out: BTreeMap<&str, Vec<Path>> = BTreeMap::new();
    let states_its_own = |path: &Path| {
        let param = design
            .instance(path)
            .and_then(|i| i.params.get(CPL_ROTATION_PARAM));
        matches!(param, Some(zap_model::Value::Int(_)))
    };
    let ordered = |path: &Path| {
        stages
            .iter()
            .any(|s| s.by == Assembler::Jlcpcb && !s.by_hand && s.parts.contains(path))
    };
    for line in lines.iter().filter(|l| !is_offset_known(&l.footprint)) {
        let paths = line.references.iter().filter_map(|r| Path::parse(r));
        let guessed: Vec<Path> = paths.filter(|p| ordered(p) && !states_its_own(p)).collect();
        if !guessed.is_empty() {
            out.entry(&line.footprint).or_default().extend(guessed);
        }
    }
    out
}
/// The rotation JLCPCB expects: that of IPC-7351 plus the family's offset; on the bottom the first is mirrored,
/// `180 - r + offset`, as KiBot writes it for JLCPCB (`fil_rot_footprint.py`, read 2026-12-28; no board of ours was ordered with
/// parts there).
pub fn rotation(part: &PlacedPart) -> Angle {
    let offset = part
        .cpl_rotation
        .unwrap_or_else(|| rotation_offset(&part.footprint));
    let ours = part.ipc_rotation().0;
    let seen = if part.side.is_bottom() {
        180_000_000 - ours
    } else {
        ours
    };
    Angle(seen + offset * 1_000_000).normalized()
}

/// The LCSC part number of a line: the SKU of its supply when it is bought at LCSC or JLCPCB.
pub fn lcsc(line: &BomLine) -> Option<&str> {
    let s = line.supply.as_ref()?;
    let d = s.distributor.to_ascii_lowercase();
    (!s.sku.is_empty() && (d.contains("lcsc") || d.contains("jlc"))).then_some(s.sku.as_str())
}

/// JLCPCB's files for one board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assembly {
    pub bom: String,
    pub cpl: String,
    /// The references without an LCSC part, in BOM order.
    pub skipped: Vec<String>,
}

/// What happens to a line without an LCSC part number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmatched {
    /// Nobody said who places it: then it is not JLCPCB.
    LeaveOut,
    /// It is JLCPCB's to place: the number stays empty, to be matched in the upload.
    Keep,
}

/// The BOM and CPL of the lines with an LCSC part number; `parts` gives their placements.
pub fn assembly(lines: &[BomLine], parts: &[PlacedPart], unmatched: Unmatched) -> Assembly {
    let mut bom = format!("{BOM_HEADER}\n");
    let mut placed = BTreeSet::new();
    let mut skipped = Vec::new();
    for line in lines {
        let sku = lcsc(line).unwrap_or_default();
        if sku.is_empty() {
            skipped.extend(line.references.iter().cloned());
            if unmatched == Unmatched::LeaveOut {
                continue;
            }
        }
        placed.extend(line.references.iter().map(String::as_str));
        let comment = ascii(&comment(line));
        bom.push_str(&format!(
            "{},{},{},{}\n",
            csv(&comment),
            csv(&line.references.join(",")),
            csv(&line.footprint),
            csv(sku)
        ));
    }
    let mut cpl = format!("{CPL_HEADER}\n");
    let mut rows: Vec<&PlacedPart> = parts
        .iter()
        .filter(|p| placed.contains(p.reference.as_str()))
        .collect();
    rows.sort_by(|a, b| zap_model::refdes::compare(&a.reference, &b.reference));
    for p in rows {
        cpl.push_str(&format!(
            "{},{}mm,{}mm,{},{}\n",
            csv(&p.reference),
            mm(p.position.x),
            mm(p.position.y),
            if p.side.is_bottom() { "Bottom" } else { "Top" },
            degrees(rotation(p))
        ));
    }
    Assembly { bom, cpl, skipped }
}

/// What a line is: its value (the nominal of a range), else the part it is bought as, else the component.
/// A range without a nominal (`141.8Ohm .. 362.4Ohm`) says less to JLCPCB's reviewer than the part number.
fn comment(line: &BomLine) -> String {
    line.value
        .as_ref()
        .and_then(|v| {
            v.nominal
                .clone()
                .or_else(|| (!v.text.contains("..")).then(|| v.text.clone()))
        })
        .or_else(|| line.mpn.clone())
        .unwrap_or_else(|| line.part.clone())
}

/// `text` in ASCII spelling (`Ohm`, `u`, `+-`): JLCPCB's BOM import reads it as plain text.
fn ascii(text: &str) -> String {
    text.replace('Ω', "Ohm").replace('µ', "u").replace('±', "+-")
}
