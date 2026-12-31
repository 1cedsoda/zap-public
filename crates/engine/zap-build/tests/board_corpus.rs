// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What the corpus expects of a laid-out board and of a project's lock, code by code: the runner of
//! `zap-lang` has neither and leaves these to this one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use zap_base::diag::LineIndex;
use zap_base::num::Point2;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions, Checks};
use zap_geom::board::relation::{Judge, rule_text, tracks};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_test::{CASE_PATH, Case, discover};

/// The findings of the layout and of the lock with its numbers, a prefix each.
const AREAS: &[&str] = &[
    "route.",
    "moved.stale",
    "designator.",
    "layout.relation",
    "layout.room",
];

fn is_ours(code: &str) -> bool {
    AREAS.iter().any(|area| code.starts_with(area))
}

/// The cases of the relations also say where there is no finding: `solved` is what the placer has to bring about.
const RELATIONS: &str = "relations";
/// Every expectation of ours as `path:line code`.
fn expected(case: &Case) -> Vec<String> {
    let main = (CASE_PATH, &case.expectations);
    let files = case.files.iter().map(|f| (f.path.as_str(), &f.expectations));
    let mut out: Vec<String> = std::iter::once(main)
        .chain(files)
        .flat_map(|(path, expectations)| expectations.iter().map(move |e| (path, e)))
        .filter(|(_, e)| is_ours(&e.code))
        .map(|(path, e)| format!("{path}:{} {}", e.line, e.code))
        .collect();
    out.sort();
    out
}

fn built(case: &Case) -> Build {
    let manifest = format!("[package]\nname = \"case\"\nmain = \"{CASE_PATH}\"\n");
    let mut builder = MemoryWorld::builder().file("zap.toml", manifest);
    for (path, text) in case
        .all_files()
        .into_iter()
        .filter(|(path, _)| *path != "zap.toml")
    {
        builder = builder.file(path.to_owned(), text.to_owned());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), stdlib::embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(CASE_PATH).unwrap())
        .unwrap();
    Build::new(Arc::new(world), root, BuildOptions::default())
}

