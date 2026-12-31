use std::collections::BTreeMap;

use super::kicad::{Index, KicadLibrary, Tree};
use super::*;
use zap_solvers::library::{Kind, LibrarySource};

/// The libraries that `altium::library::tests` of zap-io makes.
#[derive(Debug)]
struct Altium;

impl Tree for Altium {
    fn paths(&self) -> Vec<String> {
        ["a/part.SCHLIB", "a/part.PcbLib", "a/empty.PcbLib"]
            .map(str::to_owned)
            .into()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        Ok(match path {
            "a/part.SCHLIB" => {
                include_bytes!("../../../../io/zap-io/tests/fixtures/altium/part.SchLib").to_vec()
            }
            "a/part.PcbLib" => {
                include_bytes!("../../../../io/zap-io/tests/fixtures/altium/part.PcbLib").to_vec()
            }
            _ => Vec::new(),
        })
    }
}

#[test]
fn libraries_of_altium_are_parts_with_land_pattern_and_model() {
    let library = KicadLibrary::folder(None, None, Box::new(Altium)).unwrap();
    assert_eq!(library.name(), "local");
    let files = library.fetch("part:Gate_2").unwrap();
    let (_, symbol) = &files.symbols[0];
    assert_eq!(symbol.url, "a/part.SCHLIB");
    assert_eq!(
        symbol.hash,
        LibraryFile::checksum(&Altium.read("a/part.SCHLIB").unwrap())
    );
    assert_eq!(
        files.package.as_ref().map(|(id, _)| id.as_str()),
        Some("part:SOT_5")
    );
    assert_eq!(files.model.as_ref().unwrap().data, b"ISO-10303-21; body");
    assert_eq!((files.missing.len(), files.left_out.len()), (0, 2), "{files:?}");
    let adopted = adopt(&request(), &files, &|_| None).unwrap();
    assert!(
        adopted.is_compared && adopted.mismatches.is_empty(),
        "{adopted:?}"
    );
    let losses = adopted.losses.iter().filter(|l| l.kind == "library.left_out");
    assert_eq!(losses.count(), 2);
    let land = adopted
        .files
        .iter()
        .find(|f| f.path == "src/sot_5_package.zap")
        .unwrap();
    let land = String::from_utf8_lossy(&land.data);
    let pose = "at: (0.254mm, 0.508mm, 0.127mm), rot: 90deg, tilt: (90deg, 0deg)";
    assert!(land.contains(pose), "{land}");
}

#[derive(Debug)]
struct Memory(BTreeMap<String, String>);

impl Tree for Memory {
    fn paths(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let text = self.0.get(path).ok_or("there is no such file")?;
        Ok(text.clone().into_bytes())
    }
}

