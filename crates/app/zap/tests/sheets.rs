//! How well arranged sheets read, in numbers: how far helper parts lie from the part they serve, crossings, wire length,
//! nets that fall back to labels, area and shape of the sheet; and that no two designators on a board touch.
//!
//! Every sheet is arranged from nothing: the pinned arrangements and the stated positions of the projects are left out.
//! `ZAP_SHEETS=1` prints how well each sheet reads.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic, clippy::print_stdout)]

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use zap::cli::{Env, run};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_geom::board::Legend;
use zap_lang::project::{ProjectWorld, stdlib};
use zap_model::Path;
use zap_model::schematic::{Options, SymbolKind};
use zap_scene::schematic::{Measures, PlacedSymbol, Schematic};
use zap_session::schematic::Realizer;

fn repository() -> PathBuf {
    FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// The sources of a project below `src`, without what its schematic files state of positions and wires.
fn sources(dir: &FsPath) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".zap") {
            continue;
        }
        let mut text = std::fs::read_to_string(&path).unwrap();
        if name.ends_with(".sch.zap") {
            let kept = text
                .lines()
                .filter(|l| l.starts_with("label(") || l.starts_with("use "));
            text = kept.map(|l| format!("{l}\n")).collect();
        }
        out.push((format!("src/{name}"), text));
    }
    out.sort();
    out
}

fn example(name: &str) -> Vec<(String, String)> {
    sources(&repository().join("examples").join(name).join("src"))
}

fn fixture(name: &str) -> Vec<(String, String)> {
    let path = FsPath::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/sheets/{name}.zap"));
    vec![("src/main.zap".to_owned(), std::fs::read_to_string(path).unwrap())]
}

fn kicad(name: &str) -> Vec<(String, String)> {
    let from = repository()
        .join("crates/io/zap-io/tests/fixtures/projects")
        .join(name);
    let dir = FsPath::new(env!("CARGO_TARGET_TMPDIR")).join(format!("sheets-{name}-{}", std::process::id()));
    let to = dir.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let env = Env {
        cwd: dir.clone(),
        zap_std: None,
        source_date: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = [
        "zap",
        "import",
        "kicad",
        from.to_str().unwrap(),
        "--out",
        to.to_str().unwrap(),
    ];
    let code = run(args.to_vec(), &env, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let files = sources(&to.join("src"));
    std::fs::remove_dir_all(&dir).unwrap();
    files
}

fn build(files: &[(String, String)]) -> Build {
    let mut world = MemoryWorld::builder().file("zap.toml", "[package]\nname = \"case\"\n");
    for (path, text) in files {
        world = world.file(path.clone(), text.clone());
    }
    let world = ProjectWorld::new(world.build().unwrap(), stdlib::embedded());
    let root = VPath::new("src/main.zap").unwrap();
    let root = world.resolve(&Root::Project, &root).unwrap();
    Build::new(Arc::new(world), root, BuildOptions::default())
}

fn drawn(files: &[(String, String)]) -> Schematic {
    let build = build(files);
    let e = build.elaborated();
    assert!(e.elaborated, "{:?}", e.diagnostics);
    let options = zap_build::schematic::schematic_options(e, None);
    Realizer::of(e).realize(&Path::root(), &options)
}

fn symbol<'a>(sheet: &'a Schematic, name: &str) -> &'a PlacedSymbol {
    let path = Path::parse(name).unwrap();
    let found = sheet.symbols.iter().find(|s| s.instance == path);
    found.unwrap_or_else(|| panic!("no symbol {name}"))
}

/// The free squares between the boxes of two symbols, along both axes together.
fn apart(a: &PlacedSymbol, b: &PlacedSymbol) -> i64 {
    let grid = Options::default().grid.0;
    let x = (b.min.x.0 - a.max.x.0).max(a.min.x.0 - b.max.x.0).max(0);
    let y = (b.min.y.0 - a.max.y.0).max(a.min.y.0 - b.max.y.0).max(0);
    (x + y) / grid
}

