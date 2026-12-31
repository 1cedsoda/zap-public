use std::sync::Arc;

use zap_base::diag::FileId;
use zap_base::num::{Limits, Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World as _};
use zap_geom::poly::Join;
use zap_geom::value::Region;

use super::super::design::{self, Design};
use super::super::value::{KernelCall, Phase};
use super::*;
use crate::project::stdlib::embedded;
use crate::project::{ProjectLinks, ProjectWorld};
use crate::{Checked, check};

fn checked(text: &str) -> Checked {
    let text = format!(
        "use std::units::*\nuse std::geometry::*\nuse std::electrical::Net\nuse std::passive::TestPoint\n{text}"
    );
    let world = MemoryWorld::builder().file("a.zap", text).build().unwrap();
    let world = ProjectWorld::new(world, embedded());
    let id: FileId = world
        .resolve(&Root::Project, &VPath::new("a.zap").unwrap())
        .unwrap();
    let checked = check(&world, id, &ProjectLinks::default());
    assert_eq!(checked.diagnostics, []);
    checked
}

fn compute(name: &str, args: &Args) -> Result<Value, Stop> {
    super::compute(name, args, Steps::default())
}
fn mm(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000))
}

/// A file-level constant.
fn constant(w: &World<'_>, name: &str) -> Value {
    let def = w
        .program
        .def_ids()
        .find(|d| w.name(*d) == name && w.program.def(*d).file.0 == 0);
    w.constant(def.unwrap())
}

fn built<'a>(w: &World<'a>) -> Design {
    design::build(w).unwrap()
}

/// A placement: the first part stands at (3 mm, 4 mm), every part has a courtyard of 2 mm by 2 mm.
struct Placed;

impl Leaves for Placed {
    fn call(&mut self, call: &KernelCall) -> Option<Value> {
        let (_, Value::Instance(0)) = call.args.first()? else {
            return None;
        };
        match &*call.name {
            "center" | "origin" => Some(point_value(mm(3, 4))),
            "courtyard" => {
                let area = Region::rect(mm(3, 4), Nm(1_000_000), Nm(1_000_000), Nm::ZERO).ok()?;
                Some(geometry(Geometry::Region(area)))
            }
            _ => None,
        }
    }

    fn object(&mut self, object: &Value) -> Option<Value> {
        matches!(object, Value::Instance(0)).then(|| point_value(mm(3, 4)))
    }
}

#[test]
fn calls_over_poses_are_computed_by_whoever_knows_them() {
    let checked = checked(
        "module Main() {
           port a: Net
           let t = TestPoint() { p: a }
           assert t.center == (3mm, 4mm)
           assert distance(origin, t.center) == 5mm
           assert (t.courtyard - rect(2mm, 1mm, at: t.center)).area() == 2mm2
           assert distance(t, (3mm, 4mm)) == 0mm
           assert t.courtyard.left.start == (2mm, 5mm)
           assert t.center == (3mm, 5mm)
         }",
    );
    let w = World::new(&checked);
    let design = built(&w);
    // Until then nothing is said.
    assert_eq!(design::diagnostics(&w, Some(&design)), []);
    let asserts = &design.instances[0].fragment.assertions;
    let held: Vec<Option<bool>> = asserts
        .iter()
        .map(|a| {
            assert_eq!(a.condition.later(), Some(Phase::Geometry));
            force_condition(&w, &a.condition, &mut Placed).unwrap().known()
        })
        .collect();
    assert_eq!(
        held,
        [
            Some(true),
            Some(true),
            Some(true),
            Some(true),
            Some(true),
            Some(false)
        ]
    );
}

#[test]
fn what_a_later_phase_makes_impossible_is_a_fault() {
    let checked = checked(
        "module Main() {
           port a: Net
           let t = TestPoint() { p: a }
           assert t.courtyard.offset(-1mm).area() == 0mm2
           assert fillet(t.courtyard, radius: 3mm).area() == 0mm2
           assert segment(t.center, (3mm, 4mm)).length() == 0mm
         }",
    );
    let w = World::new(&checked);
    let design = built(&w);
    let asserts = &design.instances[0].fragment.assertions;
    let of = |i: usize| force_condition(&w, &asserts[i].condition, &mut Placed);
    assert_eq!(of(0).unwrap().known(), Some(true));
    assert_eq!(of(2).unwrap_err().code, codes::GEOM_INVALID);
}