const PINS: &str =
    "(symbol \"Base_1_1\" (pin passive line (at 0 0 0) (length 2.54) (name \"A\") (number \"1\"))
  (pin passive line (at 5.08 0 180) (length 2.54) (name \"B\") (number \"2\")))";

fn tree() -> Box<Memory> {
    let symbol = |body: &str| format!("(kicad_symbol_lib {body})");
    let files = [
        (
            "Fuse.kicad_symdir/Small.kicad_sym",
            symbol("(symbol \"Small\" (extends \"Base\") (property \"Description\" \"a fuse\") (property \"Footprint\" \"Fuses:F1\"))"),
        ),
        (
            "Fuse.kicad_symdir/Base.kicad_sym",
            symbol(&format!("(symbol \"Base\" {PINS})")),
        ),
        (
            "Other.kicad_sym",
            symbol(&format!("(symbol \"Small\" (property \"Footprint\" \"Gone:F9\") {PINS})")),
        ),
        (
            "Fuses.pretty/F1.kicad_mod",
            "(footprint \"F1\" (descr \"1 A\") (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\"))
              (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\"))
              (model \"${X}/Fuses.3dshapes/F1.wrl\"))"
                .to_owned(),
        ),
        ("Else.3dshapes/F1.step", "ELSE".to_owned()),
        ("Fuses.3dshapes/F1.step", "STEP".to_owned()),
        ("LICENSE.md", "Share alike.".to_owned()),
    ];
    Box::new(Memory(files.map(|(p, t)| (p.to_owned(), t)).into()))
}

fn library() -> KicadLibrary {
    KicadLibrary::folder(Some("ours"), Some("CC-BY-4.0"), tree()).unwrap()
}

fn request() -> Request<'static> {
    Request {
        source: "ours",
        licence: "CC-BY-4.0",
        today: Date::parse("2026-12-28").unwrap(),
    }
}

fn put(package: &mut BTreeMap<String, Vec<u8>>, adopted: &Adopted) -> Vec<(String, Change)> {
    let mut out = Vec::new();
    for file in &adopted.files {
        out.push((file.path.clone(), file.change));
        if matches!(file.change, Change::New | Change::Raised) {
            package.insert(file.path.clone(), file.data.clone());
        }
    }
    out
}

fn add(package: &mut BTreeMap<String, Vec<u8>>, id: &str) -> (Adopted, Vec<(String, Change)>) {
    let files = library().fetch(id).unwrap();
    let adopted = adopt(&request(), &files, &|path| package.get(path).cloned()).unwrap();
    let changes = put(package, &adopted);
    (adopted, changes)
}

#[test]
fn a_part_comes_with_what_it_extends_its_land_pattern_model_and_licence() {
    let files = library().fetch("Fuse:Small").unwrap();
    let ids: Vec<&str> = files.symbols.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["Fuse:Small", "Fuse:Base"]);
    assert_eq!(files.package.as_ref().unwrap().0, "Fuses:F1");
    assert_eq!(files.model.as_ref().unwrap().data, b"STEP");
    assert_eq!(files.licence.as_ref().unwrap().data, b"Share alike.");
    assert!(files.missing.is_empty());
    let other = library().fetch("Other:Small").unwrap();
    assert_eq!(other.missing, ["the footprint Gone:F9"]);
    // Two libraries have the name.
    assert!(library().fetch("Small").is_err());
}

#[test]
fn the_index_survives_its_file() {
    let library = library();
    let text = library.index.to_text();
    assert_eq!(Index::from_text(&text).as_ref(), Some(&library.index));
    assert!(Index::from_text("other\n").is_none());
    let found = library.search("fuse", 5);
    assert!(found.iter().any(|e| e.kind == Kind::Part && e.id == "Fuse:Small"));
}

#[test]
fn taking_a_part_over_twice_changes_nothing_and_an_edit_of_a_person_stays() {
    let mut package = BTreeMap::new();
    // First the land pattern alone: nobody compared it with anything.
    let (alone, _) = add(&mut package, "Fuses:F1");
    assert_eq!((alone.name.as_str(), alone.is_compared), ("F1_Package", false));
    let (part, changes) = add(&mut package, "Fuse:Small");
    assert!(part.is_compared && part.mismatches.is_empty());
    let of = |path: &str, changes: &[(String, Change)]| changes.iter().find(|(p, _)| p == path).unwrap().1;
    assert_eq!(of("src/f1_package.zap", &changes), Change::Raised);
    assert_eq!(of("src/small.zap", &changes), Change::New);
    assert_eq!(of("models/F1.step", &changes), Change::Same);

    let (_, changes) = add(&mut package, "Fuse:Small");
    assert!(changes.iter().all(|(_, c)| *c == Change::Same), "{changes:?}");
    let text = String::from_utf8(package["src/small.zap"].clone()).unwrap();
    let edited = text.replace(
        "status: checked",
        "status: verified { by: \"p\", on: 2027-01-01 }",
    );
    assert_ne!(edited, text);
    package.insert("src/small.zap".to_owned(), edited.into_bytes());
    let (_, changes) = add(&mut package, "Fuse:Small");
    assert_eq!(of("src/small.zap", &changes), Change::Kept);

    // Another library has the name too.
    let (other, _) = add(&mut package, "Other:Small");
    assert_eq!(other.name, "Other_Small");
}

/// One number of two makers, as a library that names its parts by the number has them, each in a file with a land pattern.
fn sold_by(maker: &str, land: &str) -> KicadLibrary {
    let symbol = format!(
        "(kicad_symbol_lib (symbol \"X1\" (property \"Manufacturer\" \"{maker}\") (property \"MPN\" \"X1\") {PINS}))"
    );
    download(&[("a/X1.kicad_sym", &symbol), ("a/X.kicad_mod", land)])
}

#[test]
fn a_number_of_two_makers_is_two_parts() {
    let mut package = BTreeMap::new();
    let mut take = |maker: &str, land: &str| {
        let files = sold_by(maker, land).fetch("X1").unwrap();
        let adopted = adopt(&request(), &files, &|path| package.get(path).cloned()).unwrap();
        let changes = put(&mut package, &adopted);
        let part = changes
            .iter()
            .find(|(p, _)| !p.ends_with("_package.zap") && p.ends_with(".zap"));
        let on = String::from_utf8_lossy(
            &adopted
                .files
                .iter()
                .find(|f| f.path == part.unwrap().0)
                .unwrap()
                .data,
        )
        .into_owned();
        (adopted.name, part.unwrap().1, on)
    };
    let shape = land("X");
    // The file of the same shape names the other part, and its hash differs.
    let same_shape = shape.replace("(layer F.Cu)", "(layer F.Cu) (property \"Datasheet\" \"b.pdf\")");
    let other_shape = shape.replace("(at 1 0)", "(at 2 0)");
    let (name, change, _) = take("First", &shape);
    assert_eq!((name.as_str(), change), ("X1", Change::New));
    let (name, change, text) = take("Second Semi", &same_shape);
    assert_eq!((name.as_str(), change), ("X1_Second_Semi", Change::New));
    assert!(
        text.contains("Second Semi") && text.contains("X_Package()"),
        "{text}"
    );
    let (name, change, text) = take("Third", &other_shape);
    assert_eq!((name.as_str(), change), ("X1_Third", Change::New));
    assert!(text.contains("X_2_Package()"), "{text}");
    // Again, each finds its own.
    assert_eq!(take("First", &shape).1, Change::Same);
    assert_eq!(take("Second Semi", &same_shape).1, Change::Same);
    assert_eq!(take("Third", &other_shape).1, Change::Same);
}

#[test]
fn the_package_becomes_a_dependency_once() {
    let text = "[package]\nname = \"a\"\n";
    let with = depending(text, "kicad").unwrap().unwrap();
    assert!(with.contains("kicad = { path = \"lib/kicad\" }"), "{with}");
    assert_eq!(depending(&with, "kicad").unwrap(), None);
    assert!(depending("[dependencies]\nkicad = { path = \"../x\" }\n", "kicad").is_err());
}

fn download(files: &[(&str, &str)]) -> KicadLibrary {
    let files = files.iter().map(|(p, t)| ((*p).to_owned(), (*t).to_owned()));
    KicadLibrary::folder(None, None, Box::new(Memory(files.collect()))).unwrap()
}

/// Words without quotes, as older files have them.
fn land(name: &str) -> String {
    format!(
        "(footprint {name} (layer F.Cu) (pad 1 smd rect (at -1 0) (size 1 1) (layers F.Cu F.Mask F.Paste))
          (pad 2 smd rect (at 1 0) (size 1 1) (layers F.Cu F.Mask F.Paste)))"
    )
}

#[test]
fn a_download_of_one_part_brings_its_only_land_pattern_and_model() {
    let symbol =
        format!("(kicad_symbol_lib (symbol \"X1\" (property \"SnapEDA_Link\" \"https://\") {PINS}))");
    let (x, more) = (land("X"), land("X-L"));
    let library = download(&[
        ("a/X1.kicad_sym", &symbol),
        ("a/X.kicad_mod", &x),
        ("a/X-L.kicad_mod", &more),
        ("a/X1.step", "STEP"),
        ("a/License.txt", "Terms."),
    ]);
    assert_eq!(
        (library.name(), library.licence().starts_with("CC-BY-SA")),
        ("snapmagic", true)
    );
    let files = library.fetch("X1").unwrap();
    assert_eq!(files.package.as_ref().map(|(id, _)| id.as_str()), Some("a:X"));
    assert_eq!(files.model.as_ref().map(|m| m.path.as_str()), Some("a/X1.step"));
    assert!(files.licence.is_some() && files.missing.is_empty());
    let request = Request {
        source: "snapmagic",
        ..request()
    };
    let adopted = adopt(&request, &files, &|_| None).unwrap();
    assert!(
        adopted.is_compared && adopted.mismatches.is_empty(),
        "{adopted:?}"
    );
    let texts: Vec<String> = adopted
        .files
        .iter()
        .map(|f| String::from_utf8_lossy(&f.data).into_owned())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("tilt: (90deg, 0deg)")),
        "{texts:?}"
    );
    assert_eq!(adopted.losses.len(), 1, "that nothing says how the model stands");

    // Of two that differ nobody knows which one it is.
    let other = land("Y");
    let library = download(&[
        ("a/X1.kicad_sym", &symbol),
        ("a/X.kicad_mod", &x),
        ("a/Y.kicad_mod", &other),
    ]);
    let files = library.fetch("X1").unwrap();
    assert!(files.package.is_none());
    assert!(files.missing[0].contains("`a:X`, `a:Y`"), "{:?}", files.missing);
}

