use std::collections::{BTreeMap, BTreeSet};
use std::path::Path as FsPath;
use std::sync::Arc;

use zap_base::num::Decimal;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_lang::query::settle::{Chosen, Says};
use zap_solvers::solver::{Ask, Bounds, State};
use zap_solvers::supply::snapshot::PriceBreak;
use zap_solvers::supply::{Lifecycle, Lock, Offer, Snapshot, Supply};

use super::Selection;
use crate::supply::{LockRequest, NewLock};
use crate::{Build, BuildOptions, Checks};

mod groups;
mod lifecycle;
mod second_sources;

const SNAPSHOT: &str = "supply/2026-12-16.json";
const SELECT: &str = "zap.lock/select/Main.toml";
const PARTS: &str = "zap.lock/parts.toml";

const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::package::*

module Main(low: Resistance = 10kΩ) {
  net a
  net b
  net c
  let r1 = Resistor(value: 10kΩ ± 5%, package: Chip(I0402)) { a: a, b: b }
  let r2 = Resistor(value: low ± 5%, package: Chip(I0402)) { a: b, b: c }
}
";

const ASSERTION: &str = "  assert c1.v_rated >= 20V\n";

/// Two capacitors, one of which has to hold a voltage that no field of it states.
fn asserted() -> String {
    format!(
        "use std::units::*
use std::electrical::Net
use std::passive::*
use std::package::*

module Main(low: Resistance = 10kΩ) {{
  net a
  net b
  let c1 = Capacitor(value: 100nF ± 20%, package: ChipCap(I0402), dielectric: X7R) {{ a: a, b: b }}
  let c2 = Capacitor(value: 100nF ± 20%, package: ChipCap(I0402), dielectric: X7R) {{ a: a, b: b }}
{ASSERTION}}}
"
    )
}
const CONTEXTS: &str = "use std::units::*
use std::build::*
use std::supply::*
use ./main::Main
context Proto {
  root: Main()
  quantity: 10
}
context Series {
  root: Main(low: 20kΩ)
  quantity: 990
}
context Still extends Proto { allow: Frozen }
context Alone extends Proto { quantity: 10 }
let both = campaign([Proto, Series])
";

type Files = BTreeMap<String, String>;

fn project(main: &str) -> Files {
    let manifest = "default_context = \"Proto\"\n[package]\nname = \"divider\"\n";
    [
        ("zap.toml", manifest),
        ("src/main.zap", main),
        ("src/contexts.zap", CONTEXTS),
    ]
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .into()
}

fn offer(sku: &str, mpn: &str, breaks: &[(u64, &str)]) -> Offer {
    Offer {
        layer: String::new(),
        distributor: "JLCPCB".to_owned(),
        sku: sku.to_owned(),
        manufacturer: if mpn.starts_with("GRM") { "Murata" } else { "YAGEO" }.to_owned(),
        mpn: mpn.to_owned(),
        stock: 1_000_000,
        moq: 1,
        currency: "USD".to_owned(),
        price_breaks: breaks
            .iter()
            .map(|(quantity, price)| PriceBreak {
                quantity: *quantity,
                unit_price: Decimal::parse(price).unwrap(),
            })
            .collect(),
        lifecycle: Lifecycle::Active,
        package: "0402".to_owned(),
        attributes: BTreeMap::new(),
    }
}

/// The 5 % parts are cheap, those of 1 % dear.
fn market() -> Snapshot {
    let mut out = Snapshot::new("2026-12-16");
    for (sku, mpn, price) in [
        ("C1", "RC0402JR-0710KL", "0.0010"),
        ("C2", "RC0402FR-0710KL", "0.0100"),
        ("C3", "RC0402JR-0720KL", "0.0010"),
        ("C4", "RC0402FR-0720KL", "0.0100"),
        ("C5", "GRM155R71C104KA88D", "0.0010"),
        ("C6", "GRM155R71E104KA88D", "0.0500"),
    ] {
        // A capacitor is looked up without the letters for its packing.
        let wanted = match mpn.strip_suffix("A88D") {
            Some(kept) => format!("{kept}*"),
            None => mpn.to_owned(),
        };
        out.insert(&wanted, vec![offer(sku, mpn, &[(1, price), (1000, "0.0005")])]);
    }
    out
}

