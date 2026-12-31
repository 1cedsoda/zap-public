//! `zap doc` and the data set of `examples/sensor-node` (docs/19, "Typst integration").

#![cfg(not(target_family = "wasm"))]
// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use zap::cli::Env;
use zap_protocol::FileData;

use crate::common;

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let target = to.join(&name);
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), target).unwrap();
        } else if name != "out" && name != "docs" {
            copy(&entry.path(), &target);
        }
    }
}

fn sensor_node(name: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let to = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("doc-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&to);
    copy(&from, &to);
    to
}

fn zap(dir: &Path, args: &[&str]) -> (u8, String) {
    let env = Env {
        cwd: dir.to_path_buf(),
        zap_std: None,
        source_date: Some("1798070400".to_owned()),
    };
    let args = std::iter::once("zap").chain(args.iter().copied());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = zap::cli::run(args, &env, &mut out, &mut err);
    (code, String::from_utf8([out, err].concat()).unwrap())
}

#[test]
fn every_template_gives_a_pdf_of_the_sensor_node_and_the_document_stays_the_persons() {
    let dir = sensor_node("templates");
    for template in ["review", "schematic", "fab", "assembly"] {
        let (code, said) = zap(&dir, &["doc", "--template", &format!("zap-doc:{template}")]);
        assert_eq!(code, 0, "{said}");
        assert!(said.contains("made from the template"), "{said}");
        let pdf = fs::read(dir.join(format!("out/docs/{template}-Proto.pdf"))).unwrap();
        assert!(pdf.starts_with(b"%PDF-"), "{template}");
    }
    let first = fs::read(dir.join("out/docs/review-Proto.pdf")).unwrap();
    assert_eq!(zap(&dir, &["doc"]).0, 0);
    assert!(
        first == fs::read(dir.join("out/docs/review-Proto.pdf")).unwrap(),
        "two runs differ"
    );

    let file = dir.join("docs/review-Proto.typ");
    let text = fs::read_to_string(&file).unwrap() + "\n= Mine\n";
    fs::write(&file, &text).unwrap();
    let (code, said) = zap(&dir, &["doc", "--pdf", "mine.pdf"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("as it is"), "{said}");
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    assert!(
        first != fs::read(dir.join("mine.pdf")).unwrap(),
        "the change is not in the PDF"
    );

    fs::write(&file, "#nothing").unwrap();
    let (code, said) = zap(&dir, &["doc"]);
    assert_eq!(code, 1);
    assert!(
        said.contains("docs/review-Proto.typ:1:2: error: unknown variable: nothing"),
        "{said}"
    );
    let (code, said) = zap(&dir, &["doc", "--template", "poster"]);
    assert_eq!(code, 2);
    assert!(said.contains("review, schematic, fab, assembly"), "{said}");
    let _ = fs::remove_dir_all(dir);
}

/// The editor lays the document out from its session, `zap doc` from the files.
#[test]
fn the_editor_gives_the_same_pdf_as_the_command() {
    let dir = sensor_node("editor");
    let ask = |args: &[&str]| -> Value {
        let env = Env {
            cwd: dir.clone(),
            zap_std: None,
            source_date: None,
        };
        let args = ["zap"].iter().chain(args).chain(&["--json"]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = zap::cli::run(args, &env, &mut out, &mut err);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
        serde_json::from_slice(&out).unwrap_or(Value::Null)
    };
    let env = Env {
        cwd: dir.clone(),
        zap_std: None,
        source_date: None,
    };
    let server = common::serve(&dir);
    ask(&["command", "design.document", "--template", "review"]);
    let path = "docs/review-Proto.typ";
    let text = fs::read_to_string(dir.join(path)).unwrap();
    let laid = ask(&["q", "document", "--path", path]);
    let pages = laid["result"]["items"]["pages"].as_array().unwrap().clone();
    assert_eq!(laid["result"]["items"]["problems"], serde_json::json!([]));
    assert_eq!(pages.len(), 8, "{laid}");
    let of_editor = ask(&["q", "document_pdf", "--path", path]);

    // Somewhere on the sheet lies the regulator, and a click there leads to its statement.
    let (width, height) = (
        pages[1]["width_um"].as_i64().unwrap(),
        pages[1]["height_um"].as_i64().unwrap(),
    );
    let places = (0..40).flat_map(|x| (0..30).map(move |y| (width * x / 40, height * y / 30)));
    let ldo = places.into_iter().find_map(|(x, y)| {
        let (x, y) = (x.to_string(), y.to_string());
        let at = [
            "q",
            "document_place",
            "--path",
            path,
            "--page",
            "2",
            "--x_um",
            &x,
            "--y_um",
            &y,
        ];
        let place = ask(&at)["result"]["items"].clone();
        (place["path"] == "ldo").then_some(place)
    });
    let ldo = ldo.unwrap();
    let statement = &ldo["statement"];
    let source = fs::read_to_string(dir.join(statement["file"].as_str().unwrap())).unwrap();
    let line = source
        .lines()
        .nth(statement["line"].as_u64().unwrap() as usize)
        .unwrap();
    assert!(line.contains("ldo"), "{statement}: {line}");

    // A second time the document of the person stays.
    fs::write(dir.join(path), format!("{text}\n= Mine\n")).unwrap();
    ask(&["command", "design.document", "--template", "review"]);
    assert!(fs::read_to_string(dir.join(path)).unwrap().ends_with("= Mine\n"));
    fs::write(dir.join(path), &text).unwrap();
    drop(server);

    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = zap::cli::run(["zap", "doc"], &env, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let of_command = FileData(fs::read(dir.join("out/docs/review-Proto.pdf")).unwrap());
    assert!(
        of_editor["result"]["items"] == serde_json::to_value(&of_command).unwrap(),
        "the editor and the command give different files"
    );
    let _ = fs::remove_dir_all(dir);
}
#[test]
fn the_data_set_names_files_that_are_there_and_marks_lead_to_statements() {
    let dir = sensor_node("data");
    let (code, said) = zap(&dir, &["export", "--typst", "data"]);
    assert_eq!(code, 0, "{said}");
    let data = dir.join("data");
    let read = |file: &str| -> Value { serde_json::from_slice(&fs::read(data.join(file)).unwrap()).unwrap() };
    let manifest = read("zap.json");
    assert_eq!(
        (&manifest["context"], &manifest["date"]),
        (&"Proto".into(), &"2026-12-24".into())
    );
    let sheets = manifest["schematics"].as_array().unwrap();
    let modules: Vec<&str> = sheets.iter().map(|s| s["module"].as_str().unwrap()).collect();
    assert_eq!(modules, ["Main", "LedBar"]);
    let layers = manifest["board"]["layers"].as_array().unwrap();
    assert_eq!(layers.iter().filter(|l| l["kind"] == "copper").count(), 2);
    for file in sheets.iter().chain(layers).map(|l| l["file"].as_str().unwrap()) {
        let svg = fs::read_to_string(data.join(file)).unwrap();
        // A mask over a whole sheet takes Typst minutes.
        assert!(
            svg.starts_with("<svg") && !svg.contains("<mask") && !svg.contains("<filter"),
            "{file}"
        );
    }
    // What the design states, and the size of the board, which it does not state.
    let outline = fs::read_to_string(data.join(manifest["board"]["outline"].as_str().unwrap())).unwrap();
    let size = &manifest["board"]["width_mm"];
    for text in ["57", "33", "Ø3.2", size.to_string().trim_end_matches(".0")] {
        assert!(outline.contains(&format!(">{text}<")), "{text}: {outline}");
    }
    let spans = read("spans.json");
    let outline = spans["board/outline.svg"].as_array().unwrap();
    let of_dimension = |m: &Value| {
        let (file, place) = m["src"].as_str().unwrap().split_once(':').unwrap();
        let line: usize = place.split(':').next().unwrap().parse().unwrap();
        let text = fs::read_to_string(dir.join(file)).unwrap();
        text.lines().nth(line - 1).unwrap().starts_with("dimension(")
    };
    assert!(outline.iter().any(of_dimension), "{outline:?}");
    let marks = spans["schematic/Main.svg"].as_array().unwrap();
    let of_ldo = marks.iter().find(|m| m["path"] == "ldo").unwrap();
    assert!(of_ldo["src"].as_str().unwrap().starts_with("src/"), "{of_ldo}");
    assert!(!read("designators.json").as_array().unwrap().is_empty());
    assert!(!read("prices.json")["lines"].as_array().unwrap().is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_canvases_say_where_their_nets_and_ports_are() {
    let dir = sensor_node("anchors");
    let (code, said) = zap(&dir, &["export", "--typst", "data"]);
    assert_eq!(code, 0, "{said}");
    let read = |file: &str| -> Value {
        serde_json::from_slice(&fs::read(dir.join("data").join(file)).unwrap()).unwrap()
    };
    let (manifest, anchors) = (read("zap.json"), read("anchors.json"));
    let symbol = |file: &str, kind: &str| -> Value {
        let symbols = anchors[file]["symbols"].as_array().unwrap();
        symbols.iter().find(|s| s["kind"] == kind).unwrap().clone()
    };
    let pins = |symbol: &Value| -> Vec<(String, Value)> {
        let pins = symbol["pins"].as_array().unwrap().iter();
        pins.map(|p| (p["path"].as_str().unwrap().to_owned(), p["net"].clone()))
            .collect()
    };
    // The same ports, seen from above and from inside.
    let (block, tab) = (
        symbol("schematic/Main.svg", "block"),
        symbol("schematic/LedBar.svg", "port"),
    );
    assert_eq!(block["path"], "bar");
    assert_eq!(pins(&block), pins(&tab));
    for sheet in manifest["schematics"].as_array().unwrap() {
        let of = &anchors[sheet["file"].as_str().unwrap()];
        let um = |key: &str| (sheet[key].as_f64().unwrap() * 1000.0).ceil() as i64;
        let (width, height) = (um("width_mm"), um("height_mm"));
        let wires = of["wires"].as_array().unwrap();
        assert!(!wires.is_empty());
        for end in wires.iter().flat_map(|w| [&w["from"], &w["to"]]) {
            let (x, y) = (end[0].as_i64().unwrap(), end[1].as_i64().unwrap());
            assert!((0..=width).contains(&x) && (0..=height).contains(&y), "{end}");
        }
    }
    let _ = fs::remove_dir_all(dir);
}

/// Typst refuses a link to a place that the document does not have, so a document without problems has no reference that
/// leads nowhere.
#[test]
fn a_schematic_is_cut_into_named_sheets_and_a_click_on_one_finds_the_part() {
    let dir = sensor_node("sheets");
    let env = Env {
        cwd: dir.clone(),
        zap_std: None,
        source_date: None,
    };
    let ask = |args: &[&str]| -> Value {
        let args = ["zap"].iter().chain(args).chain(&["--json"]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = zap::cli::run(args, &env, &mut out, &mut err);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
        serde_json::from_slice(&out).unwrap_or(Value::Null)
    };
    let server = common::serve(&dir);
    ask(&["command", "design.document", "--template", "schematic"]);
    let path = "docs/schematic-Proto.typ";
    let pages = || -> usize {
        let laid = ask(&["q", "document", "--path", path]);
        assert_eq!(laid["result"]["items"]["problems"], serde_json::json!([]));
        laid["result"]["items"]["pages"].as_array().unwrap().len()
    };
    // The cover, two sheets of `Main`, one of `LedBar`, the nets on several.
    assert_eq!(pages(), 5);
    let text = fs::read_to_string(dir.join(path)).unwrap();
    let regions = r#"(paper: "a4", regions: (Main: (
  ("Supply", ("esd", "tvs", "c_bulk", "fb", "d_rev", "ldo", "c_out")),
  ("Controller", ("j_usb", "mcu", "flash", "y1", "r_cc1", "r_cc2", "c_in")),
  ("Sensor", ("sensor", "j_uart", "bar", "r_in", "z_in", "")),
)))"#;
    let cut = text.replace("(paper: \"a4\")\n", &format!("{regions}\n"));
    assert_ne!(cut, text);
    fs::write(dir.join(path), cut).unwrap();
    assert_eq!(pages(), 6);
    let on = |page: &str, part: &str| {
        let places = (2..28).flat_map(|x| (2..17).map(move |y| (x * 10_000, y * 10_000)));
        places.into_iter().any(|(x, y): (i64, i64)| {
            let (x, y) = (x.to_string(), y.to_string());
            let at = [
                "q",
                "document_place",
                "--path",
                path,
                "--page",
                page,
                "--x_um",
                &x,
                "--y_um",
                &y,
            ];
            ask(&at)["result"]["items"]["path"] == part
        })
    };
    assert!(on("2", "ldo"));
    assert!(on("3", "mcu"));
    drop(server);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_board_has_its_holes_as_a_table_and_a_context_says_what_it_leaves_out() {
    let dir = sensor_node("left-out");
    let (code, said) = zap(&dir, &["export", "--context", "UsbOnly", "--typst", "data"]);
    assert_eq!(code, 0, "{said}");
    let read = |file: &str| -> Value {
        serde_json::from_slice(&fs::read(dir.join("data").join(file)).unwrap()).unwrap()
    };
    let board = read("zap.json")["board"].clone();
    let drills = board["drills"].as_array().unwrap();
    let mounting = drills.iter().find(|d| d["width_mm"] == 3.2).unwrap();
    assert_eq!(
        (&mounting["plated"], &mounting["count"]),
        (&false.into(), &4.into())
    );
    assert!(
        drills
            .iter()
            .any(|d| d["length_mm"].as_f64() > d["width_mm"].as_f64())
    );
    for file in drills.iter().map(|d| d["symbol"].as_str().unwrap()) {
        assert!(
            fs::read_to_string(dir.join("data").join(file))
                .unwrap()
                .starts_with("<svg")
        );
    }
    for file in ["outline", "drill", "assembly_top", "assembly_bottom"] {
        let size = &board["sizes"][board[file].as_str().unwrap()];
        assert!(size[0].as_f64() > board["width_mm"].as_f64(), "{file}: {size}");
    }
    let designators = read("designators.json");
    let out = designators
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["fitted"] == false);
    let out: Vec<&str> = out.map(|d| d["path"].as_str().unwrap()).collect();
    assert_eq!(out, ["j_uart"]);
    let (code, said) = zap(&dir, &["doc", "--context", "UsbOnly", "--template", "assembly"]);
    assert_eq!(code, 0, "{said}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn what_a_design_states_for_documents_is_in_the_data_and_in_the_review() {
    let dir = sensor_node("stated");
    let main = "\
section(text(\"Mounting\", zh: \"安装\"), \"Two screws.\\n\\nNo glue.\")
drawing(\"posts\", sketch { let a = circle(d: 5mm, center: (0mm, 0mm)); let b = circle(d: 5mm, center: (20mm, 0mm)) })
drawing(\"edge\", sketch { let a = segment((0mm, 0mm), (5mm, 0mm)) })
";
    fs::write(dir.join("src/main.doc.zap"), main).unwrap();
    let bar = "drawing(\"window\", sketch { let w = rect(30mm, 4mm) })\n";
    fs::write(dir.join("src/led_bar.doc.zap"), bar).unwrap();
    let (code, said) = zap(&dir, &["export", "--typst", "data"]);
    assert_eq!(code, 0, "{said}");
    let manifest = fs::read(dir.join("data/zap.json")).unwrap();
    let manifest: Value = serde_json::from_slice(&manifest).unwrap();
    let section = &manifest["sections"][0];
    assert_eq!(section["heading"]["en"], "Mounting");
    assert_eq!(section["heading"]["zh"], "安装");
    assert_eq!(section["body"]["en"], "Two screws.\n\nNo glue.");
    let drawings = manifest["drawings"].as_array().unwrap();
    let names: Vec<&str> = drawings.iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["posts", "edge", "window"]);
    let of = |name: &str| drawings.iter().find(|d| d["name"] == name).unwrap();
    // The curves with half a pen and the margin of 1 mm on each side.
    let size = |d: &Value| (d["width_mm"].as_f64().unwrap(), d["height_mm"].as_f64().unwrap());
    let (width, height) = size(of("posts"));
    assert!(
        (width - 27.25).abs() < 0.02 && (height - 7.25).abs() < 0.02,
        "{width} {height}"
    );
    let window = of("window");
    assert_eq!(
        window["instance"].as_str().unwrap().split('.').count(),
        1,
        "{window}"
    );
    for drawing in drawings {
        let svg = fs::read_to_string(dir.join("data").join(drawing["file"].as_str().unwrap())).unwrap();
        assert!(
            svg.starts_with("<svg") && (svg.contains("<polygon") || svg.contains("<polyline")),
            "{drawing}: {svg}"
        );
    }

    let (code, said) = zap(
        &dir,
        &["doc", "--template", "zap-doc:review", "--pdf", "with.pdf"],
    );
    assert_eq!(code, 0, "{said}");
    let with = fs::read(dir.join("with.pdf")).unwrap();
    fs::remove_file(dir.join("src/main.doc.zap")).unwrap();
    fs::remove_file(dir.join("src/led_bar.doc.zap")).unwrap();
    assert_eq!(zap(&dir, &["doc", "--pdf", "without.pdf"]).0, 0);
    assert!(with.len() > fs::read(dir.join("without.pdf")).unwrap().len());
    let _ = fs::remove_dir_all(dir);
}