/// Squares from the helpers of a sheet to their hosts (helper, host), the farthest.
fn farthest(sheet: &Schematic, hosts: &[(&str, &str)]) -> i64 {
    let far = |(helper, host): &(&str, &str)| apart(symbol(sheet, helper), symbol(sheet, host));
    hosts.iter().map(far).max().unwrap_or(0)
}

/// A sheet, the hosts of its helpers, and the most it may have.
struct Case {
    name: &'static str,
    files: Vec<(String, String)>,
    hosts: &'static [(&'static str, &'static str)],
    crossings: usize,
    wire: i64,
    labelled: usize,
    backward: usize,
    area: i64,
}

fn cases() -> Vec<Case> {
    let trial = repository().join("crates/app/zap/tests/fixtures/regulator-board");

    let trial = vec![(
        "src/main.zap".to_owned(),
        std::fs::read_to_string(trial.join("main.zap")).unwrap(),
    )];
    vec![
        Case {
            name: "usb-temp-sensor",
            files: trial,
            hosts: &[("c_in", "ldo"), ("c_out", "ldo"), ("c_sensor", "sensor")],
            crossings: 3,
            wire: 119,
            labelled: 0,
            backward: 0,
            area: 6521,
        },
        Case {
            name: "regulator",
            files: fixture("regulator"),
            hosts: &[("c1", "ldo"), ("c2", "ldo"), ("c3", "ldo")],
            crossings: 0,
            wire: 4,
            labelled: 0,
            backward: 0,
            area: 1920,
        },
        Case {
            name: "buck",
            files: fixture("buck"),
            hosts: &[("c1", "buck"), ("c2", "buck"), ("c3", "buck")],
            crossings: 0,
            wire: 41,
            labelled: 0,
            backward: 0,
            area: 4611,
        },
        Case {
            name: "amplifier",
            files: fixture("amplifier"),
            hosts: &[("c_a", "amp"), ("c_b", "amp")],
            crossings: 2,
            wire: 121,
            labelled: 0,
            backward: 0,
            area: 4375,
        },
        Case {
            name: "motor",
            files: fixture("motor"),
            hosts: &[
                ("c_bulk", "j_power"),
                ("c1", "reg"),
                ("c2", "reg"),
                ("c3", "drv"),
                ("c4", "drv"),
            ],
            crossings: 2,
            wire: 140,
            labelled: 0,
            backward: 0,
            area: 3972,
        },
        Case {
            name: "controller",
            files: fixture("controller"),
            hosts: &[
                ("c1", "reg"),
                ("c2", "reg"),
                ("c3", "mcu"),
                ("c4", "mcu"),
                ("c5", "mcu"),
                ("c8", "mcu"),
                ("c6", "warm"),
                ("c7", "cold"),
            ],
            // The order with so few crossings is taller.
            crossings: 3,
            wire: 311,
            labelled: 0,
            backward: 0,
            area: 14750,
        },
        Case {
            name: "sensor-node",
            files: example("sensor-node"),
            hosts: &[
                ("c_in", "ldo"),
                ("c_out", "ldo"),
                ("c_mcu", "mcu"),
                ("c_core", "mcu"),
            ],
            crossings: 22,
            wire: 1435,
            labelled: 0,
            backward: 0,
            area: 19269,
        },
        Case {
            name: "hdi-flex",
            files: example("hdi-flex"),
            hosts: &[
                ("c_in", "ldo"),
                ("c_out", "ldo"),
                ("c_mcu[0]", "mcu"),
                ("c_mcu[3]", "mcu"),
                ("c_core", "mcu"),
                ("c_sensor", "sensor"),
            ],
            crossings: 4,
            wire: 653,
            labelled: 0,
            backward: 0,
            area: 18378,
        },
        Case {
            name: "divider",
            files: example("divider"),
            hosts: &[],
            crossings: 0,
            wire: 66,
            labelled: 0,
            backward: 0,
            area: 560,
        },
        Case {
            name: "scart",
            files: kicad("scart"),
            hosts: &[],
            crossings: 3,
            wire: 557,
            labelled: 0,
            backward: 0,
            area: 13605,
        },
        Case {
            name: "midi4mister",
            files: kicad("midi4mister"),
            hosts: &[],
            crossings: 5,
            wire: 830,
            labelled: 1,
            backward: 0,
            area: 28182,
        },
        Case {
            name: "stm32",
            files: kicad("stm32"),
            hosts: &[("C1", "U1"), ("C2", "U1")],
            crossings: 4,
            wire: 597,
            labelled: 3,
            backward: 1,
            area: 21063,
        },
    ]
}

