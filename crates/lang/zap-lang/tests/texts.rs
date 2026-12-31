// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Texts in several languages (spec section 15): the vocabulary of std, lookup, labels of a design.

use std::collections::BTreeSet;
use std::path::Path;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::design::{self, Design};
use zap_lang::query::path::Path as DesignPath;
use zap_lang::query::world::World as Values;
use zap_lang::text::{STD_LANGUAGES, Shown, Term, Texts};
use zap_lang::{Checked, DefId, Space, check};

fn program(files: &[(&str, &str)]) -> Checked {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file((*path).to_owned(), (*text).to_owned());
    }
    let world = ProjectWorld::new(builder.build().expect("a world"), embedded());
    let main = VPath::new("main.zap").expect("a path");
    let root = world.resolve(&Root::Project, &main).expect("the root file");
    check(&world, root, &ProjectLinks::default())
}

/// A program that reaches every file of std.
fn all_of_std() -> Checked {
    let names: Vec<String> = embedded().into_iter().map(|(name, _)| name).collect();
    // A layout comes with its module.
    let uses = names
        .iter()
        .filter(|n| !n.ends_with(".pcb.zap"))
        .map(|n| n.trim_end_matches(".zap").replace('/', "::"));
    let main: String = uses.map(|n| format!("use std::{n}\n")).collect();
    let checked = program(&[("main.zap", &main)]);
    assert_eq!(checked.program.files.len(), names.len() + 1);
    checked
}

fn codes(checked: &Checked) -> Vec<String> {
    let found = checked.diagnostics.iter();
    found
        .map(|d| format!("{} {}", d.code.as_str(), d.message))
        .collect()
}

fn find(checked: &Checked, space: Space, name: &str) -> DefId {
    let of = checked.program.def_ids();
    let mut of = of.filter(|d| checked.program.def(*d).name == name);
    of.find(|d| checked.program.def(*d).kind.space() == space)
        .unwrap_or_else(|| panic!("no `{name}`"))
}

