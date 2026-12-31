//! The IPC-D-356A netlist: one fixed-column record per pad and via with its net, so the fab's electrical
//! test checks the bare board against the design's connectivity instead of against the Gerbers alone.
//!
//! Records: `327` a surface mount pad, `317` a plated hole (component pad or via; a via has the
//! reference `VIA` and the midpoint flag `M`), `367` a non-plated hole. Columns as IPC-D-356A and KiCad's
//! writer (`pcbnew/exporters/export_d356.cpp`): net 4-17, reference 21-26, `-`, pad 28-31, midpoint 32,
//! hole `D` + diameter + `P`/`U` 33-38, access `A` + layer 39-41 (`00` both sides, `01` the top, the
//! copper count the bottom), position, size and rotation, soldermask `S` + code (bit 1 the top covered,
//! bit 2 the bottom). Units `CUST 1`: millimeters at 0.001 mm, degrees; y up as in the Gerbers. A net
//! name longer than its 14 columns gets an alias (`P  NNAME1 <name>`); a pad on no net is `N/C`.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_geom::layers::Side;

use crate::gerber::Software;
use crate::gerber::model::{
    AperFunction, CopperSide, DrillFunction, FabData, Flash, Hole, LayerFunction, Object, PadShape, PinRef,
    copper_side,
};

#[cfg(test)]
mod tests;

/// A place where the fab can touch a net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Record {
    pub kind: u16,
    pub net: String,
    pub reference: String,
    pub pad: String,
    /// The path of the pin inside its part.
    pub pin: Option<String>,
    pub midpoint: bool,
    /// Diameter and plated.
    pub hole: Option<(Nm, bool)>,
    pub access: usize,
    pub at: Point2,
    pub size: (Nm, Nm),
    /// Whole degrees, 0..360.
    pub rotation: i64,
    pub soldermask: u8,
}

impl Record {
    /// Whether a needle from `side` meets copper on a board of `count` copper layers.
    pub fn is_open_from(&self, side: Side, count: usize) -> bool {
        let (access, covered) = match side {
            Side::Top => (1, 1),
            Side::Bottom => (count, 2),
        };
        (self.access == 0 || self.access == access) && self.soldermask & covered == 0
    }
}

