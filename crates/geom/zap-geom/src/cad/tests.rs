use std::sync::Arc;
use std::time::Duration;

use zap_base::num::{Angle, Nm};
use zap_base::world::ContentHash;

use crate::cad::conformance::{cases, check, check_refusals};
use crate::cad::{
    CadErrorKind, EngineId, Model, PlacedModel, Pose, Recorded, Recording, Tessellation, key, request,
};

/// Written from the real engine by `ZAP_BLESS=1` and the test `cad` of `zap`.
const RECORDINGS: &str = include_str!("../../tests/fixtures/cad-conformance.json");

pub fn recorded() -> Recorded {
    let recordings: Vec<Recording> = serde_json::from_str(RECORDINGS).unwrap();
    Recorded::new(recordings[0].model.engine.clone(), recordings)
}

/// The recorded model of a conformance case.
pub fn model(name: &str) -> Model {
    let case = cases().into_iter().find(|c| c.name == name).unwrap();
    check(&recorded(), &case, Duration::ZERO).unwrap()
}

fn engine(version: &str) -> EngineId {
    EngineId {
        name: "e".to_owned(),
        version: version.to_owned(),
        adapter: 1,
    }
}

#[test]
fn the_recorded_adapter_conforms() {
    let kernel = recorded();
    let failures: Vec<String> = cases()
        .iter()
        .filter_map(|case| check(&kernel, case, Duration::ZERO).err())
        .chain(check_refusals(&kernel, Duration::ZERO).err())
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn the_key_depends_on_the_file_the_engine_and_the_tolerance() {
    let fine = Tessellation {
        chord: Nm(10_000),
        ..Tessellation::default()
    };
    let base = key(&engine("1"), b"a", &Tessellation::default()).unwrap();
    assert_eq!(base, key(&engine("1"), b"a", &Tessellation::default()).unwrap());
    assert_ne!(base, key(&engine("2"), b"a", &Tessellation::default()).unwrap());
    assert_ne!(base, key(&engine("1"), b"b", &Tessellation::default()).unwrap());
    assert_ne!(base, key(&engine("1"), b"a", &fine).unwrap());
}

#[test]
fn a_request_is_a_line_and_the_file() {
    let step = b"ISO-10303-21;\nEND-ISO-10303-21;\n";
    let message = request(step, &Tessellation::default()).unwrap();
    let text = String::from_utf8(message).unwrap();
    let (head, file) = text.split_once('\n').unwrap();
    assert_eq!(head, r#"{"schema":1,"chord":50000,"angle":20000000,"bytes":32}"#);
    assert_eq!(file.as_bytes(), step);
}

#[test]
fn answers_that_contradict_themselves_are_refused() {
    let good = serde_json::to_value(model("so8")).unwrap();
    let read = |spoil: &dyn Fn(&mut serde_json::Value)| {
        let mut value = good.clone();
        spoil(&mut value);
        Model::from_json(&serde_json::to_vec(&value).unwrap())
    };
    assert!(read(&|_| {}).is_ok());
    let error = read(&|v| v["schema"] = 2.into()).unwrap_err();
    assert!(matches!(error.kind(), CadErrorKind::Schema { found: 2 }));
    let spoils: [&dyn Fn(&mut serde_json::Value); 5] = [
        &|v| v["parts"][0]["indices"][0] = 100_000.into(),
        &|v| drop(v["parts"][0]["indices"].as_array_mut().unwrap().pop()),
        &|v| v["parts"][0]["positions"][0][0] = i64::MAX.into(),
        &|v| v["planes"][0]["part"] = 99.into(),
        &|v| v["parts"] = serde_json::json!([]),
    ];
    for (i, spoil) in spoils.into_iter().enumerate() {
        assert_eq!(read(spoil).unwrap_err().code(), "cad.bad_output", "{i}");
    }
    assert_eq!(Model::from_json(b"{").unwrap_err().code(), "cad.bad_output");
}

#[test]
fn a_pose_turns_about_x_then_y_then_z_then_moves() {
    let quarter = Angle(90_000_000);
    let pose = |x, y, z| Pose {
        at: [Nm(1), Nm(2), Nm(3)],
        rot: [x, y, z],
    };
    let p = [Nm(100), Nm(20), Nm(3)];
    let zero = Angle::ZERO;
    assert_eq!(pose(zero, zero, zero).apply(p), [Nm(101), Nm(22), Nm(6)]);
    assert_eq!(pose(quarter, zero, zero).apply(p), [Nm(101), Nm(-1), Nm(23)]);
    assert_eq!(pose(zero, quarter, zero).apply(p), [Nm(4), Nm(22), Nm(-97)]);
    assert_eq!(pose(zero, zero, quarter).apply(p), [Nm(-19), Nm(102), Nm(6)]);
    // x first: (100, -3, 20), then z: (3, 100, 20).
    assert_eq!(pose(quarter, zero, quarter).apply(p), [Nm(4), Nm(102), Nm(23)]);
    // 30° is rounded, not exact.
    let turned = pose(zero, zero, Angle(30_000_000)).apply([Nm(2_000_000), Nm(0), Nm(0)]);
    assert_eq!(turned, [Nm(1_732_052), Nm(1_000_002), Nm(3)]);
}

#[test]
fn poses_compose_and_undo() {
    let pose = |at: [i64; 3], rot: [i64; 3]| Pose {
        at: at.map(Nm),
        rot: rot.map(|d| Angle(d * 1_000_000)),
    };
    let poses = [
        pose([1_000_000, -2_000_000, 3_000_000], [90, 0, 0]),
        pose([0, 5_000_000, 0], [0, 90, 180]),
        pose([7, 8, 9], [270, 90, 90]),
        pose([-4_000_000, 0, 1], [30, 200, 77]),
        pose([0, 0, 0], [12, 270, 45]),
    ];
    let points = [[0, 0, 0], [10_000_000, 0, 0], [3_000_000, -7_000_000, 11_000_000]].map(|p| p.map(Nm));
    for a in &poses {
        for b in &poses {
            // Quarter turns are exact; other angles are rounded once per step.
            let off = if a.is_upright() && b.is_upright() { 0 } else { 3 };
            for p in points {
                let near = |q: [Nm; 3], r: [Nm; 3]| q.iter().zip(&r).all(|(q, r)| (q.0 - r.0).abs() <= off);
                let (one, two) = (a.then(b).apply(p), b.apply(a.apply(p)));
                assert!(near(one, two), "{a:?} then {b:?}: {one:?} is not {two:?}");
                let back = a.inverse().apply(a.apply(p));
                assert!(near(back, p), "{a:?} undone: {back:?} is not {p:?}");
            }
        }
    }
}
#[test]
fn placed_models_compare_by_source_and_pose() {
    let shared = Arc::new(model("so8"));
    let place = |source: &[u8], z| {
        let pose = Pose {
            at: [Nm(0), Nm(0), Nm(z)],
            ..Pose::default()
        };
        PlacedModel::new(ContentHash::of(source), Arc::clone(&shared), pose).unwrap()
    };
    assert_eq!(place(b"a", 0), place(b"a", 0));
    assert_ne!(place(b"a", 0), place(b"b", 0));
    assert_ne!(place(b"a", 0), place(b"a", 1));
    assert_eq!(place(b"a", -500_000).bounds().0[2], Nm(0));
}