fn found(case: &Case) -> Vec<String> {
    let build = built(case);
    let of_board = &build.layout().solution.diagnostics;
    let mut out: Vec<String> = build
        .analysis(Checks::All)
        .diagnostics
        .iter()
        .chain(of_board)
        .filter(|d| is_ours(d.code.as_str()))
        .map(|d| {
            let path = build.world().path(d.span.file).expect("a file").path.to_string();
            let source = build.world().source(d.span.file).expect("a text");
            let line = LineIndex::new(source.text()).line_col(d.span.start).line + 1;
            format!("{path}:{line} {}", d.code.as_str())
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

#[test]
fn the_board_says_what_the_corpus_expects() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let (files, failures) = discover(&spec);
    assert!(failures.is_empty() && !files.is_empty());
    let cases = files
        .iter()
        .flat_map(|f| f.cases.iter().map(move |c| (f.stem(), c)));
    let ours: Vec<_> = cases
        .filter(|(file, case)| *file == RELATIONS || !expected(case).is_empty())
        .collect();
    assert!(!ours.is_empty(), "no case expects anything of a board");
    let mut wrong = String::new();
    for (file, case) in ours {
        let (mut found, expected) = (found(case), expected(case));
        if expected.is_empty() {
            // Such a case is there for its relations; what a route or a profile lacks belongs to other cases.
            found.retain(|l| l.ends_with(" layout.relation"));
        }
        for line in found.iter().filter(|l| !expected.contains(l)) {
            wrong += &format!("{file}::{} + {line}\n", case.name);
        }
        for line in expected.iter().filter(|l| !found.contains(l)) {
            wrong += &format!("{file}::{} - {line}\n", case.name);
        }
    }
    assert!(wrong.is_empty(), "not expected (+) and missing (-):\n{wrong}");
}

/// No finding means that a relation holds, not that nobody looked: every rule of the cases has a verdict, the ones that
/// the placer meets and the ones that stated poses do not.
#[test]
fn every_relation_is_judged_in_a_solved_and_in_an_unmet_case() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let files = discover(&spec).0;
    let file = files.iter().find(|f| f.stem() == RELATIONS).expect("the cases");
    let mut kinds: Vec<Vec<String>> = Vec::new();
    for (names, holds) in [(&["solved", "arranged"][..], true), (&["unmet"], false)] {
        let mut seen = Vec::new();
        for name in names {
            let case = file.cases.iter().find(|c| c.name == *name).expect("the case");
            let build = built(case);
            let e = build.elaborated();
            let judge = Judge::new(
                &e.design,
                &build.setup().footprints,
                &build.layout().board.placements,
            );
            for constraint in &e.layout.constraints {
                let text = rule_text(&constraint.rule);
                let verdict = judge
                    .judge(constraint)
                    .unwrap_or_else(|| panic!("{name}: {text} has no verdict"));
                // The bounds of one relation may be two rules, of which one is met.
                assert!(!holds || verdict.holds, "{name}: {text}: {}", verdict.said);
                seen.push(text.split(['(', ' ']).next().unwrap_or("").to_owned());
            }
        }
        seen.sort();
        seen.dedup();
        kinds.push(seen);
    }
    assert!(kinds[0].len() > 15, "{kinds:?}");
    assert_eq!(kinds[0], kinds[1], "a relation is in one of the cases only");
}

/// The router keeps relations that the way it takes without them breaks.
#[test]
fn the_search_keeps_what_its_ways_break_otherwise() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let files = discover(&spec).0;
    let file = files.iter().find(|f| f.stem() == RELATIONS).expect("the cases");
    let case = file
        .cases
        .iter()
        .find(|c| c.name == "tracks_searched")
        .expect("the case");
    let free = {
        let mut free = case.clone();
        let is_other = |l: &&str| {
            let kinds = ["no_cross", "apart", "clearance", "inside", "outside", "follow"];
            !kinds.iter().any(|k| l.starts_with(&format!("{k}(")))
        };
        for file in &mut free.files {
            file.text = file.text.lines().filter(is_other).collect::<Vec<_>>().join("\n");
        }
        built(&free)
    };
    let kept = built(case);
    let e = kept.elaborated();
    let relations = &e.layout.track_relations;
    assert_eq!(relations.len(), 6);
    assert!(free.elaborated().layout.track_relations.is_empty());
    for (build, holds) in [(&kept, true), (&free, false)] {
        let board = &build.layout().board;
        let judge = Judge::new(&e.design, &kept.setup().footprints, &board.placements);
        let judge = judge.on_board(board, &e.layout);
        for relation in relations {
            let text = tracks::text(&relation.rule);
            let verdict = judge
                .judge_tracks(relation)
                .unwrap_or_else(|| panic!("{text} has no verdict"));
            assert_eq!(verdict.holds, holds, "{text}: {}", verdict.said);
        }
    }
}