/// The box of the strokes of a designator.
fn printed(legend: &Legend) -> [i64; 4] {
    let half = legend.width.0 / 2;
    let x = || legend.strokes.iter().flatten().map(|p| p.x.0);
    let y = || legend.strokes.iter().flatten().map(|p| p.y.0);
    [
        x().min().unwrap() - half,
        y().min().unwrap() - half,
        x().max().unwrap() + half,
        y().max().unwrap() + half,
    ]
}

/// Between two letters of one designator are 0.18 mm: two designators in a row keep more than that between them, those
/// above each other at least the width of a line.
#[test]
fn no_two_designators_of_a_board_touch() {
    let boards: Vec<(&str, Vec<(String, String)>)> = vec![
        (
            "usb-temp-sensor",
            sources(&repository().join("crates/app/zap/tests/fixtures/regulator-board")),
        ),
        ("sensor-node", example("sensor-node")),
        ("hdi-flex", example("hdi-flex")),
        ("divider", example("divider")),
    ];
    let mut close = Vec::new();
    for (name, files) in boards {
        let build = build(&files);
        let legends = &build.layout().board.legends;
        assert!(!legends.is_empty(), "{name} has no designators");
        for (i, a) in legends.iter().enumerate() {
            for b in legends[..i].iter().filter(|b| b.side == a.side) {
                let (p, q) = (printed(a), printed(b));
                let x = (p[0] - q[2]).max(q[0] - p[2]);
                let y = (p[1] - q[3]).max(q[1] - p[3]);
                let along = if a.vertical { y } else { x };
                if x.max(y) < 150_000 || (a.vertical == b.vertical && x.max(y) == along && along < 300_000) {
                    close.push(format!(
                        "{name}: {} and {} are {x} and {y} nm apart",
                        a.text, b.text
                    ));
                }
            }
        }
    }
    assert!(close.is_empty(), "{close:#?}");
}

/// The nearest box in the column of `helper`.
fn host(sheet: &Schematic, helper: &str) -> String {
    let own = symbol(sheet, helper);
    let boxes = sheet.symbols.iter().filter(|s| s.kind == SymbolKind::Part);
    let beside = boxes.filter(|s| s.column == own.column);
    let nearest = beside.min_by_key(|s| apart(s, own));
    nearest.map_or_else(String::new, |s| s.instance.to_string())
}

fn with_board(name: &str, board: &str) -> Vec<(String, String)> {
    let mut files = fixture(name);
    let text = format!("in main::Main\n{board}\n");
    files.push(("src/main.pcb.zap".to_owned(), text));
    files
}

#[test]
fn a_relation_of_the_board_says_what_a_capacitor_serves() {
    assert_eq!(host(&drawn(&fixture("controller")), "c6"), "warm");
    let near = drawn(&with_board("controller", "near(c6, cold.pwr.vcc, max: 3mm)"));
    assert_eq!(host(&near, "c6"), "cold");
    assert_eq!(host(&near, "c7"), "cold");
}

#[test]
fn the_order_of_the_statements_says_what_a_capacitor_serves() {
    let mut files = fixture("controller");
    let line = "  let c4 = Capacitor(value: 100nF) { a: v3, b: gnd }\n";
    let after = "  let r_sda =";
    assert_eq!(host(&drawn(&files), "c4"), "mcu");
    let text = files[0]
        .1
        .replace(line, "")
        .replace(after, &format!("{line}{after}"));
    files[0].1 = text;
    assert_eq!(host(&drawn(&files), "c4"), "cold");
}

#[test]
fn a_name_says_what_a_capacitor_serves() {
    let mut files = fixture("controller");
    files[0].1 = files[0].1.replace("let c4 =", "let c_warm =");
    assert_eq!(host(&drawn(&files), "c_warm"), "warm");
}

