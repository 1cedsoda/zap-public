//! Every file format on the six reference parts: the round trip through our readers, the golden files, the
//! bulk export and Eagle's published DTD.

mod common;

use common::{fixture, items, part, parts};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use zs_ir::geom::Bounds;
use zs_ir::{Footprint, PadKind, PinMap, Pt, Role, Symbol, natural};
use zs_target::library::{LibraryItem, export};
use zs_target::{File, PartBundle, Profile, Target, eagle, easyeda, kicad, librepcb, svg, target};

fn text<'a>(files: &'a [File], end: &str) -> Vec<&'a str> {
    files
        .iter()
        .filter(|f| f.path.ends_with(end))
        .map(|f| std::str::from_utf8(&f.bytes).unwrap())
        .collect()
}

/// Copper extent, bore and slot of all pads of one number.
type Land = (Bounds, f64, f64);

fn lands(fp: &Footprint) -> BTreeMap<String, Land> {
    let mut m: BTreeMap<String, Land> = BTreeMap::new();
    for p in fp.copper_pads().filter(|p| p.kind != PadKind::NpThroughHole) {
        let e = m.entry(p.number.clone()).or_insert((Bounds::EMPTY, 0.0, 0.0));
        e.0 = e.0.union(p.bounds());
        e.1 += p.drill.map_or(0.0, |d| d.diameter);
        e.2 += p.drill.and_then(|d| d.slot).unwrap_or(0.0);
    }
    m
}

fn near(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 2e-3, "{what}: {a} != {b}");
}

fn same_footprint(what: &str, a: &Footprint, b: &Footprint) {
    let (la, lb) = (lands(a), lands(b));
    assert_eq!(
        la.keys().collect::<Vec<_>>(),
        lb.keys().collect::<Vec<_>>(),
        "{what}"
    );
    for (n, x) in &la {
        let (y, what) = (&lb[n], format!("{what} pad {n}"));
        near(x.0.lo.x, y.0.lo.x, &what);
        near(x.0.lo.y, y.0.lo.y, &what);
        near(x.0.hi.x, y.0.hi.x, &what);
        near(x.0.hi.y, y.0.hi.y, &what);
        near(x.1, y.1, &what);
        near(x.2, y.2, &what);
    }
    let holes = |f: &Footprint| -> Vec<(Pt, f64)> {
        f.pads
            .iter()
            .filter(|p| p.kind == PadKind::NpThroughHole)
            .map(|p| (p.at, p.drill.unwrap().diameter))
            .collect()
    };
    let (ha, hb) = (holes(a), holes(b));
    assert_eq!(ha.len(), hb.len(), "{what} holes");
    for (x, y) in ha.iter().zip(&hb) {
        near(x.0.dist(y.0), 0.0, what);
        near(x.1, y.1, what);
    }
    let paste = |f: &Footprint| {
        let pads = f
            .pads
            .iter()
            .filter(|p| p.has(Role::Paste))
            .fold(Bounds::EMPTY, |b, p| b.union(p.bounds()));
        f.graphics
            .iter()
            .filter(|d| d.layer.role == Role::Paste)
            .fold(pads, |b, d| b.union(d.graphic.bounds()))
    };
    near(paste(a).width(), paste(b).width(), what);
    near(paste(a).height(), paste(b).height(), what);
}

/// The pins are the same up to one move of the whole symbol, which some tools need for their grid.
fn same_symbol(what: &str, a: &Symbol, b: &Symbol, name: impl Fn(&str, &str) -> String) {
    let own = |n: &str| a.pins().find(|p| p.number == n).unwrap();
    let first = b.pins().next().unwrap();
    let origin = own(&first.number).at;
    for q in b.pins() {
        let what = format!("{what} pin {}", q.number);
        let p = own(&q.number);
        assert_eq!(name(&p.name, &p.number), q.name, "{what}");
        assert_eq!(p.direction, q.direction, "{what}");
        near(p.at.x - origin.x, q.at.x - first.at.x, &what);
        near(p.at.y - origin.y, q.at.y - first.at.y, &what);
    }
}

/// Every pad of the part hangs on a pin with the name its own pin has.
fn same_pads(what: &str, a: &Symbol, map: &PinMap) {
    let mut pads: Vec<&String> = map.entries.iter().flat_map(|e| &e.pads).collect();
    pads.sort_by(|a, b| natural(a, b));
    assert_eq!(pads, a.pin_numbers().iter().collect::<Vec<_>>(), "{what}");
    let name = |n: &String| &a.pins().find(|p| p.number == *n).unwrap().name;
    for e in &map.entries {
        assert!(e.pads.iter().all(|p| name(p) == name(&e.pin)), "{what}");
    }
}