#[test]
fn set_operations_and_offsets_are_those_of_the_polygon_kernel() {
    let checked = checked(
        "let a = rect(4mm, 2mm)
         let b = circle(d: 3mm, center: (1mm, 1mm))
         let sum = a + b
         let rest = a - b
         let both = a & b
         let grown = (a + b).offset(0.3mm)
         let shrunk = (a - b).offset(-0.2mm)",
    );
    let w = World::new(&checked);
    let shape = |name: &str| match constant(&w, name) {
        Value::Geometry(g) => match &*g {
            Geometry::Region(r) => r.shape().unwrap(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let (a, b) = (shape("a"), shape("b"));
    let by = |s: &zap_geom::poly::Shape, nm| s.offset(Nm(nm), Join::Round, Nm(1_000)).unwrap();
    assert_eq!(shape("sum"), a.boolean(&b, BoolOp::Union));
    assert_eq!(shape("rest"), a.boolean(&b, BoolOp::Difference));
    assert_eq!(shape("both"), a.boolean(&b, BoolOp::Intersection));
    assert_eq!(shape("grown"), by(&shape("sum"), 300_000));
    assert_eq!(shape("shrunk"), by(&shape("rest"), -200_000));
}

#[test]
fn a_range_is_no_coordinate_and_a_field_waits() {
    let range = Value::from(Quantity::from(Limits::new(Bound::from(1), Bound::from(2))));
    let one = Value::from(Quantity::point(1));
    let args = |w: &Value| -> Vec<(Arc<str>, Value)> {
        vec![
            ("w".into(), w.clone()),
            ("h".into(), one.clone()),
            ("at".into(), point_value(mm(0, 0))),
            ("radius".into(), Value::from(Quantity::point(0))),
        ]
    };
    let Err(Stop::Fault(fault)) = compute("rect", &args(&range)) else {
        panic!("a range has no width");
    };
    assert_eq!(
        (fault.code, fault.argument.as_deref()),
        (codes::NOT_EXACT, Some("w"))
    );
    assert_eq!(
        compute("rect", &args(&Value::Later(Phase::Fields))),
        Err(Stop::Later)
    );
    assert_eq!(compute("rect", &args(&Value::Error)), Err(Stop::Broken));
    assert!(compute("rect", &args(&one)).is_ok());
}

#[test]
fn a_shared_part_is_computed_once() {
    // Doubling a shape forty times names its first form 2^40 times.
    let start = Value::Kernel(Arc::new(KernelCall {
        def: None,
        name: "courtyard".into(),
        args: vec![("of".into(), Value::Instance(0))],
    }));
    let grown = (0..40).fold(start, |v, _| {
        Value::Kernel(Arc::new(KernelCall {
            def: None,
            name: "union".into(),
            args: vec![("a".into(), v.clone()), ("b".into(), v)],
        }))
    });
    let checked = checked("module Main() { port a: Net }");
    let w = World::new(&checked);
    let Value::Geometry(area) = force(&w, &grown, &mut Placed).unwrap() else {
        panic!("no area");
    };
    assert!(matches!(&*area, Geometry::Region(r) if r.area().unwrap() == Bound::from(4_000_000_000_000i64)));
}

/// Every area that a case of the corpus names, with each other and grown and shrunk.
#[test]
fn the_corpus_gives_what_the_polygon_kernel_gives() {
    let spec = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let (files, _) = zap_test::discover(&spec);
    let mut areas: Vec<Value> = Vec::new();
    for case in files
        .iter()
        .filter(|f| f.stem() == "geometry")
        .flat_map(|f| &f.cases)
    {
        let world = MemoryWorld::builder()
            .file("a.zap", case.source.clone())
            .build()
            .unwrap();
        let world = ProjectWorld::new(world, embedded());
        let id = world
            .resolve(&Root::Project, &VPath::new("a.zap").unwrap())
            .unwrap();
        let checked = check(&world, id, &ProjectLinks::default());
        let w = World::new(&checked);
        let lets = w.program.def_ids().filter(|d| {
            let of = w.program.def(*d);
            of.kind == super::super::super::program::DefKind::Let && of.file.0 == 0
        });
        for value in lets.map(|d| w.constant(d)) {
            let all = value
                .elements()
                .map_or(vec![value], |e| e.into_iter().map(|(_, v)| v).collect());
            areas.extend(all.into_iter().filter(|v| region(v).is_ok()));
        }
    }
    areas.dedup();
    assert!(areas.len() > 10, "{}", areas.len());
    let shape = |v: &Value| region(v).unwrap().shape().unwrap();
    for a in &areas {
        for b in &areas {
            for (name, op) in [
                ("union", BoolOp::Union),
                ("minus", BoolOp::Difference),
                ("intersect", BoolOp::Intersection),
            ] {
                let ours = compute(name, &[("a".into(), a.clone()), ("b".into(), b.clone())]).unwrap();
                assert_eq!(
                    shape(&ours),
                    shape(a).boolean(&shape(b), op),
                    "{name} {a:?} {b:?}"
                );
            }
        }
        for by in [250_000, -250_000] {
            let ours = compute(
                "offset",
                &[("a".into(), a.clone()), ("by".into(), metres(Nm(by)))],
            )
            .unwrap();
            let kernel = shape(a).offset(Nm(by), Join::Round, Nm(1_000)).unwrap();
            assert_eq!(shape(&ours), kernel, "offset {by} {a:?}");
        }
    }
}
