// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The design rules, written in Zap (`std/layout/drc.zap`), over boards that are laid out: against the
//! expectations of `spec/corpus`, whose own test has no board, and against the places recorded for the boards of `drc`, `stackups` and `sensor_node`.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use zap_base::diag::Diagnostic;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions, Checks};
use zap_geom::board::measure::{Measure, Measured, Slits};
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_rules::drc::measure::Laid;
use zap_rules::drc::work::{self, Work};
use zap_test::{CASE_PATH, Case, Outcome, Recorded, check_outcome, discover};

/// The codes that need a board. Whether a waiver covers something is known once all rules have run.
const AREAS: [&str; 12] = [
    "drc.",
    "assembly.",
    "board.",
    "house.",
    "waive.unused",
    "via.",
    "mech.",
    "bend.",
    "fab.stiffener",
    "si.",
    "pdn.",
    "spacing.",
];

fn build(case: &Case) -> (Build, ProjectWorld<MemoryWorld>) {
    build_in(case, "")
}

/// The case in a project whose manifest says `more` about its package.
fn build_in(case: &Case, more: &str) -> (Build, ProjectWorld<MemoryWorld>) {
    let manifest = format!("[package]\nname = \"case\"\n{more}");
    let mut builder = MemoryWorld::builder().file("zap.toml", manifest);
    for (path, text) in case.all_files() {
        builder = builder.file(path.to_owned(), text.to_owned());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(CASE_PATH).unwrap())
        .unwrap();
    let options = BuildOptions {
        fallback_target: Some(&JLCPCB_STANDARD_2L),
        ..BuildOptions::default()
    };
    (Build::new(Arc::new(world.clone()), root, options), world)
}

fn cases() -> Vec<(String, Case)> {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let files = discover(&spec).0;
    let named = files.into_iter().flat_map(|f| {
        let stem = f.stem().to_owned();
        f.cases
            .into_iter()
            .map(move |c| (format!("{stem}::{}", c.name), c))
    });
    named.collect()
}

fn has_board(case: &Case) -> bool {
    case.all_files()
        .iter()
        .any(|(_, text)| text.contains("board_outline("))
}