fn build(files: &Files, context: &str) -> Build {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file(path.clone(), text.clone());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), stdlib::embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let options = BuildOptions {
        context: Some(context.to_owned()),
        ..BuildOptions::default()
    };
    let build = Build::new(Arc::new(world), root, options);
    let e = build.elaborated();
    let errors: Vec<_> = e.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(e.elaborated && errors.is_empty(), "{errors:?}");
    build
}

fn request(build: &Build, snapshot: &Snapshot) -> LockRequest {
    LockRequest {
        previous: None,
        supply: Supply::flat(Some((SNAPSHOT.to_owned(), snapshot.clone()))),
        update: None,
        boards: build.production().map_or(1, |p| p.plan_quantity),
        profile: build.selection_profile().unwrap_or_default(),
    }
}

/// `zap lock` in `context` with the offers of `snapshot`, kept in `files`.
fn lock(files: &mut Files, context: &str, snapshot: &Snapshot) -> NewLock {
    files.insert(SNAPSHOT.to_owned(), snapshot.to_json());
    let build = build(files, context);
    let new = build.lock(&request(&build, snapshot)).unwrap().unwrap();
    files.extend(new.writes().unwrap().into_iter().map(|w| (w.path, w.text)));
    new
}

/// The layers the context of `build` states.
fn supplied(build: &Build) -> Supply {
    let (supply, problems) = build.context_supply().unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    supply
}

/// `zap lock` in `context` with the layers it states, kept in `files`.
fn lock_supplied(files: &mut Files, context: &str) -> NewLock {
    let build = build(files, context);
    let request = LockRequest {
        supply: supplied(&build),
        ..request(&build, &market())
    };
    let new = build.lock(&request).unwrap().unwrap();
    files.extend(new.writes().unwrap().into_iter().map(|w| (w.path, w.text)));
    new
}

fn chosen(build: &Build) -> &Selection {
    build.selection().unwrap().as_ref().unwrap()
}

fn parts(lock: &Lock) -> Vec<(&str, &str)> {
    let of = lock.parts.iter();
    of.map(|(path, part)| (path.as_str(), part.mpn.as_str()))
        .collect()
}

/// What a build says about its lock.
fn told(files: &Files, context: &str) -> Vec<(String, bool)> {
    let build = build(files, context);
    let found = &build.analysis(Checks::Design).diagnostics;
    let of = found.iter().filter(|d| {
        ["pin.", "lock.", "parts."]
            .iter()
            .any(|p| d.code.as_str().starts_with(p))
    });
    of.map(|d| (d.code.as_str().to_owned(), d.is_error())).collect()
}

#[test]
fn the_parts_are_pinned_apart_from_the_designators_and_reused() {
    let mut files = project(MAIN);
    assert!(build(&files, "Alone").selection().is_none(), "nobody asked");
    let new = lock(&mut files, "Alone", &market());
    let expected = [("r1", "RC0402JR-0710KL"), ("r2", "RC0402JR-0710KL")];
    assert_eq!(parts(&new.locked.lock), expected);
    assert!(!files[PARTS].contains("R1") && !files[PARTS].contains("RC0402"));
    let mut numbers = files
        .iter()
        .filter(|(path, _)| path.starts_with("zap.lock/designators/"));
    assert!(
        numbers.any(|(_, text)| text.contains("\"R1\"")),
        "{:?}",
        files.keys()
    );

    let next = build(&files, "Alone");
    let selection = chosen(&next);
    assert_eq!(selection.outcome.state, State::Reused);
    assert_eq!(selection.lock.parts, new.locked.lock.parts);
    assert!(told(&files, "Alone").is_empty(), "{:?}", told(&files, "Alone"));
    let before = files.clone();
    lock(&mut files, "Alone", &market());
    assert_eq!(files, before);
}

