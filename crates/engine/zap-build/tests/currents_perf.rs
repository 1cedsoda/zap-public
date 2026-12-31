// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
// A measurement prints what it measured.
#![allow(clippy::print_stderr)]
//! What the currents cost on a board of 5,000 parts and 50,000 segments with ground poured on both layers (ignored: a
//! measurement, run by hand with `cargo gc nextest run -p zap-build --release --run-ignored only --no-capture
//! --test currents_perf`).

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_geom::board::current::Currents;
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_rules::drc::measure::Laid;
use zap_test::designs::{Shape, routed};

#[test]
#[ignore = "measurement"]
fn the_currents_of_a_board_of_5000_parts() {
    let design = routed(&Shape {
        blocks: 132,
        files: 16,
        channels: 8,
    });
    let mut world = MemoryWorld::builder().file("zap.toml", "[package]\nname = \"bench\"\n");
    for (path, text) in &design.files {
        // Every sensor draws, and a header brings the supply in.
        let text = text
            .replace(
                "  port addr: Net\n}",
                "  port addr: Net\n  require(pwr.vcc, current: <= 2mA)\n}",
            )
            .replace(
                "use std::electrical::Net\nuse std::iface",
                "use std::electrical::{Net, require}\nuse std::iface",
            )
            .replace(
                "  let mcu = Mcu()",
                "  let j_in = PinHeader(n: 2, i_rated: 10A) { pin: [pwr.vcc, pwr.gnd] }\n  let mcu = Mcu()",
            )
            .replacen(
                "use ./parts",
                "use std::connector::PinHeader\nuse ./parts",
                usize::from(path == "main.zap"),
            );
        world = world.file(path, text);
    }
    measure(world.build().unwrap(), design.root);
}

#[test]
#[ignore = "measurement"]
fn the_currents_of_the_sensor_node() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let mut world = MemoryWorld::builder();
    for path in [
        "zap.toml",
        "src/contexts.zap",
        "src/led_bar.zap",
        "src/led_bar.pcb.zap",
        "src/main.zap",
        "src/main.pcb.zap",
        "src/main.sch.zap",
    ] {
        world = world.file(path, std::fs::read_to_string(dir.join(path)).unwrap());
    }
    measure(world.build().unwrap(), "src/main.zap");
}

/// Time that passed, and time this thread was on a processor: on a machine with other work only the second says what a
/// step costs.
#[derive(Clone, Copy)]
struct Clock(Instant, u64);

impl Clock {
    fn on_processor() -> u64 {
        let known = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
        known
            .split(' ')
            .next()
            .and_then(|ns| ns.parse().ok())
            .unwrap_or(0)
    }

    fn start() -> Clock {
        Clock(Instant::now(), Clock::on_processor())
    }

    fn told(self) -> String {
        let cpu = (Clock::on_processor() - self.1) as f64 / 1e6;
        format!(
            "{:.0} ms, {cpu:.0} ms of them on a processor",
            self.0.elapsed().as_secs_f64() * 1e3
        )
    }
}

/// Builds the design and tells what each step of it takes.
fn measure(world: MemoryWorld, main: &str) {
    let world = ProjectWorld::new(world, embedded());
    let root = world.resolve(&Root::Project, &VPath::new(main).unwrap()).unwrap();
    let options = BuildOptions {
        fallback_target: Some(&JLCPCB_STANDARD_2L),
        ..BuildOptions::default()
    };
    let build = Build::new(Arc::new(world), root, options);
    let ms = |since: Clock| since.told();
    let start = Clock::start();
    let e = build.elaborated();
    let first = e.diagnostics.iter().find(|d| d.is_error());
    assert!(first.is_none(), "{first:?}");
    eprintln!("design {}", ms(start));
    let start = Clock::start();
    let board = &build.layout().board;
    eprintln!("board {}", ms(start));
    let start = Clock::start();
    build.drc().expect("rules");
    eprintln!("all rules, with the currents {}", ms(start));
    let laid = Laid::new(&e.design, board, &e.layout, &build.setup().footprints);
    for rail in build.rails() {
        let start = Clock::start();
        let drop = laid.flow(&rail.flow);
        let mv = drop.pins.iter().filter_map(|p| p.nv).max().unwrap_or(0) as f64 * 1e-6;
        let warmest = drop.conductors.first().map_or(0, |c| c.rise_mk);
        let draws = rail.flow.cases.iter().flatten().map(|d| d.ua).max();
        eprintln!("  at most {draws:?} µA at a pin, {mv:.2} mV lost, {warmest} mK warmer");
        eprintln!(
            "{}: {} cases, {} pins, {} conductors, {}, solved: {}",
            rail.flow.net,
            rail.flow.cases.len(),
            drop.pins.len(),
            drop.conductors.len(),
            ms(start),
            drop.solved
        );
    }
}
