// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The writer on a small assembly: determinism, references, and the independent reader
//! (`tools/step_check.py`, Open CASCADE through uv) on the written file, against the volumes and the
//! bounding box the geometry has by construction. The reader test is skipped without `uv` on PATH.

use std::path::Path;
use std::process::Command;

use zap_io::step::brep;
use zap_io::step::brep::Profile;
use zap_io::step::{Assembly, Body, Color, Occurrence, Options, Pose, Product, Schema, write};

fn n(mm: i64) -> i64 {
    mm * 1_000_000
}

/// A 20 x 10 x 1.6 mm board with a round and a square hole, a 2 x 1 x 0.5 mm box on top at (10, 5) turned
/// a quarter turn, and the same box on the bottom at (3, 2).
fn sample() -> Assembly {
    let outer = [[0, 0, 0], [n(20), 0, 0], [n(20), n(10), 0], [0, n(10), 0]];
    let hole = Profile::Polygon(vec![
        [n(14), n(4), 0],
        [n(16), n(4), 0],
        [n(16), n(6), 0],
        [n(14), n(6), 0],
    ]);
    let round = |a, b, radius| Profile::Round { a, b, radius };
    let holes = [
        hole,
        round([n(5), n(5), 0], [n(5), n(5), 0], n(1)),
        round([n(9), n(8), 0], [n(12), n(8), 0], 500_000),
        // In a direction in which the corners have to be rounded.
        round([n(8), n(2), 0], [n(8) + 1_234_567, n(3) + 1, 0], 300_000),
    ];
    let slab = brep::extrude(&Profile::Polygon(outer.to_vec()), &holes, [0, 0, 1_600_000]).unwrap();
    // A can that stands and one that lies along y.
    let can = brep::extrude(&round([0; 3], [0; 3], n(2)), &[], [0, 0, n(5)]).unwrap();
    let lying = brep::extrude(&round([n(3), 0, n(1)], [n(3), 0, n(1)], n(1)), &[], [0, -n(4), 0]).unwrap();
    let part = brep::extrude(
        &Profile::Polygon(vec![
            [-n(1), -500_000, 0],
            [n(1), -500_000, 0],
            [n(1), 500_000, 0],
            [-n(1), 500_000, 0],
        ]),
        &[],
        [0, 0, 500_000],
    )
    .unwrap();
    Assembly {
        name: "sample".to_owned(),
        products: vec![
            Product {
                name: "sample-pcb".to_owned(),
                parts: Vec::new(),
                bodies: vec![Body::solid(
                    "board".to_owned(),
                    slab,
                    Color { r: 24, g: 87, b: 40 },
                )],
            },
            Product {
                name: "BOX-1".to_owned(),
                parts: Vec::new(),
                bodies: vec![Body::solid(
                    "BOX-1-1".to_owned(),
                    part,
                    Color { r: 40, g: 40, b: 40 },
                )],
            },
            Product {
                name: "CAN".to_owned(),
                parts: Vec::new(),
                bodies: [("can", can), ("lying", lying)]
                    .map(|(name, solid)| {
                        Body::solid(
                            name.to_owned(),
                            solid,
                            Color {
                                r: 200,
                                g: 200,
                                b: 205,
                            },
                        )
                    })
                    .into(),
            },
        ],
        occurrences: vec![
            Occurrence {
                name: "PCB".to_owned(),
                product: 0,
                pose: Pose::IDENTITY,
            },
            Occurrence {
                name: "U1".to_owned(),
                product: 1,
                pose: Pose {
                    origin: [n(10), n(5), 1_600_000],
                    z: [0, 0, 1],
                    x: [0, 1, 0],
                },
            },
            Occurrence {
                name: "U2".to_owned(),
                product: 1,
                pose: Pose {
                    origin: [n(3), n(2), 0],
                    z: [0, 0, -1],
                    x: [-1, 0, 0],
                },
            },
            Occurrence {
                name: "C1".to_owned(),
                product: 2,
                pose: Pose {
                    origin: [n(15), n(8), 1_600_000],
                    z: [0, 0, 1],
                    x: [1, 0, 0],
                },
            },
        ],
    }
}

