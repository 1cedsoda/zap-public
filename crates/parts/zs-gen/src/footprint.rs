//! Land patterns, drawn by `std::package`: a design has the same ones, whether its part came from here or from std.

use zap_base::num::{Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World as _};
use zap_geom::footprint::{self as drawn, Line, Options};
use zap_lang::packages;
use zap_lang::project::{ProjectLinks, ProjectWorld, stdlib};
use zap_lang::query::{design, world};
use zs_identity::Outline;
use zs_ir::*;

use crate::GENERATOR_VERSION;
use crate::call::std_call;

/// Of the courtyard's line, which has no width of its own.
const COURTYARD_LINE: f64 = 0.05;

fn mm(v: Nm) -> f64 {
    v.0 as f64 / 1e6
}

fn pt(p: Point2) -> Pt {
    Pt::new(mm(p.x), mm(p.y))
}

/// The footprint that `call`, an expression of the type `Package`, stands for.
///
/// # Errors
/// What std has against its arguments.
pub fn drawn_by_std(call: &str) -> Result<drawn::Footprint, String> {
    let text = format!(
        "use std::units::*\nuse std::electrical::*\nuse std::package::*\n\
         component P(package: Package = {call}) {{}}\n\
         module Main() {{\n  let p = P()\n}}\ncontext Default {{ root: Main() }}\n"
    );
    let files = MemoryWorld::builder().file("main.zap".to_owned(), text);
    let files = ProjectWorld::new(files.build().map_err(|e| e.to_string())?, stdlib::embedded());
    let main = VPath::new("main.zap").map_err(|e| e.to_string())?;
    let root = files.resolve(&Root::Project, &main).map_err(|e| e.to_string())?;
    let checked = zap_lang::check(&files, root, &ProjectLinks::default());
    if let Some(d) = checked.diagnostics.iter().find(|d| d.is_error()) {
        return Err(format!("{call}: {}", d.message));
    }
    let w = world::World::new(&checked);
    let design = design::build(&w).ok_or_else(|| format!("{call}: no design"))?;
    let mut made = packages::build(&w, &design, &Options::default());
    if let Some((_, finding)) = made.findings.first() {
        return Err(format!("{call}: {finding:?}"));
    }
    let part = made
        .parts
        .pop_first()
        .ok_or_else(|| format!("{call}: no footprint"))?
        .1;
    Ok((*part.footprint).clone())
}

fn pad(p: &drawn::Pad) -> Pad {
    let (w, h) = p.size;
    let short = Nm(w.0.min(h.0));
    let shape = match &p.polygon {
        Some(points) => PadShape::Polygon {
            points: points
                .iter()
                .map(|q| Pt::new(mm(Nm(q.x.0 - p.center.x.0)), mm(Nm(q.y.0 - p.center.y.0))))
                .collect(),
        },
        None if p.shape == drawn::PadShape::Rect => PadShape::Rect,
        None => PadShape::RoundRect {
            ratio: mm(p.shape.radius(short)) / mm(short),
        },
    };
    let mut layers = vec![Layer::top(Role::Copper)];
    if p.paste.is_some() {
        layers.push(Layer::top(Role::Paste));
    }
    layers.push(Layer::top(Role::Mask));
    Pad {
        number: p.number.clone(),
        kind: PadKind::Smd,
        shape,
        at: pt(p.center),
        size: Pt::new(mm(w), mm(h)),
        rotation: p.rotation.0 as f64 / 1e6,
        layers,
        drill: None,
        mask_margin: None,
        paste_margin: p.paste.filter(|m| m.0 != 0).map(mm),
    }
}

fn lines(role: Role, of: &[Line]) -> impl Iterator<Item = Drawn> + '_ {
    of.iter().flat_map(move |line| {
        let ends = line.points.iter().zip(line.points.iter().skip(1));
        let last = line.points.last().zip(line.points.first());
        let last = last.filter(|_| line.closed && line.points.len() > 2);
        ends.chain(last).map(move |(a, b)| Drawn {
            layer: Layer::top(role),
            graphic: Graphic::Line {
                a: pt(*a),
                b: pt(*b),
                width: mm(line.width),
            },
        })
    })
}

/// Generate the footprint of an outline, or say why not.
pub fn generate(outline: &Outline) -> Result<Footprint, String> {
    let call = std_call(outline).ok_or_else(|| format!("no generator for outline {}", outline.form()))?;
    let made = drawn_by_std(&call)?;
    let name = outline.label();
    let pads: Vec<Pad> = made.pads.iter().map(pad).collect();
    let mut graphics: Vec<Drawn> = lines(Role::Fabrication, &made.fab).collect();
    let yard = Line {
        points: made.courtyard.clone(),
        width: Nm((COURTYARD_LINE * 1e6) as i64),
        closed: true,
    };
    graphics.extend(lines(Role::Courtyard, &[yard]));
    graphics.extend(lines(Role::Silkscreen, &made.silk));
    Ok(Footprint {
        ir: IR_VERSION,
        description: format!("{name}, drawn by std::package as {call} (IPC-7351B nominal)"),
        name,
        pin1: pads.iter().find(|p| p.number == "1").map(|p| p.at),
        pads,
        graphics,
        generator: Some(Generator {
            name: "std::package".into(),
            version: GENERATOR_VERSION,
            params: serde_json::json!({ "outline": outline.form(), "call": call }),
        }),
        models: vec![],
    })
}
