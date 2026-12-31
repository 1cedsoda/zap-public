//! How large a 3D model file is, seen from above, without a CAD kernel. A file whose parts are placed by
//! transformations gives nothing rather than a wrong size.

use std::collections::HashMap;
use std::str::from_utf8;
use zs_ir::geom::{self, Bounds};
use zs_ir::{Body, Pt};

/// KiCad reads VRML files in tenths of an inch.
const VRML_UNIT: f64 = 2.54;
const NEAR: f64 = 1e-6;

pub(crate) fn of_file(format: &str, bytes: &[u8]) -> Option<Bounds> {
    let text = String::from_utf8_lossy(bytes);
    let b = match format {
        "step" | "stp" => step(&text),
        "wrl" => vrml(&text),
        "glb" => glb(bytes),
        _ => None,
    }?;
    (!b.is_empty() && b.width() > 0.0 && b.height() > 0.0).then_some(b)
}

/// The extent where the body says the model sits. Tilted models would need all three axes.
pub(crate) fn placed(b: Bounds, body: &Body) -> Option<Bounds> {
    if body.rotation[0].abs() > NEAR || body.rotation[1].abs() > NEAR {
        return None;
    }
    let corners = [b.lo, Pt::new(b.hi.x, b.lo.y), b.hi, Pt::new(b.lo.x, b.hi.y)];
    Some(Bounds::of(corners.map(|p| {
        let scaled = Pt::new(p.x * body.scale[0], p.y * body.scale[1]);
        let r = geom::rotate(scaled, body.rotation[2]);
        Pt::new(r.x + body.offset[0], r.y + body.offset[1])
    })))
}

/// `#12=NAME(arguments)` of every simple entity.
fn entities(text: &str) -> HashMap<u32, (&str, &str)> {
    text.split(';')
        .filter_map(|line| {
            let (id, rest) = line.trim().strip_prefix('#')?.split_once('=')?;
            let (name, args) = rest.trim().split_once('(')?;
            let args = args.trim_end().strip_suffix(')')?;
            Some((id.trim().parse().ok()?, (name.trim(), args)))
        })
        .collect()
}

fn references(args: &str) -> Vec<u32> {
    args.split(['(', ')', ','])
        .filter_map(|a| a.trim().strip_prefix('#')?.parse().ok())
        .collect()
}

fn numbers(args: &str) -> Vec<f64> {
    args.split(['(', ')', ',', ' ', '\n', '\r', '\t'])
        .filter_map(|a| a.parse().ok())
        .collect()
}

/// The corners of the solids. Free points of a STEP file (centres, poles of splines) lie anywhere, so only
/// those a vertex names count.
fn step(text: &str) -> Option<Bounds> {
    let packed: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if !packed.contains("SI_UNIT(.MILLI.,.METRE.)") || packed.contains("'INCH'") {
        return None;
    }
    let all = entities(text);
    let point = |id: &u32| {
        let (name, args) = all.get(id)?;
        let n = numbers(args.rsplit_once('(').map_or(args, |(_, p)| p));
        (*name == "CARTESIAN_POINT" && n.len() == 3).then(|| [n[0], n[1], n[2]])
    };
    // A placement by its numbers: where it is and how it is turned.
    let placement = |id: &u32| -> Option<Vec<f64>> {
        let (_, args) = all.get(id)?;
        let mut out = Vec::new();
        for r in references(args) {
            out.extend(numbers(all.get(&r)?.1.rsplit_once('(').map_or("", |(_, p)| p)));
        }
        Some(out)
    };
    for (name, args) in all.values() {
        if *name == "ITEM_DEFINED_TRANSFORMATION" {
            let ends = references(args);
            let (a, b) = (placement(ends.first()?)?, placement(ends.get(1)?)?);
            if a.len() != b.len() || a.iter().zip(&b).any(|(x, y)| (x - y).abs() > NEAR) {
                return None;
            }
        }
    }
    Some(Bounds::of(
        all.values()
            .filter(|(name, _)| *name == "VERTEX_POINT")
            .filter_map(|(_, args)| point(references(args).first()?))
            .map(|p| Pt::new(p[0], p[1])),
    ))
}

