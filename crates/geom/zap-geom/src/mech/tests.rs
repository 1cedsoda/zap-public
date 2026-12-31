#![allow(clippy::unwrap_used)]

use zap_base::num::Angle;
use zap_base::world::{ContentHash, Root, RootedPath, VPath};

use super::*;
use crate::cad::{EngineId, ModelPart, SCHEMA};
use crate::value::Region;

const MM: i64 = 1_000_000;

fn at(x: i64, y: i64, z: i64) -> [Nm; 3] {
    [Nm(x * MM), Nm(y * MM), Nm(z * MM)]
}

fn turned(x: i64, y: i64, z: i64) -> [Angle; 3] {
    [x, y, z].map(|d| Angle(d * MM))
}

fn path(text: &str) -> Path {
    Path::parse(text).unwrap()
}

fn stated(solid: value::Solid, pose: Pose) -> StatedBody {
    StatedBody {
        solid,
        material: Material::Plastic,
        pose,
        span: Span::DETACHED,
    }
}

fn file(name: &str) -> ModelFile {
    ModelFile {
        path: RootedPath::new(Root::Project, VPath::new(name).unwrap()),
        content: ContentHash::of(name.as_bytes()),
    }
}

/// One triangle that spans a box of 1 x 2 x 3 mm from the origin.
fn model() -> Arc<Model> {
    Arc::new(Model {
        schema: SCHEMA,
        engine: EngineId {
            name: "test".into(),
            version: "1".into(),
            adapter: 1,
        },
        units: Vec::new(),
        parts: vec![ModelPart {
            name: String::new(),
            color: None,
            positions: vec![at(0, 0, 0), at(1, 2, 0), at(1, 0, 3)],
            indices: vec![0, 1, 2],
        }],
        planes: Vec::new(),
        notes: Vec::new(),
    })
}

#[test]
fn a_fixture_carries_its_pose_into_every_body() {
    let plate = value::Solid::cuboid((Nm(0), Nm(0), Nm(0)), (Nm(4 * MM), Nm(2 * MM), Nm(MM))).unwrap();
    let shell = value::Solid::Model {
        file: file("mech/case.step"),
        pose: Pose::default(),
    };
    let mechanics = Mechanics {
        device: None,
        parts: BTreeMap::new(),
        fixtures: vec![Fixture {
            path: path("case"),
            on: None,
            pose: Pose {
                at: at(10, 0, 0),
                rot: turned(0, 0, 90),
            },
            bodies: vec![
                stated(plate, Pose::default()),
                stated(
                    shell,
                    Pose {
                        at: at(0, 0, 5),
                        rot: turned(180, 0, 0),
                    },
                ),
            ],
        }],
    };
    assert_eq!(
        mechanics.files().keys().collect::<Vec<_>>(),
        [&file("mech/case.step")]
    );
    let models = Models::from([(file("mech/case.step"), (ContentHash::of(b"x"), model()))]);
    let resolved = mechanics.resolve(&models).unwrap();
    let body = &resolved.fixtures[0].body;
    assert_eq!(body.parts[0].solid.bounds(), (at(8, 0, 0), at(10, 4, 1)));
    // Turned over about x: (1, -2, -3), up by 5, then a quarter turn about z and right by 10.
    assert_eq!(body.models[0].bounds(), (at(10, 0, 2), at(12, 1, 5)));
}

#[test]
fn a_part_whose_model_is_missing_keeps_the_generated_body() {
    let solid = value::Solid::Model {
        file: file("models/usb_c.step"),
        pose: Pose::default(),
    };
    let mechanics = Mechanics {
        device: None,
        parts: BTreeMap::from([(path("j1"), vec![stated(solid, Pose::default())])]),
        fixtures: Vec::new(),
    };
    assert!(mechanics.resolve(&Models::new()).unwrap().parts.is_empty());
    let models = Models::from([(file("models/usb_c.step"), (ContentHash::of(b"x"), model()))]);
    assert_eq!(
        mechanics.resolve(&models).unwrap().parts[&path("j1")]
            .models
            .len(),
        1
    );
}

#[test]
fn a_prism_lies_along_its_axis() {
    // A square of 2 mm around (3, 4) in the plane across the axis.
    let area = Region::rect(Point2::new(Nm(3 * MM), Nm(4 * MM)), Nm(MM), Nm(MM), Nm(0)).unwrap();
    let bounds = |axis| {
        let solid = value::Solid::prism(axis, area.clone(), Nm(5 * MM), Nm(9 * MM)).unwrap();
        let mut body = Body3d::default();
        add(
            &mut body,
            &solid,
            Material::Metal,
            &Pose::default(),
            &Models::new(),
        )
        .unwrap();
        body.parts[0].solid.bounds()
    };
    assert_eq!(bounds(value::Axis::X), (at(5, 2, 3), at(9, 4, 5)));
    assert_eq!(bounds(value::Axis::Y), (at(2, 5, 3), at(4, 9, 5)));
}

#[test]
fn a_tilted_area_with_a_hole_keeps_its_hole() {
    let ring = Region::rect(Point2::ORIGIN, Nm(5 * MM), Nm(5 * MM), Nm(0)).unwrap();
    let hole = Region::circle(Point2::ORIGIN, Nm(MM)).unwrap();
    let area = ring.boolean(&hole, crate::poly::BoolOp::Difference).unwrap();
    let solid = value::Solid::extrude(area, Nm(2 * MM)).unwrap();
    let mut body = Body3d::default();
    let pose = Pose {
        at: at(0, 0, 0),
        rot: turned(90, 0, 0),
    };
    add(&mut body, &solid, Material::Metal, &pose, &Models::new()).unwrap();
    let Solid::Swept { holes, .. } = &body.parts[0].solid else {
        panic!("{body:?}");
    };
    assert_eq!(holes.len(), 1);
    assert_eq!(body.bounds().unwrap(), (at(-5, -2, -5), at(5, 0, 5)));
}

#[test]
fn a_disc_stays_round() {
    let disc = Region::circle(Point2::new(Nm(3 * MM), Nm(4 * MM)), Nm(MM)).unwrap();
    let of = |solid, pose: Pose| {
        let body = posed(&solid, Material::Metal, &pose).unwrap();
        assert!(
            matches!(body.parts[0].solid, Solid::Cylinder { radius: Nm(MM), .. }),
            "{body:?}"
        );
        // A land pattern reads the same shape.
        if pose == Pose::default() {
            assert_eq!(
                crate::footprint::solids(&solid).unwrap(),
                [body.parts[0].solid.clone()]
            );
        }
        body.bounds().unwrap()
    };
    let up = value::Solid::extrude(disc.clone(), Nm(2 * MM)).unwrap();
    assert_eq!(of(up.clone(), Pose::default()), (at(2, 3, 0), at(4, 5, 2)));
    let along = |axis| value::Solid::prism(axis, disc.clone(), Nm(5 * MM), Nm(9 * MM)).unwrap();
    assert_eq!(
        of(along(value::Axis::X), Pose::default()),
        (at(5, 2, 3), at(9, 4, 5))
    );
    assert_eq!(
        of(along(value::Axis::Y), Pose::default()),
        (at(2, 5, 3), at(4, 9, 5))
    );
    // Turned over about x.
    let over = Pose {
        at: at(0, 0, 5),
        rot: turned(180, 0, 0),
    };
    assert_eq!(of(up, over), (at(2, -5, 3), at(4, -3, 5)));
}