#[test]
fn the_corpus_gets_the_findings_it_expects() {
    let mut wrong = Vec::new();
    let mut expected = 0;
    for (name, mut case) in cases() {
        // Where an xSignal goes is found without a board.
        // The copper of the cases about spacing hangs on nothing, which other rules mind.
        let areas = if name.starts_with("spacing::") {
            &["spacing."][..]
        } else {
            &AREAS[..]
        };
        let ours = |code: &str| code != "si.no_path" && areas.iter().any(|a| code.starts_with(a));
        case.expectations.retain(|e| ours(&e.code));
        for file in &mut case.files {
            file.expectations.retain(|e| ours(&e.code));
        }
        let count = case.expectations.len() + case.files.iter().map(|f| f.expectations.len()).sum::<usize>();
        // A case that is called ok and leaves its nets to the router has no net open.
        let is_routed = has_board(&case) && case.all_files().iter().any(|(_, t)| t.contains("route(all"));
        let is_told = name.starts_with("drc::") || name.ends_with("::ok") && is_routed;
        if count == 0 && !is_told {
            continue;
        }
        expected += count;
        let (build, world) = build(&case);
        let analysis = build.analysis(Checks::All);
        // The front end has a test of its own; an error there says why a board is missing here.
        let mut found: Vec<Diagnostic> = analysis
            .diagnostics
            .iter()
            .filter(|d| ours(d.code.as_str()))
            .cloned()
            .collect();

        // Said of a connector whose signals have no stated voltage, which many cases have and none of them is about.
        let is_about_spacing = name.starts_with("spacing::");
        found.retain(|d| is_about_spacing || d.code.as_str() != "spacing.unknown");
        let mut outcome = Outcome::new(found);
        for (path, _) in case.all_files() {
            let id = world.resolve(&Root::Project, &VPath::new(path).unwrap()).unwrap();
            outcome = outcome.with_file(path, id);
        }
        wrong.extend(
            check_outcome(&case, &name, &outcome)
                .into_iter()
                .map(|m| format!("{name}: {m}")),
        );
    }
    assert!(expected > 15, "only {expected} expectations");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Only the main file of a project has pins. Without any there, the board is the same as that of another root file.
#[test]
fn a_root_beside_the_main_file_gets_the_board_of_the_main_file() {
    let mut differ = Vec::new();
    let mut boards = 0;
    for (name, case) in cases() {
        let (beside, _) = build(&case);
        if !beside.elaborated().elaborated {
            continue;
        }
        let (main, _) = build_in(&case, &format!("main = \"{CASE_PATH}\"\n"));
        assert!(main.pins().is_some() && beside.pins().is_none(), "{name}");
        boards += 1;
        let (a, b) = (main.layout(), beside.layout());
        if a.board != b.board || a.solution != b.solution {
            differ.push(name);
        }
    }
    assert!(boards > 100, "only {boards} boards");
    assert!(differ.is_empty(), "{differ:#?}");
}
/// The cases whose findings are recorded with their places, which the corpus does not say.
fn is_recorded(name: &str) -> bool {
    ["drc::", "stackups::", "sensor_node::"]
        .iter()
        .any(|f| name.starts_with(f))
}

/// What a waiver with `min` compares: these findings say how much there is.
const WITH_GAP: [&str; 11] = [
    "drc.clearance",
    "drc.hole_clearance",
    "drc.short",
    "drc.hole_to_hole",
    "drc.edge_clearance",
    "drc.mask_sliver",
    "drc.drill",
    "drc.annular_ring",
    "drc.silk_width",
    "drc.silk_over_pad",
    "drc.below_target",
];

#[test]
fn an_overlap_tells_where_there_is_room() {
    let found = cases().into_iter().find(|(name, _)| name == "drc::courtyards");
    let case = found.expect("the case").1;
    let (built, _) = build(&case);
    let findings = &built.analysis(Checks::All).diagnostics;
    let overlap = findings
        .iter()
        .find(|d| d.code.as_str() == "drc.courtyard_overlap");
    let hints = &overlap.expect("the finding").hints;
    // Between the two others there is none; beside them on the other side of the board does not count.
    let room = "`b` as it is turned has room at `(3mm, -4.5mm)`";
    assert!(hints.iter().any(|h| h == room), "{hints:?}");
}

#[test]
fn findings_say_how_much_there_is() {
    let mut seen = std::collections::BTreeSet::new();
    for (name, case) in cases() {
        if !name.starts_with("drc::") {
            continue;
        }
        let (build, _) = build(&case);
        for v in &build.drc().expect("a target").violations {
            if WITH_GAP.contains(&v.code.as_str()) {
                assert!(v.gap.is_some(), "{name}: {v:?}");
                assert!(
                    v.diagnostic().args.iter().any(|a| &*a.name == "gap"),
                    "{name}: {v:?}"
                );
                seen.insert(v.code.as_str());
            }
        }
    }
    assert_eq!(seen.len(), WITH_GAP.len(), "{seen:?}");
}

#[test]
fn findings_are_where_they_were() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/recorded/rules.corpus.txt");
    let mut out = Recorded::new(path);
    for (name, case) in cases() {
        if !is_recorded(&name) || !has_board(&case) {
            continue;
        }
        let (build, _) = build(&case);
        let Some(drc) = build.drc() else { continue };
        out.add(&name, format_args!("{} findings", drc.violations.len()));
        for v in &drc.violations {
            let at = v.at.map_or_else(
                || "a statement".to_owned(),
                |r| format!("({}, {})..({}, {})", r.min.x.0, r.min.y.0, r.max.x.0, r.max.y.0),
            );
            let layer = v.layer.as_deref().unwrap_or("-");
            let what = format!("{} at {at} on {layer} of {}", v.code.as_str(), v.nets.join(", "));
            out.add(&format!("{name} {what}"), format_args!("{:?}", v.severity));
        }
    }
    out.assert();
}

/// What this thread computed so far: the rules run on one thread, and what others compute meanwhile does not count.
fn cpu_time() -> Duration {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").expect("a Linux kernel");
    Duration::from_nanos(stat.split(' ').next().unwrap().parse().unwrap())
}

