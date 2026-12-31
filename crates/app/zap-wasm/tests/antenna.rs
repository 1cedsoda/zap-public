//! The antenna of `examples/antenna`: one geometry, however and wherever its module runs.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use antenna::{Finish, StackLayer, Stackup};
use zap_base::abi::{Cbor, Curve, Decode as _, Encode as _, Fragment, Quantity};
use zap_base::num::{Bound, Nm, Point2, Rational};
use zap_base::world::ContentHash;
use zap_lang::code::{CodeErrorKind, CodeHost, CodeLimits, ModuleBytes};
use zap_wasm::{WasmHost, WasmOptions};

/// The checksum of `examples/antenna/lib/antenna.wasm`, as an `extern module` states it.
const MODULE: &str = "48e07538da5ad4da67dc3800ea3460bd9243b8a832de661bb8885136c4176a61";
/// The hash of the fragment for [`input`]: copper, keepout and the reported values.
const GEOMETRY: &str = "9f612acec953ab05eb93f1e31b95d5f8f8cd65108833e4730b402dc7d69f1e14";

fn module() -> ModuleBytes {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/antenna/lib/antenna.wasm");
    ModuleBytes::verified(fs::read(file).unwrap(), ContentHash::parse_hex(MODULE).unwrap()).unwrap()
}

fn ratio(num: i128, den: i128) -> Quantity {
    Quantity::point(Bound::Exact(Rational::new(num, den).unwrap()))
}

/// 2.45 GHz on JLC04161H-7628, along a path with a bend that is too short without turns.
fn input() -> Vec<u8> {
    let um = |n: i128| ratio(n, 10_000_000);
    let copper = |weight| StackLayer::copper { weight: um(weight) };
    let prepreg = || StackLayer::prepreg {
        name: "7628".to_owned(),
        thickness: um(2104),
        er: ratio(44, 10),
    };
    let core = StackLayer::core {
        name: "FR4".to_owned(),
        thickness: um(10650),
        er: ratio(46, 10),
    };
    let stackup = Stackup {
        layers: vec![
            copper(350),
            prepreg(),
            copper(152),
            core,
            copper(152),
            prepreg(),
            copper(350),
        ],
        finish: Finish::Enig,
        flex: false,
        build_up: 0,
    };
    let mm = |x: i64, y: i64| Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000));
    let mut path = Curve::polyline(&[mm(0, 0), mm(4, 0)], false).unwrap();
    path.segments.push(zap_base::abi::Segment::Arc {
        end: mm(10, 6),
        center: mm(4, 6),
        ccw: true,
    });
    Cbor::map([
        ("f0", Quantity::point(2_450_000_000).encode()),
        ("path", path.encode()),
        ("width", ratio(5, 10_000).encode()),
        ("pitch", ratio(15, 10_000).encode()),
        ("reach", ratio(8, 1000).encode()),
        ("stackup", stackup.encode()),
    ])
    .to_bytes()
}

fn geometry(host: &WasmHost) -> String {
    let limits = CodeLimits::default();
    let output = host.call(&module(), "MeanderAntenna", &input(), &limits).unwrap();
    ContentHash::of(&output).to_string()
}

#[test]
fn the_geometry_is_the_same_everywhere() {
    for (optimize, parallel) in [(true, true), (true, false), (false, true), (false, false)] {
        let options = WasmOptions {
            optimize,
            parallel,
            ..WasmOptions::default()
        };
        let host = WasmHost::new(options).unwrap();
        for threads in [1, 3, 16] {
            thread::scope(|scope| {
                let calls: Vec<_> = (0..threads).map(|_| scope.spawn(|| geometry(&host))).collect();
                for call in calls {
                    assert_eq!(call.join().unwrap(), GEOMETRY);
                }
            });
        }
    }
}

/// The guest code compiled for this machine, in the profile of the test, computes the bytes of the module.
#[test]
fn native_code_gives_the_same_geometry() {
    let output = antenna::call("MeanderAntenna", &input()).unwrap().unwrap();
    assert_eq!(ContentHash::of(&output).to_string(), GEOMETRY);
}

#[test]
fn the_output_decodes() {
    let host = WasmHost::new(WasmOptions::default()).unwrap();
    let limits = CodeLimits::default();
    let output = host.call(&module(), "MeanderAntenna", &input(), &limits).unwrap();
    let fragment = Fragment::decode(&Cbor::from_bytes(&output).unwrap()).unwrap();
    let f_est = Quantity::decode(&fragment.outs["f_est"])
        .unwrap()
        .value()
        .unwrap()
        .to_f64();
    assert!((f_est / 2.45e9 - 1.0).abs() < 0.02, "{f_est}");
    let facts: Vec<&str> = fragment.facts.iter().map(|f| f.fact.as_str()).collect();
    assert_eq!(facts, ["Copper", "Keepout"]);
}

#[test]
fn malformed_input_is_a_message() {
    let host = WasmHost::new(WasmOptions::default()).unwrap();
    let mut cut = input();
    cut.truncate(cut.len() / 2);
    let nested = vec![0x81; 100_000];
    for (bytes, part) in [
        (b"".as_slice(), "byte 0"),
        (&[0xa1, 0x61, 0xff, 0x00], "not UTF-8"),
        (
            &[0x9b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            "the bytes end",
        ),
        (&cut, "the bytes end"),
        (&nested, "nested too deeply"),
        (&[0xa0], "f0: expected a value"),
    ] {
        let error = host
            .call(&module(), "MeanderAntenna", bytes, &CodeLimits::default())
            .unwrap_err();
        assert!(
            matches!(error.kind(), CodeErrorKind::Failed { message } if message.contains(part)),
            "{part}: {error:?}"
        );
    }
}

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn compiled_modules_are_kept_by_module_and_configuration() {
    let dir = Dir(Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cache-{}", std::process::id())));
    let files = || {
        let mut files: Vec<PathBuf> = fs::read_dir(&dir.0).unwrap().map(|f| f.unwrap().path()).collect();
        files.sort();
        files
    };
    let host = |optimize| {
        WasmHost::new(WasmOptions {
            cache_dir: Some(dir.0.clone()),
            optimize,
            ..WasmOptions::default()
        })
        .unwrap()
    };
    assert_eq!(geometry(&host(true)), GEOMETRY);
    let first = files();
    assert_eq!(first.len(), 1);
    let compiled = fs::read(&first[0]).unwrap();

    // Another host reads the file; it does not write it again.
    let written = fs::metadata(&first[0]).unwrap().modified().unwrap();
    assert_eq!(geometry(&host(true)), GEOMETRY);
    assert_eq!(fs::metadata(&first[0]).unwrap().modified().unwrap(), written);

    assert_eq!(geometry(&host(false)), GEOMETRY);
    assert_eq!(files().len(), 2, "another configuration has a file of its own");

    // A damaged file is not run, but replaced.
    let mut damaged = compiled.clone();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 1;
    for broken in [damaged, compiled[..middle].to_vec(), Vec::new()] {
        fs::write(&first[0], broken).unwrap();
        assert_eq!(geometry(&host(true)), GEOMETRY);
        assert_eq!(fs::read(&first[0]).unwrap().len(), compiled.len());
    }
}

/// The key names the version that is linked.
#[test]
fn the_version_of_the_key_is_the_pinned_one() {
    let pinned = format!("version = \"={}\"", zap_wasm::WASMTIME_VERSION);
    assert!(include_str!("../Cargo.toml").contains(&pinned));
}
