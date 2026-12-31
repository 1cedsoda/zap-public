// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::type_complexity,
    clippy::print_stdout
)]
//! `zap import kicad` end to end on three open-source KiCad projects
//! (`crates/io/zap-io/tests/fixtures/projects`, licenses in its README): import, `zap check`
//! without errors, `zap export --fab`, and the copper of the exported Gerbers against the reference:
//! every pad (count, center, net membership) as the KiCad board file places it, every straight track
//! segment within 1 nm, and the pad flashes of KiCad's own Gerbers where the project ships them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use zap::cli::{Env, run};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../io/zap-io/tests/fixtures/projects")
}

fn zap(args: &[&str], cwd: &Path) -> (u8, String, String) {
    let env = Env {
        cwd: cwd.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut all = vec!["zap"];
    all.extend_from_slice(args);
    let code = run(all, &env, &mut out, &mut err);
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

/// What a copper Gerber says: pad flashes by (reference, pad) with their position and net, and the
/// straight strokes outside regions as (from, to, width), endpoints ordered.
#[derive(Default, Debug)]
struct Copper {
    /// `L1` (top) or the last layer.
    top: bool,
    pads: BTreeMap<(String, String), Vec<((i64, i64), String)>>,
    strokes: Vec<((i64, i64), (i64, i64), i64)>,
    /// Every flash (pads and vias), with or without attributes.
    flashes: Vec<(i64, i64)>,
}

/// A small Gerber X2 reader: format, apertures (the first modifier of a circle is its diameter), object
/// attributes, D01/D02/D03 and regions. Coordinates in nanometers.
fn read_gerber(text: &str) -> Copper {
    let mut c = Copper::default();
    let mut decimals = 6u32;
    let mut inch = false;
    let mut apertures: BTreeMap<u32, i64> = BTreeMap::new();
    let mut current = 0u32;
    let mut at = (0i64, 0i64);
    let mut region = false;
    let mut pin: Option<(String, String)> = None;
    let mut net = String::new();
    // `%FSLAX46Y46*%` in millimeters: six decimals, so one unit is a nanometer.
    let unit = |v: i64, decimals: u32, inch: bool| -> i64 {
        if inch {
            v * 25_400_000 / 10i64.pow(decimals)
        } else {
            v * 10i64.pow(6u32.saturating_sub(decimals))
        }
    };
    for raw in text.split(['\n', '\r']) {
        let raw = raw.trim();
        // KiCad's X1-compatible mode writes the attributes as comments: `G04 #@! TO.P,R1,1*`.
        let attr;
        let line = match raw.strip_prefix("G04 #@! ") {
            Some(rest) => {
                attr = format!("%{rest}%");
                attr.as_str()
            }
            None => raw,
        };
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("%FSLA") {
            decimals = rest.chars().nth(2).and_then(|d| d.to_digit(10)).unwrap_or(6);
            continue;
        }
        if line.starts_with("%MOIN") {
            inch = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("%TF.FileFunction,Copper,") {
            c.top = rest.starts_with("L1,");
            continue;
        }
        if let Some(rest) = line.strip_prefix("%ADD") {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let after = &rest[digits.len()..];
            if let Some(d) = after.strip_prefix("C,") {
                let d: String = d
                    .chars()
                    .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
                    .collect();
                let mm: f64 = d.parse().unwrap_or(0.0);
                let factor = if inch { 25_400_000.0 } else { 1_000_000.0 };
                apertures.insert(digits.parse().unwrap(), (mm * factor).round() as i64);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("%TO.P,") {
            let rest = rest.trim_end_matches("*%");
            let mut parts = rest.split(',');
            pin = Some((
                parts.next().unwrap_or("").to_owned(),
                parts.next().unwrap_or("").to_owned(),
            ));
            continue;
        }
        if let Some(rest) = line.strip_prefix("%TO.N,") {
            net = rest.trim_end_matches("*%").to_owned();
            continue;
        }
        if line == "%TD*%" {
            pin = None;
            net.clear();
            continue;
        }
        if line == "%TD.P*%" {
            pin = None;
            continue;
        }
        if line == "%TD.N*%" {
            net.clear();
            continue;
        }
        if line.starts_with('%') {
            continue;
        }
        if line.starts_with("G36") {
            region = true;
            continue;
        }
        if line.starts_with("G37") {
            region = false;
            continue;
        }
        let body = line.trim_end_matches('*');
        let body = body.strip_prefix("G01").unwrap_or(body);
        if let Some(d) = body.strip_prefix('D')
            && let Ok(n) = d.parse::<u32>()
            && n >= 10
        {
            current = n;
            continue;
        }
        if !(body.starts_with('X') || body.starts_with('Y')) {
            continue;
        }
        let mut next = at;
        let mut op = "";
        let mut rest = body;
        while !rest.is_empty() {
            let key = &rest[..1];
            let len = rest[1..]
                .find(|ch: char| ch.is_ascii_alphabetic())
                .map_or(rest.len(), |i| i + 1);
            let value = &rest[1..len];
            match key {
                "X" => next.0 = unit(value.parse().unwrap(), decimals, inch),
                "Y" => next.1 = unit(value.parse().unwrap(), decimals, inch),
                "D" => op = value,
                _ => {}
            }
            rest = &rest[len..];
        }
        match op {
            "01" | "1" if !region => {
                let (a, b) = if at <= next { (at, next) } else { (next, at) };
                if a != b {
                    c.strokes
                        .push((a, b, apertures.get(&current).copied().unwrap_or(0)));
                }
            }
            "03" | "3" if !region => {
                c.flashes.push(next);
                if let Some(p) = &pin {
                    c.pads.entry(p.clone()).or_default().push((next, net.clone()));
                }
            }
            _ => {}
        }
        at = next;
    }
    c
}

/// The copper Gerbers of a folder, top first.
fn copper_layers(dir: &Path) -> Vec<Copper> {
    let mut layers: Vec<Copper> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter_map(|p| {
            let text = fs::read_to_string(&p).ok()?;
            text.contains("TF.FileFunction,Copper")
                .then(|| read_gerber(&text))
        })
        .collect();
    layers.sort_by_key(|c| !c.top);
    layers
}

/// The reference copper from the KiCad board: pad centers (Gerber frame: +y up) by layer with their
/// nets, and the straight track segments by layer.
struct Reference {
    pads: [BTreeMap<(String, String), Vec<(i64, i64)>>; 2],
    nets: BTreeMap<(String, String), String>,
    segments: [Vec<((i64, i64), (i64, i64), i64)>; 2],
    /// Pads with copper only on the far side of their footprint (a card edge's back fingers): far-side pads
    /// in Zap too (`PadKind::SmdFar`), on the layer KiCad has them on.
    back: BTreeSet<(String, String)>,
    /// Unplated holes: KiCad flashes their copper ring when the pad is larger than the hole; Zap's hole has
    /// none (`footprint.npth_copper`).
    npth: BTreeSet<(String, String)>,
}

fn reference(board: &zap_io::kicad::Board) -> Reference {
    use zap_io::kicad::pcb::PadType;
    let mut r = Reference {
        pads: [BTreeMap::new(), BTreeMap::new()],
        nets: BTreeMap::new(),
        segments: [Vec::new(), Vec::new()],
        back: BTreeSet::new(),
        npth: BTreeSet::new(),
    };
    for fp in &board.footprints {
        for pad in &fp.pads {
            let c = fp.pad_center(pad);
            let layers: &[usize] = match pad.kind {
                PadType::ThruHole => &[0, 1],
                PadType::NpThruHole => &[],
                // A surface pad is on the copper layer the board lists for it (a back finger of a top
                // part on the bottom).
                _ if pad.layers.iter().any(|l| l == "B.Cu") => &[1],
                _ => &[0],
            };
            if pad.kind == PadType::NpThruHole {
                r.npth.insert((fp.reference.clone(), pad.number.clone()));
            }
            let near = if fp.bottom { "B.Cu" } else { "F.Cu" };
            if matches!(pad.kind, PadType::Smd | PadType::Connect)
                && !pad.layers.iter().any(|l| l == near || l == "*.Cu")
            {
                r.back.insert((fp.reference.clone(), pad.number.clone()));
            }
            for l in layers {
                r.pads[*l]
                    .entry((fp.reference.clone(), pad.number.clone()))
                    .or_default()
                    .push((c.x, -c.y));
            }
            if let Some(net) = pad
                .net
                .as_ref()
                .filter(|n| !n.starts_with("unconnected-") && !pad.number.is_empty())
            {
                r.nets
                    .insert((fp.reference.clone(), pad.number.clone()), net.clone());
            }
        }
    }
    for t in &board.tracks {
        let l = match t.layer.as_str() {
            "F.Cu" => 0,
            "B.Cu" => 1,
            _ => continue,
        };
        if t.mid.is_some() || t.start == t.end {
            continue;
        }
        let (a, b) = ((t.start.x, -t.start.y), (t.end.x, -t.end.y));
        r.segments[l].push(if a <= b {
            (a, b, t.width.0)
        } else {
            (b, a, t.width.0)
        });
    }
    r
}

fn close(a: (i64, i64), b: (i64, i64), tol: i64) -> bool {
    (a.0 - b.0).abs() <= tol && (a.1 - b.1).abs() <= tol
}

/// Imports `project`, checks and exports it, and compares its copper; returns a summary line.
fn round_trip(project: &str, file: &str) -> String {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("zap-kicad")
        .join(project);
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).unwrap();
    let source = fixtures().join(project).join(file);
    let out = scratch.join("project");
    let (code, _, err) = zap(
        &[
            "import",
            "kicad",
            source.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
        &scratch,
    );
    assert_eq!(code, 0, "import: {err}");

    let (code, stdout, err) = zap(&["check", out.to_str().unwrap()], &scratch);
    assert_eq!(code, 0, "check of {project}:\n{stdout}\n{err}");

    // The netlist written back as KiCad's `.net`: the same partition of pins as the board's pad nets.
    let net_file = scratch.join("netlist.net");
    let (code, stdout, err) = zap(
        &[
            "build",
            out.to_str().unwrap(),
            "--format",
            "kicad",
            "--netlist",
            net_file.to_str().unwrap(),
        ],
        &scratch,
    );
    assert_eq!(code, 0, "build of {project}:\n{stdout}\n{err}");
    let exported = zap_io::kicad::netlist::parse(&fs::read_to_string(&net_file).unwrap()).unwrap();
    let fab = scratch.join("fab");
    let kicad_out = scratch.join("exported.kicad_pcb");
    let (code, stdout, err) = zap(
        &[
            // Somebody else's board, by the rules of its own fab.
            "export",
            "--with-errors",
            out.to_str().unwrap(),
            "--fab",
            fab.to_str().unwrap(),
            "--kicad",
            kicad_out.to_str().unwrap(),
        ],
        &scratch,
    );
    assert_eq!(code, 0, "export of {project}:\n{stdout}\n{err}");

    let board_text = fs::read_to_string(source.with_extension("kicad_pcb")).unwrap();
    let board = zap_io::kicad::read_board(&board_text).unwrap();
    let r = reference(&board);
    let ours = copper_layers(&fab);
    assert_eq!(ours.len(), 2, "two copper layers");

    let mut nets: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut worst = 0i64;
    for (l, layer) in ours.iter().enumerate() {
        // Pads: the same set of (reference, pad) with the same centers.
        let expected: BTreeSet<&(String, String)> = r.pads[l].keys().collect();
        let got: BTreeSet<&(String, String)> = layer.pads.keys().collect();
        let extra: Vec<_> = got.difference(&expected).collect();
        let missing: Vec<_> = expected.difference(&got).collect();
        assert!(
            extra.is_empty() && missing.is_empty(),
            "{project} layer {l}: extra pads {extra:?}, missing {missing:?}"
        );
        for (key, centers) in &r.pads[l] {
            let mut want = centers.clone();
            want.sort();
            let mut have: Vec<(i64, i64)> = layer.pads[key].iter().map(|(p, _)| *p).collect();
            have.sort();
            assert_eq!(have.len(), want.len(), "{project}: {key:?} pad count");
            for (h, w) in have.iter().zip(&want) {
                worst = worst.max((h.0 - w.0).abs()).max((h.1 - w.1).abs());
                assert!(close(*h, *w, 1), "{project}: {key:?} at {h:?}, KiCad {w:?}");
            }
            for (_, net) in &layer.pads[key] {
                if !net.is_empty() && net != "N/C" && !key.1.is_empty() {
                    nets.insert(key.clone(), net.clone());
                }
            }
        }
        // Track segments: every KiCad segment is a stroke of ours, within 1 nm.
        let mut strokes = layer.strokes.clone();
        for seg in &r.segments[l] {
            let found = strokes
                .iter()
                .position(|s| close(s.0, seg.0, 1) && close(s.1, seg.1, 1) && (s.2 - seg.2).abs() <= 1);
            match found {
                Some(i) => {
                    strokes.swap_remove(i);
                }
                None => panic!("{project}: segment {seg:?} on layer {l} is missing"),
            }
        }
    }
    let disagree = zap_io::kicad::netlist::compare(&exported, &r.nets);
    assert!(
        disagree.is_empty(),
        "{project}: netlist pins on other nets: {disagree:?}"
    );
    let shared = exported.keys().filter(|k| r.nets.contains_key(*k)).count();
    assert!(
        shared * 10 >= r.nets.len() * 9,
        "{project}: the netlist names {shared} of {} board pads",
        r.nets.len()
    );
    // Net membership: the same partition of pads as the KiCad board.
    let disagree = zap_io::kicad::netlist::compare(&nets, &r.nets);
    assert!(disagree.is_empty(), "{project}: pads on other nets: {disagree:?}");

    // The board written back as a `.kicad_pcb`: every pad where KiCad had it, on the same nets.
    let exported_board = zap_io::kicad::read_board(&fs::read_to_string(&kicad_out).unwrap()).unwrap();
    let mut centers: BTreeMap<(String, String), Vec<(i64, i64)>> = BTreeMap::new();
    let mut exported_nets = BTreeMap::new();
    for fp in &exported_board.footprints {
        for pad in &fp.pads {
            let c = fp.pad_center(pad);
            centers
                .entry((fp.reference.clone(), pad.number.clone()))
                .or_default()
                .push((c.x, c.y));
            if let Some(net) = pad.net.as_ref().filter(|_| !pad.number.is_empty()) {
                exported_nets.insert((fp.reference.clone(), pad.number.clone()), net.clone());
            }
        }
    }
    for fp in &board.footprints {
        for pad in &fp.pads {
            let c = fp.pad_center(pad);
            let key = (fp.reference.clone(), pad.number.clone());
            let found = centers
                .get(&key)
                .is_some_and(|v| v.iter().any(|q| close(*q, (c.x, c.y), 1)));
            assert!(found, "{project}: exported {key:?} is not at {c:?}");
        }
    }
    let disagree = zap_io::kicad::netlist::compare(&exported_nets, &r.nets);
    assert!(
        disagree.is_empty(),
        "{project}: exported pads on other nets: {disagree:?}"
    );
    assert!(exported_board.tracks.len() >= r.segments[0].len() + r.segments[1].len());
    // KiCad's own Gerbers, where the project ships them: the same pad flashes.
    let mut kicad_pads = 0;
    let mut back_seen = 0;
    let gerbers = fixtures().join(project).join("gerbers");
    if gerbers.is_dir() {
        let theirs = copper_layers(&gerbers);
        let vias: BTreeSet<(i64, i64)> = board.vias.iter().map(|v| (v.at.x, -v.at.y)).collect();
        for (l, layer) in theirs.iter().enumerate() {
            // Without netlist attributes (KiCad's default off): every pad flash of theirs at a flash of ours.
            if layer.pads.is_empty() {
                for p in &layer.flashes {
                    if vias.contains(p) {
                        continue;
                    }
                    assert!(
                        ours[l].flashes.iter().any(|q| close(*p, *q, 1)),
                        "{project}: KiCad flash at {p:?} on layer {l}"
                    );
                    kicad_pads += 1;
                }
            }
            for (key, flashes) in &layer.pads {
                if r.npth.contains(key) {
                    back_seen += 1;
                    continue;
                }
                let Some(mine) = ours[l].pads.get(key) else {
                    panic!("{project}: KiCad flashes {key:?}, we do not")
                };
                for (p, _) in flashes {
                    assert!(
                        mine.iter().any(|(q, _)| close(*p, *q, 1)),
                        "{project}: {key:?} KiCad at {p:?}, ours {mine:?}"
                    );
                    kicad_pads += 1;
                }
            }
        }
    }
    format!(
        "{project}: {} pads, {} segments, {} KiCad Gerber flashes matched ({} back pads on the far side; {} KiCad flashes of unplated rings skipped), worst pad offset {worst} nm",
        r.pads[0].len() + r.pads[1].len(),
        r.segments[0].len() + r.segments[1].len(),
        kicad_pads,
        r.back.len(),
        back_seen
    )
}

#[test]
fn midi4mister_round_trips() {
    println!("{}", round_trip("midi4mister", "MIDI_4_MiSTer.kicad_pro"));
}

#[test]
fn scart_round_trips() {
    println!("{}", round_trip("scart", "scart_12v_mega2.kicad_pro"));
}

#[test]
fn stm32_round_trips() {
    println!("{}", round_trip("stm32", "stm32_board.kicad_pro"));
}
