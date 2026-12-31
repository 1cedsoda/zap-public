//! Realization cost grows near linearly with the sheet: a guard against quadratic arrangement or routing (the baseline
//! once grew 200x for 10x the instances). It counts the steps of the layout, which no load of the machine changes: eight
//! times the instances may take at most 24 times the steps (it is 20 times, quadratic would be 64 times).

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use zap_base::diag::Span;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_model::schematic::{LabelKind, Options};
use zap_model::{ComponentDef, Design, Path, PortType};
use zap_scene::NetColors;
use zap_session::schematic::Realizer;
use zap_solvers::schematic::work;
use zap_test::designs::{Shape, blocks};

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("valid path")
}

/// A chain of `n` resistors, every eighth one also on one big net and every fifth one on ground.
fn chain(n: usize) -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("Resistor")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("define");
    d.define_component(
        ComponentDef::new("Top")
            .port("bus", PortType::Net)
            .port("gnd", PortType::Net),
    )
    .expect("define");
    d.instantiate(Path::root(), "Top", S).expect("top");
    for i in 0..n {
        d.instantiate(p(&format!("r{i}")), "Resistor", S).expect("r");
    }
    for i in 0..n {
        if i + 1 < n {
            d.connect(p(&format!("r{i}.b")), p(&format!("r{}.a", i + 1)), S)
                .expect("chain");
        }
        if i % 8 == 0 {
            d.connect(p(&format!("r{i}.a")), p("bus"), S).expect("bus");
        }
        if i % 5 == 0 {
            d.connect(p(&format!("r{i}.b")), p("gnd"), S).expect("gnd");
        }
    }
    d
}

/// The best of three runs, at least a millisecond so timer noise on the small sheet cannot inflate the
/// ratio.
fn time(design: &Design) -> Duration {
    let realizer = Realizer::new(design);
    let options = Options::default();
    let mut best = Duration::MAX;
    for _ in 0..3 {
        let start = Instant::now();
        let sheet = realizer.realize(&Path::root(), &options);
        best = best.min(start.elapsed());
        assert!(!sheet.symbols.is_empty());
    }
    best.max(Duration::from_millis(1))
}

/// What the layout of a sheet does, in steps.
fn steps(design: &Design) -> u64 {
    let realizer = Realizer::new(design);
    let before = work::steps();
    let sheet = realizer.realize(&Path::root(), &Options::default());
    assert!(!sheet.symbols.is_empty());
    work::steps() - before
}

#[test]
fn realization_is_near_linear_in_the_sheet() {
    let (small, large) = (steps(&chain(250)), steps(&chain(2000)));
    assert!(
        small > 250,
        "{small} steps for 250 instances: they are not counted"
    );
    assert!(
        large < small * 24,
        "250 instances: {small} steps, 2000 instances: {large}"
    );
}

/// `n` blocks on one rail and one bus.
fn on_one_bus(n: usize) -> Design {
    let manifest = "[package]\nname = \"case\"\nversion = \"0.1.0\"\n";
    let design = blocks(&Shape {
        blocks: n,
        files: 1,
        channels: 1,
    });
    let mut world = MemoryWorld::builder().file("zap.toml", manifest);
    for (path, text) in &design.files {
        world = world.file(path.clone(), text.clone());
    }
    let world = ProjectWorld::new(world.build().expect("a world"), embedded());
    let root = VPath::new(design.root).expect("a path");
    let root = world.resolve(&Root::Project, &root).expect("the root file");
    let build = Build::new(Arc::new(world), root, BuildOptions::default());
    build.elaborated().design.clone()
}

/// Every block looks for its own way to the bus, and the sheet it looks on grows with the blocks. When each found one
/// wherever it stood, 104 blocks took 3.4 million steps and 208 took 49 million: pins far from the bus have labels.
#[test]
fn ways_to_a_bus_do_not_go_over_the_whole_sheet() {
    let all = [52, 104, 208, 416].map(|n| (n, steps(&on_one_bus(n))));
    for (n, steps) in all {
        let most = 5_000 * u64::try_from(n).expect("a small number");
        assert!(
            (20_000..most).contains(&steps),
            "{steps} steps for {n} blocks, of {all:?}"
        );
    }
}
#[test]
fn the_sheets_of_a_design_share_the_colors_of_its_nets() {
    let design = on_one_bus(6);
    let realizer = Realizer::new(&design);
    let mut options = Options::default();
    let sheets: Vec<Path> = design
        .instances()
        .keys()
        .filter(|path| path.segments().len() <= 1)
        .cloned()
        .collect();
    assert!(sheets.len() > 6, "{sheets:?}");
    let before = NetColors::made();
    for sheet in &sheets {
        realizer.realize(sheet, &options);
    }
    options.expanded = sheets.iter().filter(|path| !path.is_root()).cloned().collect();
    let open = realizer.realize(&Path::root(), &options);
    assert_eq!(open.open.len(), 6, "the blocks, not the parts");
    assert_eq!(NetColors::made() - before, 1);
    // A net that is labelled as a rail has the color of rails.
    options.labels.insert(p("i2c.sda"), LabelKind::Supply);
    let new = realizer.realize(&Path::root(), &options);
    assert_eq!(NetColors::made() - before, 2);
    let fresh = Realizer::new(&design).realize(&Path::root(), &options);
    assert_eq!(format!("{new:?}"), format!("{fresh:?}"));
}

/// The clock sees what [`steps`] does not count, collecting and drawing. Only on a machine with nothing else to do.
#[test]
#[ignore = "measures time"]
fn realization_time_is_near_linear_in_the_sheet() {
    let (small, large) = (chain(250), chain(2000));
    let (t_small, t_large) = (time(&small), time(&large));
    assert!(
        t_large < t_small * 30,
        "250 instances: {t_small:?}, 2000 instances: {t_large:?}"
    );
}

#[test]
fn a_large_sheet_is_deterministic() {
    let design = chain(600);
    let one = Realizer::new(&design).realize(&Path::root(), &Options::default());
    let two = zap_session::schematic::realize(&design, &Path::root(), &Options::default());
    assert_eq!(format!("{one:?}"), format!("{two:?}"));
}