/// A resistor series of the project, as the manual shows one.
const SERIES: &str = r#"
format = 1
kind = "resistor"
manufacturer = "Acme"
series = "AR"
datasheet = "https://example.com/ar.pdf"
source = "datasheet"
number = "AR{size}{grade}-{value}"
value_code = "letter"

[[size]]
size = "I0402"
power = "62.5m"
v_max = "50"

[[grade]]
code = "J"
tolerance = "0.05"
series = ["E24"]
tcr_ppm = "200"
min = "1"
max = "10M"
"#;

#[test]
fn a_series_of_the_project_is_chosen_from_like_those_that_ship() {
    let mut files = project(MAIN);
    let mut snapshot = market();
    let cheap = Offer {
        manufacturer: "Acme".to_owned(),
        ..offer("C9", "AR0402J-10K", &[(1, "0.0001")])
    };
    snapshot.insert("AR0402J-10K", vec![cheap]);
    let has = |lock: &Lock| lock.parts.values().any(|p| p.mpn == "AR0402J-10K");
    assert!(!has(&lock(&mut files, "Proto", &snapshot).locked.lock));

    let mut files = project(MAIN);
    files.insert("series/acme.toml".to_owned(), SERIES.to_owned());
    assert!(has(&lock(&mut files, "Proto", &snapshot).locked.lock));

    files.insert("series/acme.toml".to_owned(), SERIES.replace("I0402", "I0403"));
    let told = told(&files, "Proto");
    assert!(
        told.iter()
            .any(|(code, is_error)| code == "parts.series" && *is_error),
        "{told:?}"
    );
}

#[test]
fn a_part_that_breaks_an_assertion_is_not_taken() {
    let mut files = project(&asserted());
    let new = lock(&mut files, "Alone", &market());
    assert_eq!(
        parts(&new.locked.lock),
        [("c1", "GRM155R71E104KA88D"), ("c2", "GRM155R71C104KA88D")],
        "{}",
        files[SELECT]
    );
    let excluded = &new.locked.resolved.excluded;
    assert!(
        excluded
            .iter()
            .any(|(item, mpn, _)| item == "c1" && mpn.starts_with("GRM155R71C104K")),
        "{excluded:?}"
    );
}

#[test]
fn a_pinned_part_that_breaks_a_new_assertion_is_an_error() {
    let mut files = project(&asserted().replace(ASSERTION, ""));
    let new = lock(&mut files, "Alone", &market());
    assert_eq!(new.locked.lock.parts["c1"].mpn, "GRM155R71C104KA88D");
    files.insert("src/main.zap".to_owned(), asserted());
    let found = told(&files, "Alone");
    assert_eq!(found, [("lock.violated".to_owned(), true)]);
    // Only the part at fault is chosen again.
    let new = lock(&mut files, "Alone", &market());
    let changed: Vec<&str> = new.locked.changes.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(changed, ["c1"], "{}", files[SELECT]);
    assert!(told(&files, "Alone").is_empty());
}

#[test]
fn a_campaign_chooses_once_for_what_its_contexts_need_together() {
    let mut files = project(MAIN);
    let new = lock(&mut files, "Proto", &market());
    let text = &files[SELECT];
    assert_eq!(text.matches("[[pinned]]").count(), 1, "{text}");
    assert!(text.contains("used_by = [\"Proto\", \"Series\"]"), "{text}");
    assert!(text.contains("boards = \"Proto 10, Series 990\""), "{text}");
    for item in ["\"r1\" = ", "\"Proto:r2\" = ", "\"Series:r2\" = "] {
        assert!(text.contains(item), "{item}: {text}");
    }
    // 1000 pieces of the shared part reach the price break that ten boards alone do not.
    let price = |lock: &Lock| lock.parts["r1"].offer.as_ref().unwrap().unit_price.to_string();
    assert_eq!(price(&new.locked.lock), "0.0005");
    assert_eq!(new.item("r2"), "Proto:r2");

    let series = build(&files, "Series");
    let selection = chosen(&series);
    assert_eq!(selection.outcome.state, State::Reused);
    assert_eq!(
        parts(&selection.lock),
        [("r1", "RC0402JR-0710KL"), ("r2", "RC0402JR-0720KL")]
    );
    let mut alone = project(MAIN);
    assert_eq!(price(&lock(&mut alone, "Alone", &market()).locked.lock), "0.0010");
}