/// How long each measuring function takes and what it does, to see where the time goes.
fn parts(build: &Build) -> Vec<String> {
    let (e, t) = (build.elaborated(), build.target().expect("a target"));
    let laid = Laid::new(
        &e.design,
        &build.layout().board,
        &e.layout,
        &build.setup().footprints,
    );
    let measures = [
        // The first one also collects what is on the board.
        Measure::EmptyZones,
        Measure::RinglessVias,
        Measure::CopperGaps {
            below: t.min_clearance,
        },
        Measure::NarrowCopper { below: t.min_track },
        Measure::HoleGaps {
            below: t.min_hole_to_hole,
            vias: t.min_via_hole_to_hole,
        },
        Measure::HoleCopper {
            below: t.min_hole_to_copper,
        },
        Measure::EdgeGaps {
            below: t.min_edge_clearance,
        },
        Measure::MaskGaps {
            below: t.min_mask_sliver,
        },
        Measure::ThinSilk {
            below: t.min_silk_width,
        },
        Measure::SilkOnMask {
            below: t.min_silk_to_pad,
        },
        Measure::Slits {
            of: Slits::Copper,
            below: t.min_clearance,
        },
        Measure::Slits {
            of: Slits::Mask,
            below: t.min_mask_sliver,
        },
        Measure::Slits {
            of: Slits::Silk,
            below: t.min_silk_gap,
        },
        Measure::CourtyardOverlaps,
        Measure::OpenNets,
        Measure::LooseEnds,
        Measure::TooClose,
    ];
    let timed = measures.into_iter().map(|m| {
        let (start, before) = (cpu_time(), work::done());
        let found = laid.spots(m).len();
        let time = cpu_time() - start;
        format!("{m:?}: {time:?}, {found} found, {:?}", work::done() - before)
    });
    timed.collect()
}

fn sensor_node() -> Case {
    let found = cases().into_iter().find(|(name, _)| name == "sensor_node::ok");
    found.expect("the case").1
}

/// What the rules may do on the sensor node: a tenth more than they do. A time depends on the machine and on what else
/// runs there; these numbers are the same everywhere, so this test is in the gate and the one that measures time is not.
/// Who needs more for a new rule raises them, and measures the time that goes with it.
const WORK: Work = Work {
    corners: 110_000,
    pairs: 530_000,
    pixels: 4_250_000,
    entries: 24_000_000,
};

#[test]
fn the_sensor_node_is_judged_with_little_work() {
    let (build, _) = build(&sensor_node());
    build.layout();
    build.setup();
    let before = work::done();
    assert!(build.drc().is_some());
    let done = work::done() - before;
    let is_within = done.corners <= WORK.corners
        && done.pairs <= WORK.pairs
        && done.pixels <= WORK.pixels
        && done.entries <= WORK.entries;
    assert!(is_within, "{done:?} of {WORK:?}\n{}", parts(&build).join("\n"));
}

/// What the rules may take after an edit, so that the editor can show them with it. They take about 100 ms, half of it for
/// the currents through the copper. CPU time grows as well when more runs than the machine has
/// cores: up to 150 ms were seen then, which says nothing about the rules.
const BUDGET: Duration = Duration::from_millis(120);

/// A time only says something about an optimized build: `cargo nextest run --release -p zap-build --run-ignored only`.
#[test]
#[ignore = "measures time; run it in a release build"]
#[allow(clippy::print_stdout, reason = "its result is what it prints")]
fn the_sensor_node_is_judged_in_time() {
    let case = sensor_node();
    let (first, _) = build(&case);
    let layout = Arc::clone(first.layout());
    let mut times: Vec<Duration> = (0..9)
        .map(|_| {
            let (build, _) = build(&case);
            build.elaborated();
            build.adopt(Arc::clone(&layout));
            build.setup();
            let start = cpu_time();
            let found = build.drc().expect("a target").violations.len();
            let time = cpu_time() - start;
            assert_eq!(found, first.drc().expect("a target").violations.len());
            time
        })
        .collect();
    times.sort();
    println!("design rules of the sensor node: {times:?}");
    println!("{}", parts(&first).join("\n"));
    assert!(times[4] <= BUDGET, "median {:?}", times[4]);
}