/// The supply comes in, is regulated, is used and leaves.
#[test]
fn circuits_stand_in_the_order_the_supply_flows() {
    for (name, regulator) in [("regulator", "ldo"), ("buck", "buck")] {
        let sheet = drawn(&fixture(name));
        let at = |s: &str| {
            let s = symbol(&sheet, s);
            (s.min.x.0, s.min.y.0)
        };
        let (first, then, last) = (at("j_in"), at(regulator), at("j_out"));
        let before = |a: (i64, i64), b: (i64, i64)| a.0 < b.0 || a.1 < b.1;
        assert!(
            before(first, then) && !(then.0 <= first.0 && then.1 <= first.1),
            "{name}"
        );
        assert!(
            before(then, last) && !(last.0 <= then.0 && last.1 <= then.1),
            "{name}"
        );
    }
}

/// The limits are what the arrangement reaches, with a little room: who makes one worse says why.
#[test]
fn sheets_stay_as_readable_as_they_are() {
    let show = std::env::var_os("ZAP_SHEETS").is_some();
    let mut worse = Vec::new();
    for case in cases() {
        let sheet = drawn(&case.files);
        let m = Measures::of(&sheet);
        if show {
            println!(
                "| {} | {} | {} | {} | {} | {} | {} x {} | {} | {}.{:02} |",
                case.name,
                farthest(&sheet, case.hosts),
                m.crossings,
                m.wire,
                m.labelled,
                m.backward,
                m.width,
                m.height,
                m.area,
                m.width / m.height.max(1),
                100 * m.width / m.height.max(1) % 100,
            );
        }
        for (helper, host) in case.hosts {
            let (a, b) = (symbol(&sheet, helper), symbol(&sheet, host));
            if a.column != b.column || apart(a, b) > 16 {
                worse.push(format!("{}: {helper} is not by {host}", case.name));
            }
        }
        let limits = [
            ("crossings", m.crossings as i64, case.crossings as i64),
            ("wire", m.wire, case.wire),
            ("labelled nets", m.labelled as i64, case.labelled as i64),
            ("backward pairs", m.backward as i64, case.backward as i64),
            ("area", m.area, case.area),
        ];
        for (what, is, most) in limits {
            if is > most {
                worse.push(format!("{}: {what} {is}, at most {most}", case.name));
            }
        }
    }
    assert!(worse.is_empty(), "{worse:#?}");
}

/// The sheets of the designs that `cargo bench -p zap --bench phases` measures, all of one design together.
#[test]
fn the_sheets_of_large_designs_stay_as_readable_as_they_are() {
    let show = std::env::var_os("ZAP_SHEETS").is_some();
    let mut worse = Vec::new();
    for (name, blocks, files, limits) in [
        ("medium", 10, 4, [0, 1484, 0, 0, 130_339]),
        ("large", 104, 16, [3, 16_440, 2, 0, 1_353_886]),
    ] {
        let shape = zap_test::designs::Shape {
            blocks,
            files,
            channels: 8,
        };
        let files = zap_test::designs::blocks(&shape).files;
        let files: Vec<_> = files
            .into_iter()
            .map(|(path, text)| (format!("src/{path}"), text))
            .collect();
        let build = build(&files);
        let e = build.elaborated();
        assert!(e.elaborated, "{:?}", e.diagnostics);
        let realizer = Realizer::of(e);
        let mut m = Measures::default();
        let blocks = (0..blocks).map(|i| Path::root().child(format!("g{i}")));
        for sheet in std::iter::once(Path::root()).chain(blocks) {
            m += Measures::of(&realizer.realize(&sheet, &Options::default()));
        }
        let reached = [
            ("crossings", m.crossings as i64),
            ("wire", m.wire),
            ("labelled nets", m.labelled as i64),
            ("backward pairs", m.backward as i64),
            ("area", m.area),
        ];
        if show {
            println!("| {name} | {reached:?} |");
        }
        for ((what, is), most) in reached.into_iter().zip(limits) {
            if is > most {
                worse.push(format!("{name}: {what} {is}, at most {most}"));
            }
        }
    }
    assert!(worse.is_empty(), "{worse:#?}");
}