/// Every declaration, field, meaning, unit and code of std has a label in English and in Chinese.
#[test]
fn the_vocabulary_of_std_is_complete() {
    let checked = all_of_std();
    assert_eq!(codes(&checked), Vec::<String>::new());
    let texts = Texts::new(&checked);
    let mut missing = Vec::new();
    for language in STD_LANGUAGES {
        let found = texts.untranslated(&checked, language);
        missing.extend(found.into_iter().map(|key| format!("{language} {key}")));
        for code in spec_codes() {
            if texts.code(&code, &[language]).is_none_or(|s| !s.translated) {
                missing.push(format!("{language} {code}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "{} missing:\n{}",
        missing.len(),
        missing.join("\n")
    );
}

/// The codes of the table in section 17 of the specification.
fn spec_codes() -> BTreeSet<String> {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/spec.md");
    let spec = std::fs::read_to_string(spec).expect("the specification");
    let section = spec
        .split("\n## 17. ")
        .nth(1)
        .and_then(|s| s.split("\n## 18. ").next());
    let rows = section
        .expect("section 17")
        .lines()
        .filter(|l| l.starts_with("| `"));
    let cells = rows.filter_map(|l| l.split('|').nth(1));
    let codes: BTreeSet<String> = cells
        .flat_map(|c| c.split('`').skip(1).step_by(2))
        .map(str::to_owned)
        .collect();
    assert!(codes.len() > 100, "{} codes", codes.len());
    codes
}

fn say(text: &str, language: &str, translated: bool) -> Option<Shown> {
    Some(Shown {
        text: text.to_owned(),
        language: Some(language.to_owned()),
        translated,
    })
}

#[test]
fn std_speaks_the_language_of_the_reader() {
    let checked = all_of_std();
    let texts = Texts::new(&checked);
    let voltage = Term::Field(find(&checked, Space::Value, "Net"), "voltage".to_owned());
    let label = |term: &Term, reader: &[&str]| texts.term(&checked, term, reader);
    assert_eq!(label(&voltage, &["en"]), say("Voltage", "en", true));
    assert_eq!(label(&voltage, &["zh", "en"]), say("电压", "zh", true));
    assert_eq!(label(&voltage, &["de"]), say("Spannung", "de", true));
    // The second preference is an answer, but not the one that was asked for.
    assert_eq!(label(&voltage, &["ja", "zh"]), say("电压", "zh", false));
    assert_eq!(label(&voltage, &[]), say("Voltage", "en", false));

    let gpio = Term::Port(find(&checked, Space::Value, "Rp2040"), "gpio25".to_owned());
    assert_eq!(label(&gpio, &["zh"]), say("通用输入输出 25", "zh", true));
    let sda = Term::Meaning(find(&checked, Space::Meaning, "I2C"), vec!["sda".to_owned()]);
    assert_eq!(label(&sda, &["zh"]), say("I2C 数据", "zh", true));
    // Another spelling of a unit is that unit.
    let ohm = Term::Unit(find(&checked, Space::Unit, "Ohm"));
    assert_eq!(label(&ohm, &["zh"]), say("欧姆", "zh", true));
    assert_eq!(
        texts.code("net.merged", &["zh"]),
        say("两个命名网络合并为一个", "zh", true)
    );
    assert_eq!(texts.code("house.rule", &["zh"]), None);
}

const PROJECT: &str = r#"
use std::units::*
use std::i18n::{tr, text}
use std::electrical::*
use std::iface::Power
use std::passive::Resistor

module Stage(n: Int) title text("Stage {n}", zh: "第 {n} 级") {
  port inp: Net title "Input"
  port bus: Power
  net mid title tr("net.mid", what: inp)
  let r = Resistor(value: 1kΩ) { a: inp, b: mid }
  let q = Resistor(value: 1kΩ) { a: mid, b: bus.gnd }
  out gain: Ratio title text("Gain", zh: "增益") = 0.5
}
module Main() {
  net vin
  net vcc
  net gnd
  let s = Stage(n: 3) { inp: vin, bus.vcc: vcc, bus.gnd: gnd }
}
translations En: en for project { net.mid = "Middle of {what}" }
translations Zh: zh for project {
  "Input" = "输入"
  net.mid = "{what} 的中点"
}
translations EnStd: en for std { type.Resistor = "Resistor (project)" }
translations ZhStd: zh for std { type.Resistor = "电阻（项目）" }
"#;

fn design(checked: &Checked) -> (Values<'_>, Design) {
    let w = Values::new(checked);
    let design = design::build(&w).expect("a design");
    (w, design)
}

#[test]
fn a_design_is_labelled_with_its_titles_and_the_vocabulary() {
    let checked = program(&[("main.zap", PROJECT)]);
    assert_eq!(codes(&checked), Vec::<String>::new());
    let texts = Texts::new(&checked);
    let (w, design) = design(&checked);
    let stage = design.instance(&DesignPath::name("s")).expect("the stage");
    let label = |path: DesignPath, reader: &[&str]| {
        let shown = design.label(&w, &texts, &checked, (stage, &path), reader);
        shown.map(|s| s.text)
    };
    let said = |text: &str| Some(text.to_owned());
    // The words of std are about std: this net is not its "Input voltage".
    let main = design.label(&w, &texts, &checked, (0, &DesignPath::name("vin")), &["en"]);
    assert_eq!(main, None);
    let name = |n: &str| DesignPath::name(n);
    // Titles, with what fills them in this instance.
    assert_eq!(label(DesignPath::root(), &["en"]), said("Stage 3"));
    assert_eq!(label(DesignPath::root(), &["zh"]), said("第 3 级"));
    assert_eq!(label(name("inp"), &["zh"]), said("输入"));
    assert_eq!(label(name("mid"), &["en"]), said("Middle of s.inp"));
    assert_eq!(label(name("mid"), &["zh"]), said("s.inp 的中点"));
    assert_eq!(label(name("gain"), &["zh"]), said("增益"));
    // Members and fields of what they are declared with, from std.
    assert_eq!(label(name("bus").child("gnd"), &["zh"]), said("地"));
    assert_eq!(
        label(name("bus").child("gnd").child("voltage"), &["zh"]),
        said("电压")
    );
    // Nobody named the port.
    assert_eq!(label(name("bus"), &["zh"]), None);

    let resistor = design.instance(&name("s").child("r")).expect("the resistor");
    let root = DesignPath::root();
    let shown = design.label(&w, &texts, &checked, (resistor, &root), &["zh"]);
    assert_eq!(
        shown,
        say("电阻（项目）", "zh", true),
        "the table of the project comes first"
    );

    let net = |name: &str| {
        let at = design.nets.iter().position(|n| n.name.to_string() == name);
        let shown = design.net_label(&w, &texts, &checked, at.expect("the net"), &["zh"]);
        shown.map(|s| s.text)
    };
    assert_eq!(net("s.mid"), said("s.inp 的中点"));
    assert_eq!(net("vin"), said("输入"), "the outermost title of a point");
}

/// The source language of a project is that of its plain strings.
#[test]
fn a_project_can_be_written_in_another_language() {
    let main = "use std::electrical::*\ncomponent Reg() title \"稳压器\" { port en: Net title \"使能\" }\n\
        translations En: en for project { \"稳压器\" = \"Regulator\" }\n";
    let checked = program(&[("zap.toml", "[i18n]\nsource = \"zh\"\n"), ("main.zap", main)]);
    assert_eq!(codes(&checked), ["i18n.untranslated `使能` has no text in en"]);
    let texts = Texts::new(&checked);
    let reg = find(&checked, Space::Value, "Reg");
    let label = |term: Term, language: &str| texts.term(&checked, &term, &[language]);
    assert_eq!(label(Term::Type(reg), "zh"), say("稳压器", "zh", true));
    assert_eq!(label(Term::Type(reg), "en"), say("Regulator", "en", true));
    assert_eq!(
        label(Term::Port(reg, "en".to_owned()), "en"),
        say("使能", "zh", false)
    );
}