#[test]
fn a_cheaper_part_takes_nothing_over_until_somebody_asks() {
    let mut files = project(MAIN);
    lock(&mut files, "Alone", &market());
    let mut later = market();
    later.date = "2026-12-20".to_owned();
    later.insert(
        "RC0402FR-0710KL",
        vec![offer("C2", "RC0402FR-0710KL", &[(1, "0.0001")])],
    );
    // Other offers: the parts stay, and the lock is written for them.
    let new = lock(&mut files, "Alone", &later);
    assert_eq!(new.selection.outcome.state, State::Solved);
    assert!(new.locked.changes.is_empty(), "{:?}", new.locked.changes);

    let build = build(&files, "Alone");
    let ask = |bounds: Bounds| {
        let found = build.select(&request(&build, &later), &Ask::Fresh(bounds), false);
        found.unwrap().unwrap()
    };
    // One part number more costs more than it saves; for both it pays.
    let one = ask(Bounds::Only(BTreeSet::from(["r2".to_owned()])));
    assert!(one.changes.is_empty(), "{:?}", one.changes);
    let both = ask(Bounds::All);
    assert_eq!(
        parts(&both.lock),
        [("r1", "RC0402FR-0710KL"), ("r2", "RC0402FR-0710KL")]
    );
}

#[test]
fn a_frozen_context_keeps_its_parts() {
    let mut files = project(MAIN);
    lock(&mut files, "Still", &market());
    let _ = files.remove(SELECT);
    lock(&mut files, "Alone", &market());
    assert!(told(&files, "Still").is_empty(), "{:?}", told(&files, "Still"));
    let main = MAIN.replace("low ± 5%", "low ± 1%");
    files.insert("src/main.zap".to_owned(), main);
    let found = told(&files, "Still");
    assert!(found.contains(&("pin.stale".to_owned(), true)), "{found:?}");
    let build = build(&files, "Still");
    let new = build.lock(&request(&build, &market())).unwrap().unwrap();
    assert_eq!(new.selection.outcome.state, State::Stale);
}

#[test]
fn alternates_come_with_the_values_they_put_on_the_board() {
    let mut files = project(MAIN);
    lock(&mut files, "Alone", &market());
    let build = build(&files, "Alone");
    let alternates = build.alternate_values();
    let (mpn, values) = &alternates["r1"][0];
    let is_value = |v: &Chosen| matches!(&v.says, Says::Field { name, .. } if name == "value");
    assert_eq!(mpn, "RC0402FR-0710KL");
    assert!(values.iter().all(|v| v.instance == "r1") && values.iter().any(is_value));
    assert!(build.errors_with(&build.chosen_values()).is_empty());
}

/// The divider with a test over its middle, which the 5 % parts do not hold and one of 1 % does.
fn tested() -> String {
    let main = MAIN
        .replace(
            "use std::electrical::Net\n",
            "use std::electrical::*\nuse std::test::*\n",
        )
        .replace("net a\n", "net a is Supply\n")
        .replace("net c\n", "net c is Return\n");
    format!(
        "{main}test Middle for Main {{
  plan(alternates: true)
  let r = operating_point(supply: [ramp(a, from: 10V, to: 10V, in: 0s)])
  assert r.v(b).min >= 4.8V
}}
module Half() {{
  net a is Supply
  net c is Return
  let r = Resistor(value: 1kΩ) {{ a: a, b: c }}
}}
test Alone for Half {{
  plan(alternates: true)
  let r = operating_point(supply: [ramp(a, from: 1V, to: 1V, in: 0s)])
  assert r.v(a).max <= 2V
}}
"
    )
}

