use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use zap_base::num::Nm;
use zap_geom::cad::{CadError, CadKernel, EngineId, Model, ModelPart, SCHEMA, Tessellation};

use crate::cad::cache::Cached;

const FILE: &[u8] = b"ISO-10303-21;\nEND-ISO-10303-21;\n";
const OTHER: &[u8] = b"ISO-10303-21;\n/* 2 */\nEND-ISO-10303-21;\n";

/// Counts its runs.
struct Counting {
    version: &'static str,
    runs: AtomicU32,
}

impl Counting {
    fn new(version: &'static str) -> Counting {
        Counting {
            version,
            runs: AtomicU32::new(0),
        }
    }

    fn runs(&self) -> u32 {
        self.runs.load(Ordering::Relaxed)
    }
}

impl CadKernel for &Counting {
    fn engine(&self) -> Result<EngineId, CadError> {
        Ok(EngineId {
            name: "counting".to_owned(),
            version: self.version.to_owned(),
            adapter: 1,
        })
    }

    fn import(&self, _: &[u8], _: &Tessellation, _: Duration) -> Result<Model, CadError> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        Ok(Model {
            schema: SCHEMA,
            engine: self.engine()?,
            units: Vec::new(),
            parts: vec![ModelPart {
                name: "Gehäuse".to_owned(),
                color: Some([1, 2, 3, 255]),
                positions: vec![[Nm(0); 3], [Nm(1), Nm(0), Nm(0)], [Nm(0), Nm(1), Nm(0)]],
                indices: vec![0, 1, 2],
            }],
            planes: Vec::new(),
            notes: Vec::new(),
        })
    }
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zap-cad-cache-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn import(engine: &Counting, dir: &std::path::Path, file: &[u8]) -> Model {
    // A new instance each time, as another process would be.
    Cached::new(engine, dir)
        .with_limit(2)
        .import(file, &Tessellation::default(), Duration::ZERO)
        .unwrap()
}

#[test]
fn a_file_is_imported_once_per_content_and_engine() {
    let dir = dir("once");
    let old = Counting::new("1");
    let first = import(&old, &dir, FILE);
    assert_eq!(import(&old, &dir, FILE), first);
    assert_eq!(old.runs(), 1);
    import(&old, &dir, OTHER);
    assert_eq!(old.runs(), 2);

    let new = Counting::new("2");
    assert_eq!(import(&new, &dir, FILE).engine.version, "2");
    assert_eq!(new.runs(), 1);
    // The limit holds: the oldest of the three is gone.
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_model_is_imported_again() {
    let dir = dir("damaged");
    let engine = Counting::new("1");
    let first = import(&engine, &dir, FILE);
    for entry in fs::read_dir(&dir).unwrap() {
        fs::write(entry.unwrap().path(), "{\"schema\": 1, ").unwrap();
    }
    assert_eq!(import(&engine, &dir, FILE), first);
    assert_eq!(engine.runs(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn what_is_no_step_file_does_not_reach_the_engine() {
    let dir = dir("invalid");
    let engine = Counting::new("1");
    let error = Cached::new(&engine, &dir)
        .import(b"solid cube", &Tessellation::default(), Duration::ZERO)
        .unwrap_err();
    assert_eq!((error.code(), engine.runs()), ("cad.invalid", 0));
}