#[test]
fn the_same_assembly_gives_the_same_text() {
    let a = write(&sample(), &Options::default());
    let b = write(&sample(), &Options::default());
    assert_eq!(a, b);
    assert!(a.starts_with("ISO-10303-21;\nHEADER;\n"));
    assert!(a.contains("FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));"));
    assert!(a.ends_with("ENDSEC;\nEND-ISO-10303-21;\n"));
    assert!(a.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','U1',''"));
    assert!(a.contains("CYLINDRICAL_SURFACE('',"));
    assert!(a.contains("COLOUR_RGB('',0.094118,0.341176,0.156863)"));
    let ap242 = write(
        &sample(),
        &Options {
            schema: Schema::Ap242,
            ..Options::default()
        },
    );
    assert!(ap242.contains("AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF"));
}

#[test]
fn every_reference_names_an_entity() {
    let text = write(&sample(), &Options::default());
    let count = text.lines().filter(|l| l.starts_with('#')).count();
    for (k, line) in text.lines().filter(|l| l.starts_with('#')).enumerate() {
        assert!(line.starts_with(&format!("#{}=", k + 1)), "{line}");
        for r in line.split('#').skip(2) {
            let id: usize = r
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap();
            assert!(id >= 1 && id <= count, "{line}");
        }
    }
}

/// Runs `tools/step_check.py` on `file`; `None` without `uv`.
pub fn read(file: &Path) -> Option<serde_json::Value> {
    let uv = Command::new("uv").arg("--version").output();
    if !uv.is_ok_and(|o| o.status.success()) {
        return None;
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let tmp = file.with_extension("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let run = Command::new("uv")
        .args(["run", "--script"])
        .arg(repo.join("tools/step_check.py"))
        .arg(file)
        .env("TMPDIR", &tmp)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    Some(serde_json::from_str(&stdout).unwrap())
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn open_cascade_reads_the_solids_their_volumes_and_the_placements() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zap-io-step-reader");
    std::fs::create_dir_all(&dir).unwrap();
    for schema in [Schema::Ap214, Schema::Ap242] {
        let file = dir.join(format!("sample-{schema:?}.step"));
        let options = Options {
            schema,
            ..Options::default()
        };
        std::fs::write(&file, write(&sample(), &options)).unwrap();
        let Some(report) = read(&file) else {
            return;
        };
        assert_eq!(report["status"], "ok", "{report}");
        let solids = report["solids"].as_array().unwrap();
        assert_eq!(solids.len(), 4, "{report}");
        assert!(solids.iter().all(|s| s["valid"] == true), "{report}");
        // The board: 20 x 10 x 1.6 minus a 1 mm radius hole, a 2 x 2 mm cutout and two slots.
        let pi = std::f64::consts::PI;
        let long = 1.234_567_f64.hypot(1.000_001);
        let slots = 3.0 + 0.25 * pi + 0.6 * long + 0.09 * pi;
        let board = 1.6 * (200.0 - 4.0 - pi - slots);
        let volumes: Vec<f64> = solids.iter().map(|s| s["volume"].as_f64().unwrap()).collect();
        assert!(close(volumes[0], board, 1e-6), "{volumes:?}");
        assert!(close(volumes[1], 1.0, 1e-9), "{volumes:?}");
        assert!(close(volumes[2], 20.0 * pi, 1e-6), "{volumes:?}");
        assert!(close(volumes[3], 4.0 * pi, 1e-6), "{volumes:?}");
        assert!(
            close(report["volume"].as_f64().unwrap(), board + 2.0 + 24.0 * pi, 1e-6),
            "{report}"
        );
        assert_eq!(solids[0]["product"], "sample-pcb");
        assert_eq!(solids[1]["product"], "BOX-1");
        assert_eq!(solids[0]["color"], serde_json::json!([0.094, 0.341, 0.157]));
        // U1 turned a quarter turn on top, U2 under the board.
        let bbox: Vec<f64> = report["bbox"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        let expected = [0.0, 0.0, -0.5, 20.0, 10.0, 6.6];
        for (got, want) in bbox.iter().zip(expected) {
            assert!(close(*got, want, 1e-6), "{bbox:?}");
        }
        let occurrences = report["occurrences"].as_array().unwrap();
        let names: Vec<&str> = occurrences.iter().map(|o| o["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["PCB", "U1", "U2", "C1"]);
        assert_eq!(occurrences[1]["at"], serde_json::json!([10.0, 5.0, 1.6]));
        assert_eq!(occurrences[2]["at"], serde_json::json!([3.0, 2.0, 0.0]));
    }
}
