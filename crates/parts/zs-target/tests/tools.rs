//! The exports opened by the tools themselves. A tool that is not there is skipped with a message, so these
//! run where someone has them. A command may have arguments; `{dir}` stands for the working directory:
//!
//! ```text
//! ZS_LIBREPCB_CLI="xvfb-run -a librepcb-cli"
//! ZS_KICAD_CLI="docker run --rm --network none --user 1000 -e HOME=/tmp -v {dir}:{dir} kicad/kicad:10.0 kicad-cli"
//! ```

mod common;

use common::{items, parts};
use std::path::{Path, PathBuf};
use std::process::Command;
use zs_target::kicad::{read_footprint, read_symbol};
use zs_target::library::export;
use zs_target::{Profile, target};

fn work_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(id: &str, dir: &Path) {
    let t = target(id).unwrap();
    for f in export(t.as_ref(), &items(), &Profile::default()).files {
        let path = dir.join(f.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, f.bytes).unwrap();
    }
}

/// Runs the tool, or returns `None` when it is not set up.
fn run(variable: &str, dir: &Path, args: &[&str]) -> Option<String> {
    let Ok(command) = std::env::var(variable) else {
        eprintln!("skipped: {variable} is not set");
        return None;
    };
    let command = command.replace("{dir}", dir.to_str().unwrap());
    let mut words = command.split_whitespace();
    let out = Command::new(words.next().unwrap())
        .args(words)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{args:?}: {log}");
    Some(log)
}

#[test]
fn librepcb_opens_the_library() {
    let dir = work_dir("librepcb");
    write("librepcb", &dir);
    let lib = dir.join("ZapSourcing.lplib");
    if let Some(log) = run(
        "ZS_LIBREPCB_CLI",
        &dir,
        &["open-library", "--all", lib.to_str().unwrap()],
    ) {
        assert!(log.contains("SUCCESS"), "{log}");
        assert!(!log.contains("ERROR"), "{log}");
    }
}

/// KiCad reads its own files and Eagle's; what it makes of them has the pads and pins of the parts.
fn kicad_reads(id: &str, footprints: &str, symbols: &str) {
    let dir = work_dir(&format!("kicad-{id}"));
    write(id, &dir);
    let path = |p: &str| dir.join(p).to_str().unwrap().to_owned();
    let (fp_out, sym_out) = (path("out.pretty"), path("out.kicad_sym"));
    let args = ["fp", "upgrade", "--force", "-o", &fp_out, &path(footprints)];
    if run("ZS_KICAD_CLI", &dir, &args).is_none() {
        return;
    }
    let args = ["sym", "upgrade", "--force", "-o", &sym_out, &path(symbols)];
    run("ZS_KICAD_CLI", &dir, &args);
    let library = std::fs::read_to_string(&sym_out).unwrap();
    for p in parts() {
        let own = p.footprint.unwrap();
        let file = Path::new(&fp_out).join(format!("{}.kicad_mod", own.name));
        let read = read_footprint(&std::fs::read_to_string(file).unwrap()).unwrap();
        // KiCad keeps the suffix that makes Eagle's pad names unique.
        let mut terminals: Vec<String> = read
            .terminals()
            .iter()
            .map(|t| t.split('@').next().unwrap().to_owned())
            .collect();
        terminals.dedup();
        assert_eq!(terminals, own.terminals(), "{}", own.name);
        for q in own.copper_pads().filter(|q| q.drill.is_none()) {
            let found = read
                .copper_pads()
                .filter(|r| r.number == q.number)
                .any(|r| r.at.dist(q.at) < 2e-3 && r.bounds().center().dist(q.at) < 2e-3);
            assert!(found, "{} pad {}", own.name, q.number);
        }
        let sym = read_symbol(&library, Some(&p.record.mpn)).unwrap();
        // Pins drawn at one point are one pin in some formats, and KiCad writes its pads as `A1 A12` or
        // stacks it again.
        let points = |s: &zs_ir::Symbol| {
            let mut v: Vec<(i64, i64)> = s
                .pins()
                .map(|p| (p.at.x.round() as i64, p.at.y.round() as i64))
                .collect();
            v.sort_unstable();
            v.dedup();
            v.len()
        };
        assert_eq!(points(&sym), points(&p.symbol.unwrap()), "{}", p.record.mpn);
    }
}

#[test]
fn kicad_opens_its_own_files() {
    kicad_reads("kicad", "ZapSourcing.pretty", "ZapSourcing.kicad_sym");
}

#[test]
fn kicad_imports_the_eagle_library() {
    kicad_reads("eagle", "ZapSourcing.lbr", "ZapSourcing.lbr");
}

/// Not EasyEDA itself, so the format stays experimental; it does show that somebody else reads it our way.
#[test]
fn kicad_imports_easyeda_documents() {
    let dir = work_dir("kicad-easyeda");
    write("easyeda", &dir);
    let path = |p: &str| dir.join(p).to_str().unwrap().to_owned();
    for p in parts() {
        let own = p.footprint.unwrap();
        // One with paste windows, one with slots and holes; every call starts the tool anew.
        if !own.name.starts_with("VQFN") && !own.name.starts_with("USB") {
            continue;
        }
        let out = path(&format!("{}.pretty", p.record.mpn));
        let json = path(&format!("ZapSourcing.easyeda/footprints/{}.json", own.name));
        if run(
            "ZS_KICAD_CLI",
            &dir,
            &["fp", "upgrade", "--force", "-o", &out, &json],
        )
        .is_none()
        {
            return;
        }
        let file = std::fs::read_dir(&out).unwrap().next().unwrap().unwrap().path();
        let read = read_footprint(&std::fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(read.terminals(), own.terminals());
        for q in &own.pads {
            let Some(d) = q.drill else { continue };
            let found = read
                .pads
                .iter()
                .filter_map(|r| Some((r, r.drill?)))
                .any(|(r, e)| r.at.dist(q.at) < 2e-3 && (e.diameter - d.diameter).abs() < 2e-3);
            assert!(found, "{} hole at {:?}", own.name, q.at);
        }
    }
}