#[test]
fn kicad_round_trip() {
    for p in parts() {
        let files = kicad::KicadTarget.write(&p, &Profile::default());
        let mpn = &p.record.mpn;
        let fp = kicad::read_footprint(text(&files, ".kicad_mod")[0]).unwrap();
        same_footprint(mpn, p.footprint.as_ref().unwrap(), &fp);
        let s = kicad::read_symbol(text(&files, ".kicad_sym")[0], None).unwrap();
        same_symbol(mpn, p.symbol.as_ref().unwrap(), &s, |n, _| n.into());
    }
}

#[test]
fn eagle_round_trip() {
    for p in parts() {
        let files = eagle::EagleTarget.write(&p, &Profile::default());
        let mpn = &p.record.mpn;
        let lib = eagle::read_library(text(&files, ".lbr")[0]).unwrap();
        same_footprint(mpn, p.footprint.as_ref().unwrap(), &lib.footprints[0]);
        let back = &lib.parts[0];
        same_pads(mpn, p.symbol.as_ref().unwrap(), back.pin_map.as_ref().unwrap());
        assert_eq!(back.record.mpn, *mpn);
        assert_eq!(back.record.manufacturer, p.record.manufacturer);
        same_symbol(
            mpn,
            p.symbol.as_ref().unwrap(),
            back.symbol.as_ref().unwrap(),
            |n, number| {
                if n.is_empty() { number.into() } else { n.into() }
            },
        );
    }
}

#[test]
fn librepcb_round_trip() {
    for p in parts() {
        let files = librepcb::LibrePcbTarget.write(&p, &Profile::default());
        let mpn = &p.record.mpn;
        let package = text(&files, "package.lp")[0];
        let fp = librepcb::read_package(package).unwrap();
        same_footprint(mpn, p.footprint.as_ref().unwrap(), &fp);
        let (s, map) = librepcb::read_device(
            text(&files, "device.lp")[0],
            text(&files, "component.lp")[0],
            &text(&files, "symbol.lp"),
            package,
        )
        .unwrap();
        let own = p.symbol.as_ref().unwrap();
        same_symbol(mpn, own, &s, |n, number| {
            // `VBUS` keeps its name when all its pins were drawn at one point.
            let mut at: Vec<Pt> = own.pins().filter(|p| p.name == n).map(|p| p.at).collect();
            at.dedup();
            let many = at.len() > 1;
            let clean = n.replace("~{", "!").replace('}', "");
            match (n, many) {
                ("", _) => number.into(),
                (_, true) => format!("{clean}_{number}"),
                _ => clean,
            }
        });
        same_pads(mpn, own, &map);
    }
}

#[test]
fn easyeda_round_trip() {
    for p in parts() {
        let files = easyeda::EasyEdaTarget.write(&p, &Profile::default());
        let mpn = &p.record.mpn;
        let read = |dir: &str| {
            let f = files.iter().find(|f| f.path.contains(dir)).unwrap();
            std::str::from_utf8(&f.bytes).unwrap()
        };
        let fp = easyeda::read_footprint(read("/footprints/")).unwrap();
        same_footprint(mpn, p.footprint.as_ref().unwrap(), &fp);
        let s = easyeda::read_symbol(read("/symbols/")).unwrap();
        same_symbol(mpn, p.symbol.as_ref().unwrap(), &s, |n, number| {
            if n.is_empty() {
                number.into()
            } else {
                n.replace("~{", "/").replace('}', "")
            }
        });
    }
}

fn golden(dir: &str, files: &[(String, Vec<u8>)]) {
    let root: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests/golden", dir].iter().collect();
    if std::env::var_os("ZS_UPDATE_GOLDEN").is_some() {
        let _ = std::fs::remove_dir_all(&root);
        for (path, bytes) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        return;
    }
    fn list(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                list(&e.path(), out);
            } else {
                out.push(e.path());
            }
        }
    }
    let mut known = Vec::new();
    list(&root, &mut known);
    let mut problems = Vec::new();
    for (path, bytes) in files {
        let path = root.join(path);
        match std::fs::read(&path) {
            Ok(b) if b == *bytes => {}
            Ok(_) => problems.push(format!("{} differs", path.display())),
            Err(_) => problems.push(format!("{} is new", path.display())),
        }
        known.retain(|k| *k != path);
    }
    problems.extend(known.iter().map(|k| format!("{} is gone", k.display())));
    assert!(
        problems.is_empty(),
        "golden files, see tests/golden/README.md:\n{}",
        problems.join("\n")
    );
}