#[test]
fn a_test_runs_with_the_chosen_parts_and_with_each_alternate() {
    use crate::testing::Outcome;

    let mut files = project(&tested());
    lock(&mut files, "Alone", &market());
    let report = build(&files, "Alone").test(None, &|_| true, &[]);
    let runs = &report.tests[0].runs;
    let arguments: Vec<_> = runs.iter().map(|r| r.arguments.clone()).collect();
    let with = |path: &str| vec![(path.to_owned(), "RC0402FR-0710KL".to_owned())];
    assert_eq!(arguments, [vec![], with("r1"), with("r2")], "{report:#?}");
    let outcomes: Vec<Outcome> = runs.iter().map(|r| r.outcome).collect();
    assert_ne!(outcomes[0], Outcome::Passed, "{report:#?}");
    assert_eq!(outcomes[1..], [Outcome::Passed, Outcome::Passed], "{report:#?}");

    // Parts are chosen for the root only.
    let half = &report.tests[1];
    assert_eq!(half.outcome, Outcome::NotRun);
    assert!(half.findings[0].message.contains("not for `Half` alone"));

    files.remove(SELECT);
    let report = build(&files, "Alone").test(None, &|name| name == "Middle", &[]);
    let found = &report.tests[0].findings;
    assert_eq!(found[0].code.as_str(), "test.invalid");
    assert!(
        found[0].message.contains("no part of this context has one"),
        "{found:?}"
    );
}

#[test]
fn a_test_has_the_arguments_of_the_context() {
    use crate::testing::Outcome;

    let main = tested().replace("  plan(alternates: true)\n", "");
    let files = project(&main);
    // 10 kΩ over 20 kΩ: two thirds of 10 V.
    let run = |context: &str| build(&files, context).test(None, &|name| name == "Middle", &[]);
    assert_eq!(run("Series").tests[0].outcome, Outcome::Passed);
    assert_ne!(run("Proto").tests[0].outcome, Outcome::Passed);
}

#[test]
fn a_moved_part_keeps_what_was_chosen() {
    let mut files = project(MAIN);
    lock(&mut files, "Proto", &market());
    let main = MAIN
        .replace("let r2", "let low_side")
        .replace("  net a\n", "  moved r2 -> low_side\n  net a\n");
    files.insert("src/main.zap".to_owned(), main);
    let next = build(&files, "Series");
    assert_eq!(chosen(&next).lock.parts["low_side"].mpn, "RC0402JR-0720KL");
    let new = lock(&mut files, "Series", &market());
    assert!(new.locked.changes.is_empty(), "{:?}", new.locked.changes);
    let text = &files[SELECT];
    assert!(
        text.contains("\"Series:low_side\" = ") && !text.contains("r2\" = "),
        "{text}"
    );
}

/// The campaign with `supply` in one context and a shelf before it in the other, which has `stock` pieces of the
/// resistor both want.
fn shelved(supply: &str, stock: u64) -> Files {
    let mut files = project(MAIN);
    let contexts = CONTEXTS
        .replace(
            "  quantity: 10\n",
            &format!("  quantity: 10\n  supply: {supply}\n"),
        )
        .replace(
            "  quantity: 990\n",
            "  quantity: 990\n  supply: [shelf(\"lab\"), jlcpcb]\n",
        );
    files.insert("src/contexts.zap".to_owned(), contexts);
    let mut shelf = Snapshot::new("2026-12-18");
    let here = Offer {
        distributor: String::new(),
        stock,
        ..offer("", "RC0402JR-0710KL", &[])
    };
    shelf.insert("RC0402JR-0710KL", vec![here]);
    files.insert("supply/jlcpcb/2026-12-16.json".to_owned(), market().to_json());
    files.insert("supply/shelf/lab/2026-12-18.json".to_owned(), shelf.to_json());
    files
}

