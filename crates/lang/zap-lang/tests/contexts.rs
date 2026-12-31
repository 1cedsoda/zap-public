// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Contexts (spec chapter 10): what they inherit, what they set, and what a part that is not fitted leaves behind.

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::footprint::Options;
use zap_lang::facts::lower;
use zap_lang::facts::production::{self, ChangeClass, LibraryLayer, StageKind, Stock, SupplyLayer};
use zap_lang::operating::solve;
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::context::{self, named};
use zap_lang::query::design::{Design, build_in, diagnostics};
use zap_lang::query::world::World as Values;
use zap_lang::{Checked, check};

const USES: &str = "use std::units::*\nuse std::electrical::*\nuse std::passive::*\nuse std::build::*\n\
                    use std::production::*\nuse std::supply::*\nuse std::fab::*\nuse std::i18n::*\n";

fn checked(files: &[(&str, &str)], root: &str) -> Checked {
    let mut world = MemoryWorld::builder();
    for (path, text) in files {
        world = world.file((*path).to_owned(), (*text).to_owned());
    }
    let world = ProjectWorld::new(world.build().expect("a world"), embedded());
    let path = VPath::new(root).expect("a path");
    let root = world.resolve(&Root::Project, &path).expect("the root file");
    let checked = check(&world, root, &ProjectLinks::default());
    let found: Vec<String> = checked.diagnostics.iter().map(|d| d.message.clone()).collect();
    assert_eq!(found, Vec::<String>::new());
    checked
}

fn program(text: &str) -> Checked {
    checked(&[("main.zap", &format!("{USES}{text}"))], "main.zap")
}

/// The design in the context `name`, without a finding of the query core.
fn design(w: &Values<'_>, name: &str) -> Design {
    let of = named(w.program, name).unwrap_or_else(|| panic!("no context {name}"));
    let design = build_in(w, Some(of)).expect("a design");
    let found: Vec<String> = diagnostics(w, Some(&design))
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.message.clone())
        .collect();
    assert_eq!(found, Vec::<String>::new());
    design
}

/// The settled value of a quantity `x.y`, as the design model has it.
fn value(w: &Values<'_>, design: &Design, path: &str) -> String {
    let lowered = lower(w, design, &Options::default(), None);
    let path = zap_model::Path::parse(path).expect("a path");
    lowered.design.field(&path).expect("a field").value().to_string()
}

const PROJECT: &str = r#"
module Main(n: Int = 1) {
  net a
  net b
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s: [Resistor; n] = Resistor(value: 1kΩ) { a: a, b: b }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 30 | 10
  language: zh
  override r { value: 2kΩ }
  override s[*] { value: 3kΩ }
}
context Series extends Default {
  root: Main(n: 2)
  quantity: 1000
  plan_quantity: 500
  base: release("v2.3")
  allow: Sourcing
  libraries: [project, package("acme"), generic]
  supply: [shelf("lab"), jlcpcb_private("main"), jlcpcb, distributors([Mouser, DigiKey])]
  selection: Selection { distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD }, rate: 0.1USD }
  date: 2026-12-01
  override r { value: 5kΩ }
}
context Last extends Series {
  target: JlcpcbStandard4L
}
let spring = campaign([Default, Series])
"#;

