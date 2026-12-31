//! The placement (pick-and-place) file as CSV, one row per placed part in path order: reference, value,
//! package (the footprint name), the part origin in millimeters, the rotation of IPC-7351 in degrees counterclockwise
//! seen from the top on both sides ([`PlacedPart::ipc_rotation`]), and the side.

use crate::gerber::fmt::{csv, degrees, mm};
use crate::gerber::model::PlacedPart;

pub const HEADER: &str = "Ref,Val,Package,PosX,PosY,Rot,Side";

pub fn write(parts: &[PlacedPart]) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for p in parts {
        out.push_str(&format!(
            "{},{},{},{},{},{},{}\n",
            csv(&p.reference),
            csv(&p.value),
            csv(&p.footprint),
            mm(p.position.x),
            mm(p.position.y),
            degrees(p.ipc_rotation()),
            if p.side.is_bottom() { "bottom" } else { "top" }
        ));
    }
    out
}