/// The places of the netlist in its order.
pub(super) fn records(data: &FabData) -> Vec<Record> {
    let openings = mask_openings(data);
    let mask = |at: Point2| -> u8 {
        let mut code = 3;
        if openings.contains(&(Side::Top, at.x.0, at.y.0)) {
            code &= !1;
        }
        if openings.contains(&(Side::Bottom, at.x.0, at.y.0)) {
            code &= !2;
        }
        code
    };
    let holes = || data.drills.iter().flat_map(|set| &set.holes);
    // Several vias may stand on each other.
    let vias = |at: Point2| {
        let sets = data.drills.iter();
        let holes = sets.flat_map(|set| set.holes.iter().map(move |h| (set, h)));
        holes.filter(move |(_, h)| h.function == DrillFunction::ViaDrill && center(h) == at)
    };
    let mut records = Vec::new();
    let mut seen_pads = BTreeSet::new();
    let mut seen_vias = BTreeSet::new();
    for layer in &data.layers {
        let LayerFunction::Copper { position, count } = layer.function else {
            continue;
        };
        for object in &layer.objects {
            let Object::Flash(flash) = object else {
                continue;
            };
            match (flash.function, &flash.attrs.pin) {
                (Some(AperFunction::SmdPad | AperFunction::Fiducial), Some(pin)) => {
                    if seen_pads.insert((pin.reference.clone(), pin.pad.clone(), flash.at.x.0, flash.at.y.0))
                    {
                        let access = match copper_side(position, count) {
                            CopperSide::Bottom => count,
                            _ => position,
                        };
                        records.push(pad_record(327, flash, pin, None, access, mask(flash.at)));
                    }
                }
                (Some(AperFunction::ComponentPad), Some(pin)) => {
                    if seen_pads.insert((pin.reference.clone(), pin.pad.clone(), flash.at.x.0, flash.at.y.0))
                    {
                        let hole = holes()
                            .find(|h| {
                                h.function == DrillFunction::ComponentDrill
                                    && center(h) == flash.at
                                    && h.attrs.pin.as_ref() == Some(pin)
                            })
                            .map(|h| (h.diameter, true));
                        records.push(pad_record(317, flash, pin, hole, 0, mask(flash.at)));
                    }
                }
                (Some(AperFunction::ViaPad), _) if seen_vias.insert((flash.at.x.0, flash.at.y.0)) => {
                    for (set, hole) in vias(flash.at) {
                        records.push(Record {
                            kind: 317,
                            net: net_of(flash.attrs.net.as_deref()),
                            reference: "VIA".to_owned(),
                            pad: String::new(),
                            pin: None,
                            midpoint: true,
                            hole: Some((hole.diameter, true)),
                            // From both sides, from the outer layer it reaches, or from the first inner one.
                            access: match (set.from, set.to) {
                                (1, to) if to == set.copper_count => 0,
                                (_, to) if to == set.copper_count => to,
                                (from, _) => from,
                            },
                            at: flash.at,
                            size: extent(flash.shape),
                            rotation: 0,
                            soldermask: mask(flash.at),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    for hole in holes().filter(|h| h.function == DrillFunction::MechanicalDrill) {
        records.push(Record {
            kind: 367,
            net: "N/C".to_owned(),
            reference: hole.attrs.component.clone().unwrap_or_default(),
            pad: String::new(),
            pin: None,
            midpoint: false,
            hole: Some((hole.diameter, false)),
            access: 0,
            at: center(hole),
            size: (hole.diameter, hole.diameter),
            rotation: 0,
            soldermask: mask(center(hole)),
        });
    }
    records
}

/// The netlist of `data`.
pub fn write(data: &FabData, software: &Software) -> String {
    let records = records(data);
    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut alias_lines = String::new();
    for record in &records {
        if record.net.chars().count() > 14 && !aliases.contains_key(&record.net) {
            let alias = format!("NNAME{}", aliases.len() + 1);
            alias_lines.push_str(&format!("P  {alias:<6} {}\n", record.net));
            aliases.insert(record.net.clone(), alias);
        }
    }
    let mut out = format!(
        "C  IPC-D-356A netlist written by {} {} {}\n",
        software.vendor, software.application, software.version
    );
    out.push_str(&format!("P  JOB   {}\n", data.name));
    out.push_str("P  CODE  00\n");
    out.push_str("P  UNITS CUST 1\n");
    out.push_str("P  DIM   N\n");
    out.push_str(&alias_lines);
    for record in &records {
        out.push_str(&line(record, aliases.get(&record.net).unwrap_or(&record.net)));
        out.push('\n');
    }
    out.push_str("999\n");
    out
}

fn pad_record(
    kind: u16,
    flash: &Flash,
    pin: &PinRef,
    hole: Option<(Nm, bool)>,
    access: usize,
    soldermask: u8,
) -> Record {
    let micro = flash.rotation.normalized().0;
    Record {
        kind,
        net: net_of(flash.attrs.net.as_deref()),
        reference: pin.reference.clone(),
        pad: pin.pad.clone(),
        pin: pin.pin.clone(),
        midpoint: false,
        hole,
        access,
        at: flash.at,
        size: extent(flash.shape),
        rotation: ((micro + 500_000) / 1_000_000) % 360,
        soldermask,
    }
}

/// The middle of a hole: a slot's `at` and `end` are its two ends.
fn center(hole: &Hole) -> Point2 {
    match hole.end {
        Some(end) => Point2::new(Nm((hole.at.x.0 + end.x.0) / 2), Nm((hole.at.y.0 + end.y.0) / 2)),
        None => hole.at,
    }
}

fn net_of(net: Option<&str>) -> String {
    match net {
        Some(n) if !n.is_empty() => n.to_owned(),
        _ => "N/C".to_owned(),
    }
}

fn extent(shape: PadShape) -> (Nm, Nm) {
    match shape {
        PadShape::Circle { diameter } => (diameter, diameter),
        PadShape::Rect { w, h } | PadShape::Obround { w, h } | PadShape::RoundRect { w, h, .. } => (w, h),
    }
}

/// Where the soldermask layers open: `(side, x, y)` of their flashes.
fn mask_openings(data: &FabData) -> BTreeSet<(Side, i64, i64)> {
    let mut out = BTreeSet::new();
    for layer in &data.layers {
        if let LayerFunction::Soldermask(side) = layer.function {
            for object in &layer.objects {
                if let Object::Flash(flash) = object {
                    out.insert((side, flash.at.x.0, flash.at.y.0));
                }
            }
        }
    }
    out
}

/// `v` in micrometers, rounded half away from zero.
fn um(v: Nm) -> i64 {
    let (q, r) = (v.0 / 1000, v.0 % 1000);
    if r >= 500 {
        q + 1
    } else if r <= -500 {
        q - 1
    } else {
        q
    }
}

/// A size or drill field: four digits of micrometers, 9.999 mm the most the column holds.
fn size(v: Nm) -> i64 {
    um(v).clamp(0, 9999)
}

fn line(r: &Record, net: &str) -> String {
    let mut s = format!(
        "{:03}{:<14.14}   {:<6.6}{}{:<4.4}{}",
        r.kind,
        net,
        r.reference,
        if r.pad.is_empty() { ' ' } else { '-' },
        r.pad,
        if r.midpoint { 'M' } else { ' ' },
    );
    match r.hole {
        Some((diameter, plated)) => {
            s.push_str(&format!(
                "D{:04}{}",
                size(diameter),
                if plated { 'P' } else { 'U' }
            ));
        }
        None => s.push_str("      "),
    }
    s.push_str(&format!(
        "A{:02}X{:+07}Y{:+07}X{:04}Y{:04}R{:03} S{}",
        r.access,
        um(r.at.x),
        um(r.at.y),
        size(r.size.0),
        size(r.size.1),
        r.rotation,
        r.soldermask,
    ));
    s
}