#[test]
fn a_child_replaces_fields_and_its_patches_win() {
    let checked = program(PROJECT);
    let w = Values::new(&checked);
    let (default, series, last) = (design(&w, "Default"), design(&w, "Series"), design(&w, "Last"));
    let texts = |d: &Design| [value(&w, d, "r.value"), value(&w, d, "s[0].value")];
    let (a, b) = (texts(&default), texts(&series));
    assert_ne!(a[0], b[0], "the child's patch wins");
    assert_eq!(a[1], b[1], "the parent's patch is still there");
    assert_eq!(texts(&last), b, "and so on down the chain");
    assert_eq!(
        value(&w, &series, "s[1].value"),
        b[1],
        "for what only the child has"
    );

    let of = |d: &Design| production::of(&w, d);
    let (default, series, last) = (of(&default), of(&series), of(&last));
    assert_eq!((default.quantity, default.plan_quantity), (vec![10, 30], 30));
    assert_eq!((&series.quantity, series.plan_quantity), (&vec![1000], 500));
    assert_eq!((last.quantity, last.plan_quantity), (vec![1000], 500));
    let target = |p: &Option<zap_geom::layers::FabProfile>| p.as_ref().map(|t| t.name.to_string());
    assert_eq!(target(&series.target).as_deref(), Some("JlcpcbStandard2L"));
    assert_eq!(target(&last.target).as_deref(), Some("JlcpcbStandard4L"));
    assert_eq!(
        (default.language.as_str(), series.language.as_str()),
        ("zh", "zh")
    );
    assert_eq!((default.base, default.allow), (None, ChangeClass::Structural));
    assert_eq!(
        (series.base.as_ref().map(|b| b.tag.as_str()), series.allow),
        (Some("v2.3"), ChangeClass::Sourcing)
    );
}

/// What `parts:` of a stage selects for each way to name a set, in the stage and by a `let` of the context.
#[test]
fn a_set_of_parts_is_named_in_the_same_way_everywhere() {
    let cases = [
        ("Capacitor", "ch[0].c, ch[1].c"),
        ("Capacitor + TestPoint", "ch[0].c, ch[0].t, ch[1].c, ch[1].t"),
        ("ch.c", "ch[0].c, ch[1].c"),
        ("ch.r", "ch[0].r[0], ch[0].r[1], ch[1].r[0], ch[1].r[1]"),
        ("ch.r[0]", "ch[0].r[0], ch[1].r[0]"),
        ("ch[1].r", "ch[1].r[0], ch[1].r[1]"),
        ("[ch.c, ch[0].t]", "ch[0].c, ch[0].t, ch[1].c"),
        ("ch.c + ch.r[1]", "ch[0].c, ch[0].r[1], ch[1].c, ch[1].r[1]"),
        (
            "ch[0] + ch[1].t",
            "ch[0].c, ch[0].r[0], ch[0].r[1], ch[0].t, ch[1].t",
        ),
        ("all - Resistor - ch.c", "ch[0].t, ch[1].t"),
        ("all - ch[0] - (Resistor + ch.t)", "ch[1].c"),
        (
            "all - [ch[0].c, ch[1].t]",
            "ch[0].r[0], ch[0].r[1], ch[0].t, ch[1].c, ch[1].r[0], ch[1].r[1]",
        ),
        ("all - [Resistor, ch.c, ch[0].t]", "ch[1].t"),
        ("ch[0] & (Capacitor + TestPoint)", "ch[0].c, ch[0].t"),
    ];
    let of = |entries: &str| {
        let checked = program(&format!(
            "module Channel() {{\n  port a: Net\n  port b: Net\n  \
             let r: [Resistor; 2] = Resistor(value: 1kΩ) {{ a: a, b: b }}\n  \
             let c = Capacitor(value: 100nF) {{ a: a, b: b }}\n  let t = TestPoint() {{ p: a }}\n}}\n\
             module Main() {{\n  net a\n  net b\n  let ch: [Channel; 2] = Channel() {{ a: a, b: b }}\n}}\n\
             context Default {{\n  root: Main()\n{entries}}}\n"
        ));
        let w = Values::new(&checked);
        let design = context::named(w.program, "Default").and_then(|c| build_in(&w, Some(c)));
        let production = production::of(&w, &design.expect("a design"));
        let parts = production.stages[0].parts.iter();
        parts.map(ToString::to_string).collect::<Vec<_>>().join(", ")
    };
    for (set, parts) in cases {
        assert_eq!(
            of(&format!("  stages: [smt(Jlcpcb, parts: {set})]\n")),
            parts,
            "{set}"
        );
        let named = format!("  let named = {set}\n  stages: [smt(Jlcpcb, parts: named)]\n");
        // Without a set beside it `all` is of no type.
        if !set.starts_with("all") {
            assert_eq!(of(&named), parts, "let named = {set}");
        }
    }
}

