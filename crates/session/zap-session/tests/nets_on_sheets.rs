//! Nets do not teleport: on every sheet of every design of the corpora and the examples, a net that is drawn
//! in several pieces has a label on each of them, with one text that no other net of the sheet has.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use zap_lang::outcome::Elaborated;
use zap_model::Path;
use zap_model::schematic::Options;
use zap_scene::schematic::Schematic;
use zap_session::schematic::Realizer;

use crate::designs;

/// What is wrong with the labels of `sheet`.
fn teleports(sheet: &Schematic) -> Vec<String> {
    let mut out = Vec::new();
    let mut texts: BTreeMap<&str, &str> = BTreeMap::new();
    for label in &sheet.labels {
        if label.text.is_empty() {
            out.push(format!("a label of `{}` says nothing", label.net));
        }
        let of = texts.entry(&label.text).or_insert(&label.net);
        if *of != label.net {
            out.push(format!("`{}` stands for `{of}` and `{}`", label.text, label.net));
        }
    }
    let mut said = 0;
    let pieces = sheet.pieces();
    for piece in &pieces {
        said += piece.labels.len();
        let several = pieces.iter().filter(|p| p.net == piece.net).count() > 1;
        if several && piece.labels.is_empty() {
            out.push(format!(
                "a piece of `{}` at {:?} has no label",
                piece.net, piece.at
            ));
        }
    }
    if said != sheet.labels.len() {
        out.push(format!("{} labels lie on nothing", sheet.labels.len() - said));
    }
    out
}

/// The sheets of a design: the root's and that of every instance that holds others.
fn sheets(e: &Elaborated) -> Vec<Path> {
    let mut out = vec![Path::root()];
    let parents = e.design.instances().keys().filter_map(Path::scope);
    out.extend(parents.filter(|p| !p.is_root()));
    out.sort();
    out.dedup();
    out
}

fn check(name: &str, e: &Elaborated, options: &Options, found: &mut Vec<String>) -> usize {
    let realizer = Realizer::new(&e.design);
    let sheets = sheets(e);
    for sheet in &sheets {
        let drawn = realizer.realize(sheet, options);
        let wrong = teleports(&drawn);
        found.extend(wrong.into_iter().map(|w| format!("{name}, sheet `{sheet}`: {w}")));
    }
    sheets.len()
}

fn sweep(designs: impl IntoIterator<Item = (String, Elaborated)>, at_least: usize) {
    let (mut found, mut count) = (Vec::new(), 0);
    for (name, e) in designs {
        let stated = zap_session::editor::views::schematic_options(&e, None);
        count += check(&name, &e, &stated, &mut found);
        // As stated, and arranged from nothing.
        let free = Options {
            placements: BTreeMap::new(),
            near: BTreeMap::new(),
            wires: Vec::new(),
            ..stated
        };
        check(&format!("{name}, arranged"), &e, &free, &mut found);
        // With every block open, a net goes on through the port tabs. Two sheets may use one name there, which is a
        // finding of its own (`sch.label_ambiguous`).
        let open = Options {
            expanded: sheets(&e).into_iter().filter(|sheet| !sheet.is_root()).collect(),
            ..free
        };
        let mut torn = Vec::new();
        check(&format!("{name}, open"), &e, &open, &mut torn);
        found.extend(torn.into_iter().filter(|w| !w.contains(" stands for ")));
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
    assert!(count >= at_least, "only {count} sheets");
}

#[test]
fn no_net_of_the_corpus_joins_by_distant_labels() {
    sweep(designs::corpus(), 100);
}

#[test]
fn no_net_of_the_examples_joins_by_distant_labels() {
    let examples = ["divider", "hdi-flex", "sensor-node"];
    let design = |name: &str| (name.to_owned(), designs::clean(&designs::example(name)));
    sweep(examples.map(design), 4);
}

/// Far from the bus its members go on at labels.
#[test]
fn no_net_of_a_bus_with_many_blocks_joins_by_distant_labels() {
    sweep([52, 104].map(designs::on_one_bus), 100);
}

fn project(main: &str) -> zap_session::ops::Project {
    designs::project(&[("main.zap", main)])
}

/// Joining two nets and renaming one, as the label's prompt sends them, write source; renaming onto
/// a taken name is refused.
#[test]
fn joining_and_renaming_nets_write_source() {
    use zap_protocol::op::{ObjectPath, Operation};
    let main = "use std::electrical::Net\n\nboard Main() {\n  net a: Net\n  net b: Net\n}\n";
    let before = project(main);
    let text = |ops: &[Operation]| {
        let edits =
            zap_session::ops::apply_transaction(&before, ops).map_err(|d| d.code.as_str().to_owned())?;
        let after = before.with_edits(&edits).unwrap();
        let file = zap_base::world::VPath::new("main.zap").unwrap();
        Ok::<String, String>(after.text(&file).unwrap().to_owned())
    };
    let connect = Operation::Connect {
        a: "a".to_owned(),
        b: "b".to_owned(),
        in_component: Some("Main".to_owned()),
    };
    let rename = |new: &str| Operation::RenameDeclaration {
        path: ObjectPath::parse("Main.a"),
        new_name: new.to_owned(),
    };
    let written = text(&[connect]).unwrap();
    assert!(written.lines().any(|l| l.trim() == "connect a, b"), "{written}");
    let renamed = text(&[rename("fresh")]).unwrap();
    assert!(
        renamed.contains("net fresh") && !renamed.contains("net a"),
        "{renamed}"
    );
    assert_eq!(text(&[rename("b")]), Err("ops.name_taken".to_owned()));
}