#[test]
fn a_file_of_easyeda_is_a_part_with_the_hash_of_what_came() {
    let pin = |n: u8, x: i32| {
        format!(
            "P~show~0~{n}~{x}~0~0~g{n}~0^^{x}~0^^M {x} 0 h 10~#880000^^1~0~0~0~P{n}~start^^1~0~0~0~{n}~end^^0~0~0^^0~"
        )
    };
    let pad = |n: u8, x: i32| format!("PAD~RECT~{x}~0~4~4~1~~{n}~0~~0~g{n}~0~~Y~0~0~0.4~{x},0");
    let drawing = |kind: u8, about: &str, a: String, b: String| {
        format!(
            r#"{{"head":{{"docType":"{kind}","x":0,"y":0,"licence":"Ask first.","c_para":{about}}},"shape":["{a}","{b}"]}}"#
        )
    };
    let symbol = drawing(2, r#"{"name":"R 1","package":"R0402"}"#, pin(1, -20), pin(2, 20));
    let package = drawing(4, r#"{"package":"R0402"}"#, pad(1, -5), pad(2, 5));
    let text = format!(
        r#"{{"title":"R 1","dataStr":{symbol},"packageDetail":{{"title":"R0402","dataStr":{package}}}}}"#
    );
    let library = download(&[("C1.json", &text)]);
    assert_eq!((library.name(), library.entries().len()), ("easyeda", 2));
    let files = library.fetch("C1:R 1").unwrap();
    let (_, symbol) = &files.symbols[0];
    let (_, package) = files.package.as_ref().unwrap();
    let hash = LibraryFile::checksum(text.as_bytes());
    assert_eq!((&symbol.hash, &package.hash), (&hash, &hash));
    assert_eq!(symbol.url, "C1.json");
    assert_eq!(
        files.licence.as_ref().map(|l| l.data.as_slice()),
        Some(b"Ask first.".as_slice())
    );
    let adopted = adopt(&request(), &files, &|_| None).unwrap();
    assert!(
        adopted.is_compared && adopted.mismatches.is_empty(),
        "{:?}",
        adopted.mismatches
    );
}

/// Std's parts are found by their number and the maker, however a distributor writes its name; another maker's part under
/// the number is another part.
#[test]
fn the_parts_of_std_are_told_by_number_and_maker() {
    let index = |maker: &str, mpn: &str| {
        let text = format!(
            r#"{{"format":1,"parts":[{{"file":"src/a.zap","mpn":"{mpn}","manufacturer":"{maker}"}}]}}"#
        );
        zapsourcing::entries(&text).unwrap().remove(0)
    };
    for (maker, mpn, component) in [
        (
            "Diodes Incorporated",
            "AP2112K-3.3TRG1",
            Some("std::parts::Ap2112k33"),
        ),
        (
            "TECH PUBLIC",
            "AP2112K-3.3TRG1",
            Some("std::parts::Ap2112k33TechPublic"),
        ),
        ("Winbond Elec", "W25Q16JVSNIQ", Some("std::parts::W25q16jv")),
        (
            "Murata Electronics",
            "BLM18KG601SN1D",
            Some("std::parts::Blm18kg601"),
        ),
        ("GCT", "USB4105-GF-A-060", Some("std::parts::Usb4105Stake060")),
        ("JLCPCB Assembly", "TPS563201DDCR", None),
        ("UMW(Youtai Semiconductor Co., Ltd.)", "USBLC6-2SC6", None),
        ("Diodes Incorporated", "AP2112K-1.8TRG1", None),
    ] {
        assert_eq!(
            zapsourcing::in_std(&index(maker, mpn)).as_deref(),
            component,
            "{maker} {mpn}"
        );
    }
}