/// The same for the relations of tracks, which are judged on the copper: each kind holds in one case and not in the other.
#[test]
fn every_relation_of_tracks_is_judged_where_it_holds_and_where_it_does_not() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let files = discover(&spec).0;
    let file = files.iter().find(|f| f.stem() == RELATIONS).expect("the cases");
    let mut kinds: Vec<Vec<String>> = Vec::new();
    for (name, holds) in [("tracks", true), ("tracks_unmet", false)] {
        let case = file.cases.iter().find(|c| c.name == name).expect("the case");
        let build = built(case);
        let e = build.elaborated();
        let board = &build.layout().board;
        let judge = Judge::new(&e.design, &build.setup().footprints, &board.placements);
        let judge = judge.on_board(board, &e.layout);
        let mut seen = Vec::new();
        for relation in &e.layout.track_relations {
            let text = tracks::text(&relation.rule);
            let verdict = judge
                .judge_tracks(relation)
                .unwrap_or_else(|| panic!("{name}: {text} has no verdict"));
            assert_eq!(verdict.holds, holds, "{name}: {text}: {}", verdict.said);
            seen.push(text.split(['(', ' ']).next().unwrap_or("").to_owned());
        }
        // What a finding advises is for a user, who does not know our plan.
        let found = tracks::findings(&e.design, &e.layout, board, &build.setup().footprints);
        assert_eq!(found.is_empty(), holds, "{name}: {found:?}");
        for hint in found.iter().flat_map(|d| &d.hints) {
            let words = hint.split(|c: char| !c.is_ascii_alphanumeric());
            let mut plan = words.filter_map(|w| w.strip_prefix('W'));
            assert!(plan.all(|n| n.parse::<u32>().is_err()), "{hint}");
        }
        seen.sort();
        seen.dedup();
        kinds.push(seen);
    }
    assert!(kinds[0].len() > 15, "{kinds:?}");
    let only: Vec<_> = kinds[1].iter().filter(|k| !kinds[0].contains(k)).collect();
    assert!(only.is_empty(), "{only:?} are not met anywhere");
}

/// Teardrops, fences and stitching follow from the board: the same each time, and a further track takes away what is in
/// its way and changes nothing else.
#[test]
fn a_new_track_changes_only_the_generated_copper_beside_it() {
    use zap_geom::board::Board;
    use zap_geom::board::copper::{CopperGeometry, LaidBy};

    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let files = discover(&spec).0;
    let file = files.iter().find(|f| f.stem() == "generated").expect("the cases");
    let case = file.cases.iter().find(|c| c.name == "ok").expect("the case");
    let generated = |board: &Board| -> (BTreeSet<Point2>, BTreeMap<String, Point2>) {
        let vias = board.vias.iter().filter(|v| v.by.is_generated()).map(|v| v.at);
        let drops = board.copper.iter().filter(|c| c.by.is_generated());
        let drops = drops.filter_map(|c| match &c.geometry {
            CopperGeometry::Area(shape) => Some((format!("{} {shape:?}", c.layer), shape.bbox()?.min)),
            CopperGeometry::Track { .. } => None,
        });
        (vias.collect(), drops.collect())
    };
    let before = built(case);
    let board = &before.layout().board;
    let (vias, drops) = generated(board);
    assert_eq!(drops.len(), 2, "one at each end of the feed");
    let of = |index: usize| {
        let all = board.vias.iter();
        all.filter(|v| v.by == LaidBy::Generated(index)).count()
    };
    assert!((1..4).all(|index| of(index) > 20), "{:?}", [of(1), of(2), of(3)]);
    let again = built(case);
    assert_eq!(again.layout().board.copper, board.copper);
    assert_eq!(again.layout().board.vias, board.vias);

    let mut more = case.clone();
    let layout = more.files.last_mut().expect("the layout");
    layout.text.push_str("\nlet new = track([t[0].p, t[1].p], width: 0.2mm, path: [node(id: \"n\", at: (4mm, 12mm)), via(id: \"v\", at: (4mm, 11.5mm)), via(id: \"w\", at: (4mm, 8.5mm), span: (bottom, top)), node(id: \"m\", at: (4mm, 8mm))])\n");
    let after = built(&more);
    let (fewer, others) = generated(&after.layout().board);
    let is_near = |p: &Point2| (p.x.0 - 4_000_000).abs() < 1_000_000;
    let gone: Vec<&Point2> = vias.difference(&fewer).collect();
    assert!(!gone.is_empty() && gone.iter().all(|p| is_near(p)), "{gone:?}");
    assert!(fewer.is_subset(&vias), "a via that was not there");
    assert!(drops.keys().all(|d| others.contains_key(d)));
    let new: Vec<_> = others.iter().filter(|(d, _)| !drops.contains_key(*d)).collect();
    assert!(
        !new.is_empty() && new.iter().all(|(_, at)| is_near(at)),
        "{new:?}"
    );
}