#[test]
fn contexts_share_what_a_shelf_has() {
    let mut files = shelved("[shelf(\"lab\"), jlcpcb]", 900);
    lock_supplied(&mut files, "Proto");
    let of = |context: &str| {
        let build = build(&files, context);
        let lock = &chosen(&build).lock;
        let on_hand: u64 = lock.parts.values().flat_map(|p| p.shelves.values()).sum();
        (on_hand, lock.pooled["r1"])
    };
    let (proto, series) = (of("Proto"), of("Series"));
    assert_eq!(proto.0 + series.0, 900, "{}", files[SELECT]);
    assert_eq!((proto.1, series.1), (110, 110), "the rest is bought together");

    // The same shelf with fewer pieces than were given away.
    let few = shelved("[shelf(\"lab\"), jlcpcb]", 300);
    let shelf = "supply/shelf/lab/2026-12-18.json";
    files.insert(shelf.to_owned(), few[shelf].clone());
    let found = told(&files, "Series");
    assert!(
        !found.is_empty() && found.iter().all(|f| *f == ("lock.stale".to_owned(), false)),
        "{found:?}"
    );
}

#[test]
fn a_campaign_reads_back_the_layers_of_all_its_contexts() {
    let mut files = shelved("[jlcpcb]", 5000);

    let mut other = files.clone();
    lock_supplied(&mut other, "Series");
    lock_supplied(&mut files, "Proto");
    assert_eq!(files[SELECT], other[SELECT], "whoever asks");
    assert!(files[SELECT].contains("\"layer shelf/lab\" = \"supply/shelf/lab/2026-12-18.json"));

    let from = |context: &str| {
        let build = build(&files, context);
        let selection = chosen(&build);
        assert_eq!(selection.outcome.state, State::Reused, "{context}");
        assert_eq!(selection.lock.layers.len(), 2);
        let part = &selection.lock.parts["r1"];
        (part.shelves.clone(), part.offer.as_ref().map(|o| o.layer.clone()))
    };
    assert_eq!(from("Proto"), (BTreeMap::new(), Some("jlcpcb".to_owned())));
    assert_eq!(
        from("Series"),
        (BTreeMap::from([("shelf/lab".to_owned(), 990)]), None)
    );
    assert!(told(&files, "Series").is_empty(), "{:?}", told(&files, "Series"));

    let without = files["src/contexts.zap"].replace("shelf(\"lab\"), ", "");
    files.insert("src/contexts.zap".to_owned(), without);
    assert_eq!(told(&files, "Proto"), [("pin.stale".to_owned(), false)]);
}
#[test]
fn the_pinned_parts_of_the_sensor_node_are_those_chosen_from_nothing() {
    let root = FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let example = root.join("examples/sensor-node");
    let mut files = Files::new();
    for dir in [
        "",
        "src",
        "supply/jlcpcb",
        "zap.lock",
        "zap.lock/designators",
        "zap.lock/select",
    ] {
        let Ok(entries) = std::fs::read_dir(example.join(dir)) else {
            continue;
        };
        for path in entries.map(|e| e.unwrap().path()).filter(|p| p.is_file()) {
            let name = path.strip_prefix(&example).unwrap().to_str().unwrap().to_owned();
            files.insert(name, std::fs::read_to_string(&path).unwrap());
        }
    }
    let parts_of = |lock: &Lock| -> BTreeMap<_, _> {
        let of = lock.parts.iter().map(|(path, p)| {
            let offer = p
                .offer
                .as_ref()
                .map(|o| (o.sku.clone(), o.unit_price.to_string()));
            (path.clone(), (p.manufacturer.clone(), p.mpn.clone(), offer))
        });
        of.collect()
    };
    let pinned = build(&files, "Proto");
    assert_eq!(
        chosen(&pinned).outcome.state,
        State::Reused,
        "{:?}",
        told(&files, "Proto")
    );
    let listed = parts_of(&chosen(&pinned).lock);
    assert!(listed.len() > 30, "{listed:?}");

    // A choice from nothing comes to the same.
    let request = LockRequest {
        supply: supplied(&pinned),
        ..request(&pinned, &market())
    };
    let fresh = pinned.select(&request, &Ask::Fresh(Bounds::All), false);
    assert_eq!(parts_of(&fresh.unwrap().unwrap().lock), listed);
}