#[test]
fn golden_files() {
    for id in ["kicad", "eagle", "librepcb", "easyeda"] {
        let t = target(id).unwrap();
        let e = export(t.as_ref(), &items(), &Profile::default());
        assert!(e.refused.is_empty());
        let mut files: Vec<_> = e.files.into_iter().map(|f| (f.path, f.bytes)).collect();
        let losses = serde_json::to_vec_pretty(&e.parts).unwrap();
        files.push(("losses.json".into(), losses));
        golden(id, &files);
    }
}

#[test]
fn golden_previews() {
    let mut files = Vec::new();
    for p in parts() {
        let (s, f) = (p.symbol.unwrap(), p.footprint.unwrap());
        for (kind, preview) in [("thumb", svg::Preview::THUMB), ("full", svg::Preview::FULL)] {
            let mut add = |what: &str, text: String| {
                roxmltree::Document::parse(&text).unwrap();
                files.push((format!("{}.{what}.{kind}.svg", p.record.mpn), text.into_bytes()));
            };
            add("symbol", svg::symbol(&s, 0, preview));
            add("footprint", svg::footprint(&f, preview));
        }
    }
    golden("svg", &files);
}

#[test]
fn eagle_library_is_valid_against_the_dtd() {
    let e = export(&eagle::EagleTarget, &items(), &Profile::default());
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let lbr = dir.join("dtd.lbr");
    std::fs::write(&lbr, text(&e.files, ".lbr")[0]).unwrap();
    std::fs::write(dir.join("eagle.dtd"), fixture("eagle.dtd")).unwrap();
    let run = std::process::Command::new("xmllint")
        .args(["--noout", "--nonet", "--valid"])
        .arg(&lbr)
        .output();
    match run {
        Ok(o) => assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)),
        Err(e) => eprintln!("not checked against the DTD: xmllint: {e}"),
    }
}

fn paths(items: &[LibraryItem], t: &dyn Target) -> Vec<(String, Vec<u8>)> {
    export(t, items, &Profile::default())
        .files
        .into_iter()
        .map(|f| (f.path, f.bytes))
        .collect()
}

#[test]
fn an_export_does_not_depend_on_the_order_of_the_list() {
    let mut turned = items();
    turned.reverse();
    turned.push(turned[2].clone());
    for t in zs_target::targets() {
        assert_eq!(
            paths(&items(), t.as_ref()),
            paths(&turned, t.as_ref()),
            "{}",
            t.id()
        );
    }
}

fn item(part: PartBundle) -> LibraryItem {
    LibraryItem {
        part,
        notices: vec![],
    }
}

#[test]
fn shared_footprints_are_written_once_and_clashing_names_qualified() {
    let a = part("NE555DR");
    let mut same_land = a.clone();
    same_land.record.mpn = "LM555CMX".into();
    let mut same_mpn = a.clone();
    same_mpn.record.manufacturer = "Other Maker".into();
    let mut other_land = part("SS14");
    other_land.footprint.as_mut().unwrap().name = a.footprint.as_ref().unwrap().name.clone();
    let list = [a, same_land, same_mpn, other_land].map(item);
    let e = export(&kicad::KicadTarget, &list, &Profile::default());
    let names: Vec<&str> = e.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "LM555CMX",
            "NE555DR_Other_Maker",
            "NE555DR_Texas_Instruments",
            "SS14"
        ]
    );
    assert_eq!(text(&e.files, ".kicad_mod").len(), 2);
    assert_eq!(e.parts[0].footprint, e.parts[1].footprint);
    assert_ne!(e.parts[0].footprint, e.parts[3].footprint);
    let sym = text(&e.files, ".kicad_sym")[0];
    for p in &e.parts {
        assert!(kicad::read_symbol(sym, Some(&p.name)).is_ok());
    }
    let notices = text(&e.files, "NOTICES.txt")[0];
    assert!(notices.contains("SS14: licence share-alike"), "{notices}");
}

#[test]
fn a_forbidden_loss_keeps_out_one_part_only() {
    let profile = Profile {
        forbid: vec!["slot".into()],
        ..Default::default()
    };
    let e = export(&eagle::EagleTarget, &items(), &profile);
    assert_eq!(e.parts.len(), 5);
    assert_eq!(e.refused.len(), 1);
    assert_eq!(e.refused[0].mpn, "TYPE-C-31-M-12");
    assert_eq!(e.refused[0].refusal.losses[0].code, "slot");
}

#[test]
fn only_a_tool_or_a_schema_lifts_experimental() {
    let state: BTreeMap<String, bool> = zs_target::targets()
        .iter()
        .map(|t| t.descriptor())
        .map(|d| (d.id, d.experimental))
        .collect();
    assert!(state["easyeda"]);
    assert!(!state["eagle"] && !state["kicad"] && !state["librepcb"] && !state["web"]);
}