#[test]
fn an_override_of_a_context_takes_a_set_by_its_name() {
    let values = |entries: &str| {
        let text = PROJECT.replace(
            "  override r { value: 2kΩ }\n  override s[*] { value: 3kΩ }\n",
            entries,
        );
        let checked = program(&text.replace("root: Main()", "root: Main(n: 2)"));
        let w = Values::new(&checked);
        let design = design(&w, "Default");
        ["r.value", "s[0].value", "s[1].value"].map(|path| value(&w, &design, path))
    };
    let three = values("  override r { value: 3kΩ }\n  override s[*] { value: 3kΩ }\n");
    assert_eq!(three[0], three[1]);
    assert_eq!(values("  override [r, s] { value: 3kΩ }\n"), three);
    assert_eq!(
        values("  let both = [s, r]\n  override both { value: 3kΩ }\n"),
        three
    );
    assert_eq!(
        values("  let both = r + s\n  override both { value: 3kΩ }\n"),
        three
    );
    let one = values("  let one = s[1]\n  override one { value: 3kΩ }\n");
    assert_eq!(
        (&one[2], one[0] == three[0], one[1] == three[1]),
        (&three[2], false, false)
    );
}

#[test]
fn production_settings_are_plain_data() {
    let checked = program(PROJECT);
    let w = Values::new(&checked);
    let series = production::of(&w, &design(&w, "Series"));
    let known = zap_geom::layers::fab::profile("JlcpcbStandard2L").expect("a profile");
    assert_eq!(
        series.target.as_ref(),
        Some(known),
        "std::fab is what the engines know"
    );
    let package = LibraryLayer::Package("acme".to_owned());
    assert_eq!(
        series.libraries,
        [LibraryLayer::Project, package, LibraryLayer::Generic]
    );
    let far = ["Mouser", "DigiKey"].map(str::to_owned).to_vec();
    let layers = [
        SupplyLayer::Shelf("lab".to_owned()),
        SupplyLayer::JlcpcbPrivate("main".to_owned()),
        SupplyLayer::Jlcpcb,
        SupplyLayer::Distributors(far),
    ];
    assert_eq!(series.supply, layers);
    assert_eq!(series.selection.distributors, ["Jlcpcb"]);
    assert_eq!(series.selection.fees["jlcpcb.library=extended"], 3.07);
    assert_eq!(series.selection.rate, 0.1);
    assert_eq!(series.date, zap_base::world::Date::new(2026, 12, 1).ok());
    let campaigns = production::campaigns(&w);
    assert_eq!(campaigns.len(), 1);
    assert_eq!(
        (campaigns[0].name.as_str(), &*campaigns[0].contexts),
        ("spring", &["Default".to_owned(), "Series".to_owned()][..])
    );
}

#[test]
fn a_rate_of_the_context_values_a_currency() {
    let text = |rate: &str| {
        format!(
            "module Main() {{ net a }}\ncontext Default {{\n  root: Main()\n  rates: {{ \"EUR\": {rate} }}\n  \
             selection: Selection {{ rate: 2EUR }}\n}}\n"
        )
    };
    let rate = |rate: &str| {
        let checked = program(&text(rate));
        let w = Values::new(&checked);
        production::of(&w, &design(&w, "Default")).selection.rate
    };
    assert_eq!((rate("1.25"), rate("1.5")), (2.5, 3.0));
}

const REGULATOR: &str = r#"
use std::parts::Ap2112k33
use std::model::{holds, draws}
module Main() {
  net vin is Supply
  net v3 is Supply
  net gnd is Return
  holds(vin, gnd, 5V ± 5%)
  let u = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin }
  let load = Resistor(value: 330Ω ± 1%) { a: v3, b: gnd }
  let spare = Resistor(value: 330Ω ± 1%) { a: v3, b: gnd }
}
context Default {
  root: Main()
  stages: [fab(Jlcpcb), smt(Jlcpcb, parts: all - [load]), hand(InHouse, parts: [load], stock: layers([shelf("lab")]))]
}
context Light extends Default { override spare { fitted: false } }
context Dead extends Default { override u { fitted: false } }
"#;