fn vrml(text: &str) -> Option<Bounds> {
    // Files of older libraries place their shapes with transformations.
    if ["translation", "rotation", "scale "]
        .iter()
        .any(|w| text.contains(w))
    {
        return None;
    }
    let mut b = Bounds::EMPTY;
    for part in text.split("point").skip(1) {
        let Some(list) = part.trim_start().strip_prefix('[') else {
            continue;
        };
        let n = numbers(list.split(']').next()?);
        b = b.union(Bounds::of(
            n.as_chunks::<3>()
                .0
                .iter()
                .map(|[x, y, _]| Pt::new(x * VRML_UNIT, y * VRML_UNIT)),
        ));
    }
    Some(b)
}

/// The accessors of a binary glTF state their extent; nodes may move it.
fn glb(bytes: &[u8]) -> Option<Bounds> {
    let length = u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?) as usize;
    let json: serde_json::Value = serde_json::from_str(from_utf8(bytes.get(20..20 + length)?).ok()?).ok()?;
    let moved = json["nodes"].as_array()?.iter().any(|n| {
        ["matrix", "translation", "rotation", "scale"]
            .iter()
            .any(|k| n.get(k).is_some())
    });
    if moved {
        return None;
    }
    let mut b = Bounds::EMPTY;
    for mesh in json["meshes"].as_array()? {
        for p in mesh["primitives"].as_array()? {
            let a = &json["accessors"][p["attributes"]["POSITION"].as_u64()? as usize];
            let at = |end: &str, i: usize| a[end][i].as_f64();
            // glTF is in metres with y up, so the board plane is x and -z.
            b = b.union(Bounds::of([
                Pt::new(at("min", 0)? * 1000.0, -at("max", 2)? * 1000.0),
                Pt::new(at("max", 0)? * 1000.0, -at("min", 2)? * 1000.0),
            ]));
        }
    }
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: &str = "DATA;\n#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
        #2=CARTESIAN_POINT('',(-1.5,-0.8,0.));\n#3=CARTESIAN_POINT('',(1.5,\n 0.8,1.));\n\
        #4=CARTESIAN_POINT('',(90.,90.,0.));\n#5=VERTEX_POINT('',#2);\n#6 = VERTEX_POINT ( '', #3 );\n\
        #7=DIRECTION('',(0.,0.,1.));\n#8=AXIS2_PLACEMENT3D('',#2,#7,$);\n#9=AXIS2_PLACEMENT3D('',#3,#7,$);\n";

    #[test]
    fn a_step_file_is_as_large_as_its_vertices() {
        let b = of_file("step", STEP.as_bytes()).unwrap();
        assert_eq!((b.width(), b.height()), (3.0, 1.6));
    }

    #[test]
    fn a_file_with_moved_parts_or_other_units_is_not_measured() {
        let same = format!("{STEP}#10=ITEM_DEFINED_TRANSFORMATION('','',#8,#8);\n");
        assert!(of_file("step", same.as_bytes()).is_some());
        let moved = format!("{STEP}#10=ITEM_DEFINED_TRANSFORMATION('','',#8,#9);\n");
        assert!(of_file("step", moved.as_bytes()).is_none());
        let inch = STEP.replace(".MILLI.", "$");
        assert!(of_file("step", inch.as_bytes()).is_none());
    }

    #[test]
    fn vrml_points_are_tenths_of_an_inch() {
        let wrl = "Shape { geometry IndexedFaceSet { coord Coordinate { point [ 0 0 0, 1 0.5 0 ] } } }";
        let b = of_file("wrl", wrl.as_bytes()).unwrap();
        assert!((b.width() - 2.54).abs() < 1e-9 && (b.height() - 1.27).abs() < 1e-9);
        let moved = format!("Transform {{ translation 1 0 0 children [ {wrl} ] }}");
        assert!(of_file("wrl", moved.as_bytes()).is_none());
    }
}