#[test]
fn a_part_that_is_not_fitted_carries_no_current_and_provides_nothing() {
    let checked = program(REGULATOR);
    let w = Values::new(&checked);
    let (all, light, dead) = (design(&w, "Default"), design(&w, "Light"), design(&w, "Dead"));
    let list = |d: &Design| solve(&w, d, &[]).list(&w, d);
    let v3 = |d: &Design| {
        let list = list(d);
        list.lines()
            .find(|l| l.trim_start().starts_with("v3"))
            .unwrap_or_default()
            .to_owned()
    };
    assert_ne!(list(&all), list(&light));
    assert_eq!(v3(&all), v3(&light), "the regulator still holds its output");
    assert_ne!(
        v3(&all),
        v3(&dead),
        "nothing feeds the output without the regulator"
    );
    assert!(
        !list(&dead).contains("u."),
        "a part that is not there needs no model"
    );
    // The netlist is the same: the pads are on the board.
    assert_eq!(all.netlist(&w, None), dead.netlist(&w, None));

    let lowered = lower(&w, &light, &Options::default(), None).design;
    let path = |p: &str| zap_model::Path::parse(p).expect("a path");
    assert!(!lowered.is_fitted(&path("spare")) && lowered.is_fitted(&path("load")));
}

#[test]
fn a_stage_handles_fitted_parts_only() {
    let checked = program(REGULATOR);
    let w = Values::new(&checked);
    let stages = |name: &str| production::of(&w, &design(&w, name)).stages;
    let parts = |name: &str| -> Vec<Vec<String>> {
        let texts = |s: production::Stage| s.parts.iter().map(ToString::to_string).collect();
        stages(name).into_iter().map(texts).collect()
    };
    let strings = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let none = strings(&[]);
    assert_eq!(
        parts("Default"),
        [none.clone(), strings(&["spare", "u"]), strings(&["load"])]
    );
    assert_eq!(parts("Light"), [none, strings(&["u"]), strings(&["load"])]);
    let all = stages("Default");
    assert_eq!(
        all.iter().map(|s| s.kind).collect::<Vec<_>>(),
        [StageKind::Fab, StageKind::Smt, StageKind::Hand]
    );
    assert_eq!(
        all[2].stock,
        Stock::Layers(vec![SupplyLayer::Shelf("lab".to_owned())])
    );
    assert_eq!((all[1].by.as_str(), all[2].by.as_str()), ("Jlcpcb", "InHouse"));
}

#[test]
fn contexts_have_a_file_of_their_own_beside_the_main_one() {
    let manifest = "[package]\nmain = \"src/main.zap\"\n";
    let main = "module Main() {}\n";
    let part = "module Main() {}\n";
    let contexts = "use ./main::Main\ncontext Proto { root: Main() }\n";
    let files = [
        ("zap.toml", manifest),
        ("src/main.zap", main),
        ("src/part.zap", part),
        ("src/contexts.zap", contexts),
    ];
    let names = |root: &str| {
        let checked = checked(&files, root);
        let p = &checked.program;
        context::all(p)
            .into_iter()
            .map(|d| p.def(d).name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names("src/main.zap"), ["Proto"]);
    // Another file is looked at on its own.
    assert_eq!(names("src/part.zap"), Vec::<String>::new());
}

#[test]
fn the_arguments_of_the_root_are_stated_by_the_context() {
    let checked = program(
        "
module Main(low: Resistance = 10kΩ) {
  net a
  net b
  let r = Resistor(value: low ± 1%) { a: a, b: b }
  let same = Resistor(value: 20kΩ ± 1%) { a: a, b: b }
}
context Default { root: Main() }
context Series extends Default { root: Main(low: 20kΩ) }
",
    );
    let w = Values::new(&checked);
    let (default, series) = (design(&w, "Default"), design(&w, "Series"));
    assert_eq!(value(&w, &series, "low"), "20kΩ");
    assert_eq!(value(&w, &series, "r.value"), value(&w, &series, "same.value"));
    assert_ne!(value(&w, &default, "r.value"), value(&w, &series, "r.value"));
}
