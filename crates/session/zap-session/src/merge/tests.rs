use std::sync::Arc;

use super::*;

const BASE: &str = "\
use std::parts::{Resistor, Capacitor}

module Main() {
    port vin: Net
    net sda

    // The divider.
    let r1 = Resistor(10kΩ, package: Chip) { a: vin, b: sda } // upper
    let r2 = Resistor(1kΩ, package: Chip) { a: sda, b: vin }

    connect r1.a, sda
    assert r1.value < 5kΩ
}
";

const LAYOUT: &str = "\
place(r1, at: (1mm, 2mm), rot: 90deg)
place(r2, at: (3mm, 2mm))
zone(gnd, on: top, clearance: 0.2mm)
zone(gnd, on: bottom, clearance: 0.2mm)
let t1 = track([r1.a, r2.a], width: 0.2mm, path: [
  node(id: \"n1\", at: (1mm, 1mm)), auto(), node(id: \"n2\", at: (2mm, 1mm)),
])
";

/// `text` with each `(from, to)` replaced; every `from` must occur once.
fn edit(text: &str, changes: &[(&str, &str)]) -> String {
    let mut out = text.to_owned();
    for (from, to) in changes {
        assert_eq!(out.matches(from).count(), 1, "`{from}` in\n{out}");
        out = out.replace(from, to);
    }
    out
}

/// Merges two edits of `base`, both ways round where nothing conflicts.
fn clean(base: &str, ours: &[(&str, &str)], theirs: &[(&str, &str)]) -> String {
    let (o, t) = (edit(base, ours), edit(base, theirs));
    let (text, conflicts) = merge_text(base, &o, &t, Prefer::Ours);
    assert_eq!(conflicts, [], "{text}");
    let (back, conflicts) = merge_text(base, &t, &o, Prefer::Ours);
    assert_eq!(conflicts, []);
    assert_eq!(canonical(&text), canonical(&back));
    text
}

fn canonical(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines.sort_unstable();
    assert!(parses("main.zap", text), "{text}");
    lines.join("\n")
}

#[test]
fn independent_statements_merge() {
    let base = BASE;
    let (a, b) = (("10kΩ", "12kΩ"), ("1kΩ", "2.2kΩ"));
    assert_eq!(clean(base, &[a], &[b]), edit(base, &[a, b]));
}

#[test]
fn different_properties_of_one_statement_merge() {
    let base = BASE;
    let (a, b) = (("10kΩ", "12kΩ ± 1%"), ("a: vin, b: sda }", "a: sda, b: sda }"));
    assert_eq!(clean(base, &[a], &[b]), edit(base, &[a, b]));
}

#[test]
fn arguments_and_clauses_added_by_both_sides_merge() {
    let (a, b) = (
        ("10kΩ,", "10kΩ, power: 1W,"),
        ("b: sda } // upper", "b: sda, c: vin } // upper"),
    );
    let base = BASE;
    assert_eq!(clean(base, &[a], &[b]), edit(base, &[a, b]));
    let (a, b) = (
        ("(1mm, 2mm)", "(4mm, 2mm)"),
        ("rot: 90deg", "rot: 180deg, side: bottom"),
    );
    assert_eq!(clean(LAYOUT, &[a], &[b]), edit(LAYOUT, &[a, b]));
}

#[test]
fn zones_of_two_sides_and_nodes_of_a_track_are_their_own() {
    let (a, b) = (
        ("on: top, clearance: 0.2mm", "on: top, clearance: 0.3mm"),
        ("on: bottom, clearance: 0.2mm", "on: bottom, clearance: 0.4mm"),
    );
    assert_eq!(clean(LAYOUT, &[a], &[b]), edit(LAYOUT, &[a, b]));
    let (a, b) = (("(1mm, 1mm)", "(1mm, 0mm)"), ("(2mm, 1mm)", "(2mm, 0mm)"));
    assert_eq!(clean(LAYOUT, &[a], &[b]), edit(LAYOUT, &[a, b]));
    // One node moved while the other side adds one.
    let b = ("auto(),", "node(id: \"n3\", at: (2mm, 3mm)), auto(),");
    assert_eq!(clean(LAYOUT, &[a], &[b]), edit(LAYOUT, &[a, b]));
}

/// A point has no name, so two changes of a path with points in it are never both taken.
#[test]
fn a_path_with_bare_points_is_one_value() {
    let base = edit(LAYOUT, &[("auto()", "(5mm, 5mm)")]);
    let ours = edit(&base, &[("(5mm, 5mm)", "(6mm, 5mm)")]);
    let theirs = edit(&base, &[("(5mm, 5mm)", "(7mm, 5mm)")]);
    let (text, conflicts) = merge_text(&base, &ours, &theirs, Prefer::Ours);
    assert_eq!((text, conflicts.len()), (ours, 1));
}

#[test]
fn the_same_property_is_a_conflict_and_the_preferred_side_stands() {
    let base = BASE;
    let ours = edit(base, &[("10kΩ", "12kΩ"), ("1kΩ", "3kΩ")]);
    let theirs = edit(base, &[("10kΩ", "15kΩ"), ("a: sda, b", "a: vin, b")]);
    let (text, conflicts) = merge_text(base, &ours, &theirs, Prefer::Ours);
    assert_eq!(text, edit(&ours, &[("a: sda, b", "a: vin, b")]));
    let [conflict] = conflicts.as_slice() else {
        panic!("{conflicts:?}");
    };
    assert_eq!(
        (conflict.path.as_str(), conflict.property.as_str()),
        ("Main.r1", "value.arguments.argument 1")
    );
    assert_eq!(
        [&conflict.base, &conflict.ours, &conflict.theirs].map(|t| t.as_deref().unwrap()),
        ["10kΩ", "12kΩ", "15kΩ"]
    );
    let (text, _) = merge_text(base, &ours, &theirs, Prefer::Theirs);
    assert_eq!(text, edit(&theirs, &[("1kΩ", "3kΩ")]));
}

#[test]
fn both_sides_may_do_the_same() {
    let base = BASE;
    let side = [("10kΩ", "12kΩ")];
    assert_eq!(clean(base, &side, &side), edit(base, &side));
}

#[test]
fn a_removed_statement_goes_with_its_comment_unless_the_other_side_changed_it() {
    let base = BASE;
    let r1 = base.lines().find(|l| l.contains("let r1")).unwrap();
    let gone = [("    // The divider.\n", ""), (r1, "")];
    let text = clean(base, &gone, &[("1kΩ", "3kΩ")]);
    assert!(
        !text.contains("let r1") && !text.contains("upper") && text.contains("3kΩ"),
        "{text}"
    );

    let theirs = edit(base, &[("10kΩ", "12kΩ")]);
    let (text, conflicts) = merge_text(base, &edit(base, &gone), &theirs, Prefer::Ours);
    assert!(!text.contains("let r1"), "{text}");
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    assert_eq!(conflicts[0].path, "Main.r1");
    assert!(conflicts[0].ours.is_none() && conflicts[0].theirs.is_some());
    let (text, _) = merge_text(base, &edit(base, &gone), &theirs, Prefer::Theirs);
    assert!(text.contains("let r1 = Resistor(12kΩ"), "{text}");
}

#[test]
fn statements_both_sides_add_at_one_place_stand_in_order() {
    let base = BASE;
    let after = (
        "    assert r1.value < 5kΩ\n",
        "    assert r1.value < 5kΩ\n    let x = 1 // mine\n",
    );
    let other = (
        "    assert r1.value < 5kΩ\n",
        "    assert r1.value < 5kΩ\n\n    // new\n    let y = 2\n",
    );
    let text = clean(base, &[after], &[other]);
    assert!(
        text.contains("5kΩ\n    let x = 1 // mine\n\n    // new\n    let y = 2\n}"),
        "{text}"
    );
}

#[test]
fn layout_only_changes_do_not_conflict() {
    let base = BASE;
    let ours = [("Resistor(10kΩ,", "Resistor( 10kΩ ,")];
    let theirs = [("10kΩ", "12kΩ")];
    let (text, conflicts) = merge_text(base, &edit(base, &ours), &edit(base, &theirs), Prefer::Ours);
    assert_eq!(conflicts, []);
    assert!(text.contains("12kΩ"), "{text}");
    // A blank line only the other side added survives next to a change of ours.
    let blank = [("    let r2", "\n    let r2")];
    assert_eq!(clean(base, &theirs, &blank), edit(base, &[theirs[0], blank[0]]));
}

#[test]
fn edits_follow_a_rename() {
    let (base, reference) = (BASE, "\n    connect r1.b, vin");
    let mut renamed = rename::apply_for_test(base, "Main", "r1", "r_top");
    renamed = edit(&renamed, &[("    assert", "    moved r1 -> r_top\n    assert")]);
    let theirs = edit(base, &[("10kΩ", "12kΩ"), ("5kΩ\n", &format!("5kΩ{reference}\n"))]);
    let (text, conflicts) = merge_text(base, &renamed, &theirs, Prefer::Ours);
    assert_eq!(conflicts, [], "{text}");
    assert!(text.contains("let r_top = Resistor(12kΩ"), "{text}");
    assert!(text.contains(&reference.replace("r1", "r_top")), "{text}");
    assert!(text.contains("moved r1 -> r_top"), "{text}");
    assert_eq!(text.matches("r1").count(), 1, "{text}");
    let (back, conflicts) = merge_text(base, &theirs, &renamed, Prefer::Ours);
    assert_eq!(conflicts, []);
    assert_eq!(canonical(&back), canonical(&text));
}

#[test]
fn a_rename_reaches_the_layout_file_the_other_side_edited() {
    fn rename<G: Grammar>(text: &str, root: Option<&str>) -> String {
        let r = Rename {
            scope: Some("Main".to_owned()),
            old: "r1".to_owned(),
            new: "r_top".to_owned(),
        };
        rename::apply::<G>(text, &[r], root)
    }
    let (base, layout) = (BASE, LAYOUT);
    let ours = two_files(&rename::<Zap>(base, None), &rename::<Zap>(layout, Some("Main")));
    let theirs = two_files(base, &edit(layout, &[("(1mm, 2mm)", "(7mm, 2mm)")]));
    let versions = [&two_files(base, layout), &ours, &theirs];
    let merged = merge("Main", versions[0], versions[1], versions[2], Prefer::Ours);
    assert_eq!(merged.conflicts, []);
    let placed = "place(r_top, at: (7mm, 2mm), rot: 90deg)\n";
    let text = &merged.files["src/main.pcb.zap"];
    assert!(text.starts_with(placed) && !text.contains("r1"), "{text}");
}

fn two_files(main: &str, layout: &str) -> Files {
    Files::from([
        ("src/main.zap".to_owned(), Arc::from(main)),
        ("src/main.pcb.zap".to_owned(), Arc::from(layout)),
    ])
}

#[test]
fn two_names_for_one_object_conflict_on_the_name() {
    let base = BASE;
    let to = |new: &str| rename::apply_for_test(base, "Main", "r1", new);
    let theirs = edit(&to("r_b"), &[("1kΩ", "3kΩ")]);
    let (text, conflicts) = merge_text(base, &to("r_a"), &theirs, Prefer::Ours);
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    assert_eq!(
        (conflicts[0].path.as_str(), conflicts[0].property.as_str()),
        ("Main.r1", "name")
    );
    assert_eq!(text, edit(&to("r_a"), &[("1kΩ", "3kΩ")]));
    let (text, _) = merge_text(base, &to("r_a"), &theirs, Prefer::Theirs);
    assert_eq!(text, theirs);
}

#[test]
fn the_order_one_side_chose_stays() {
    let layout = LAYOUT;
    let lines: Vec<&str> = layout.split_inclusive('\n').take(2).collect();
    let ours = edit(layout, &[(&lines.concat(), &[lines[1], lines[0]].concat())]);
    let moved = ("(3mm, 2mm)", "(5mm, 2mm)");
    let theirs = edit(layout, &[moved]);
    for (o, t) in [(&ours, &theirs), (&theirs, &ours)] {
        let (text, conflicts) = merge_text(layout, o, t, Prefer::Ours);
        assert_eq!(conflicts, []);
        assert_eq!(text, edit(&ours, &[moved]));
    }
}

#[test]
fn text_without_a_tree_merges_by_line() {
    let (base, half) = (BASE, ("    connect r1.a, sda\n", "    connect r1.\n"));
    let broken = edit(base, &[half]);
    assert!(!parses("main.zap", &broken));
    let ours = edit(&broken, &[("10kΩ", "12kΩ")]);
    let theirs = edit(&broken, &[("< 5kΩ", "< 6kΩ")]);
    let (text, conflicts) = merge_text(&broken, &ours, &theirs, Prefer::Ours);
    assert_eq!(conflicts, []);
    assert_eq!(text, edit(&ours, &[("< 5kΩ", "< 6kΩ")]));
    let theirs = edit(&broken, &[("10kΩ", "15kΩ")]);
    let (text, conflicts) = merge_text(&broken, &ours, &theirs, Prefer::Ours);
    assert_eq!((text, conflicts.len()), (ours, 1));
}

#[test]
fn a_file_removed_here_and_changed_there_is_a_conflict() {
    let one = |text: &str| Files::from([("a.zap".to_owned(), Arc::from(text))]);
    let (base, theirs) = (one("let a = 1\n"), one("let a = 2\n"));
    let merged = merge("Main", &base, &Files::new(), &theirs, Prefer::Theirs);
    assert_eq!(merged.files, theirs);
    assert_eq!(merged.conflicts.len(), 1);
}

#[test]
fn changes_name_statement_and_property() {
    let one = |text: &str| Files::from([("main.zap".to_owned(), Arc::from(text))]);
    let base = BASE;
    let after = edit(
        base,
        &[("10kΩ", "12kΩ"), ("    let r2", "    let r3 = 1\n    let r2")],
    );
    let found: Vec<(String, String)> = changes(&one(base), &one(&after))
        .into_iter()
        .map(|c| (c.path, c.property))
        .collect();
    assert_eq!(
        found,
        [
            ("Main.r1".to_owned(), "value.arguments.argument 1".to_owned()),
            ("Main.r3".to_owned(), String::new()),
        ]
    );
}

#[test]
fn a_change_collides_with_the_whole_it_is_part_of() {
    let change = |path: &str, property: &str, after: &str| Change {
        file: "main.zap".to_owned(),
        path: path.to_owned(),
        property: property.to_owned(),
        before: None,
        after: (!after.is_empty()).then(|| after.to_owned()),
    };
    let at = change("place r1", "at", "1");
    assert!(at.collides(&change("place r1", "at", "2")));
    assert!(!at.collides(&at.clone()));
    assert!(!at.collides(&change("place r1", "rot", "2")));
    assert!(!at.collides(&change("place r10", "at", "2")));
    assert!(at.collides(&change("place r1", "", "")));
    assert!(change("Main", "", "").collides(&change("Main.r1", "value", "2")));
}

#[test]
fn line_edits_touch_only_what_differs() {
    let new = edit(BASE, &[("10kΩ", "12kΩ"), ("< 5kΩ", "< 6kΩ")]);
    let found = edits(BASE, &new);
    assert_eq!(found.len(), 2);
    assert_eq!(zap_base::diag::edits::apply(BASE, &found).unwrap(), new);
}

proptest::proptest! {
    /// The edits between any two texts give the second.
    #[test]
    fn line_edits_apply(a in "[ab\n]{0,40}", b in "[ab\n]{0,40}") {
        let found = edits(&a, &b);
        proptest::prop_assert_eq!(zap_base::diag::edits::apply(&a, &found).unwrap(), b);
    }

    /// What only one side changed comes out exactly, and a merge parses, whichever lines the sides drop.
    #[test]
    fn dropping_lines_merges(ours in 0u32..1 << 14, theirs in 0u32..1 << 14) {
        let base = BASE;
            // A comment belongs to the statement below it: dropping one of the two changes that statement.
            let base = &base.replace("    // The divider.\n", "");
            let keep = |mask: u32| -> String {
                base.split_inclusive('\n')
                    .enumerate()
                    .filter(|(i, line)| mask >> (i % 14) & 1 == 1 || line.starts_with(['u', 'c', 'm', '}']))
                    .map(|(_, line)| line)
                    .collect()
            };
            let (o, t) = (keep(ours), keep(theirs));
            let (alone, conflicts) = merge_text(base, base, &t, Prefer::Ours);
            proptest::prop_assert_eq!((alone, conflicts), (t.clone(), vec![]));
            let (text, conflicts) = merge_text(base, &o, &t, Prefer::Ours);
            proptest::prop_assert_eq!(&conflicts, &vec![]);
            proptest::prop_assert!(parses("main.zap", &text));
            // A statement is there exactly when both sides kept it.
            for line in base.lines().filter(|l| l.starts_with("    ") && !l.contains("//")) {
                proptest::prop_assert_eq!(text.contains(line), o.contains(line) && t.contains(line), "{}", text);
            }
    }
}

/// Settles a merge of one source file; the conflicts as `path property`.
fn settled([base, ours, theirs]: [&str; 3], choices: &[Choice]) -> (Vec<String>, Result<String, Unsettled>) {
    let one = |text: &str| Files::from([("main.zap".to_owned(), Arc::from(text))]);
    let (base, ours, theirs) = (one(base), one(ours), one(theirs));
    let names = conflicts("Main", &base, &ours, &theirs)
        .iter()
        .map(|c| format!("{} {}", c.path, c.property).trim().to_owned())
        .collect();
    let files = settle("Main", &base, &ours, &theirs, choices);
    (names, files.map(|f| f["main.zap"].to_string()))
}

#[test]
fn every_conflict_is_settled_as_chosen() {
    let base = BASE;
    let ours = edit(base, &[("10kΩ", "22kΩ"), ("1kΩ", "2kΩ"), ("< 5kΩ", "< 6kΩ")]);
    let theirs = edit(base, &[("10kΩ", "33kΩ"), ("1kΩ", "3kΩ"), ("a: sda", "a: vin")]);
    let versions = [base, ours.as_str(), theirs.as_str()];
    let (names, text) = settled(versions, &[Choice::Theirs, Choice::Text("4.7kΩ".to_owned())]);
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(
        names[0].starts_with("Main.r1") && names[1].starts_with("Main.r2"),
        "{names:?}"
    );
    // What only one side changed is merged whatever is chosen.
    let expected = edit(
        base,
        &[
            ("10kΩ", "33kΩ"),
            ("1kΩ", "4.7kΩ"),
            ("< 5kΩ", "< 6kΩ"),
            ("a: sda", "a: vin"),
        ],
    );
    assert_eq!(text.unwrap(), expected);

    let (_, ours_only) = settled(versions, &[Choice::Ours, Choice::Ours]);
    assert!(ours_only.unwrap().contains("22kΩ"));
    let (_, both) = settled(versions, &[Choice::Ours, Choice::Both]);
    assert_eq!(both, Err(Unsettled::Both(1)));
    let (_, few) = settled(versions, &[Choice::Ours]);
    assert_eq!(
        few,
        Err(Unsettled::Count {
            conflicts: 2,
            choices: 1
        })
    );
    let bad = Choice::Text("4k7Ω) {".to_owned());
    let (_, bad) = settled(versions, &[Choice::Ours, bad]);
    assert_eq!(bad, Err(Unsettled::Syntax(vec!["main.zap".to_owned()])));
}

#[test]
fn two_new_statements_of_one_name_can_both_stay() {
    let base = BASE;
    let line = "    assert r1.value < 5kΩ\n";
    let add = |text: &str| edit(base, &[(line, &format!("{line}    {text}\n"))]);
    let (mine, other) = (
        "let r3 = Resistor(1kΩ) { a: vin }",
        "let r3 = Resistor(5kΩ) { b: vin }",
    );
    let (ours, theirs) = (add(mine), add(other));
    let versions = [base, ours.as_str(), theirs.as_str()];
    let (names, text) = settled(versions, &[Choice::Both]);
    assert_eq!(names, ["Main.r3"]);
    assert_eq!(text.unwrap(), add(&format!("{mine}\n    {other}")));
    let renamed = Choice::Text(format!("{mine}\n    {}", other.replace("r3", "r4")));
    let (_, text) = settled(versions, &[renamed]);
    assert!(text.unwrap().contains("    let r4 = Resistor(5kΩ)"));
    let (_, none) = settled(versions, &[Choice::Text(String::new())]);
    assert_eq!(canonical(&none.unwrap()), canonical(base));
}

#[test]
fn a_removed_statement_goes_or_stays() {
    let base = BASE;
    let line = "    assert r1.value < 5kΩ\n";
    let ours = edit(base, &[(line, "")]);
    let r2 = base.lines().find(|l| l.contains("let r2")).unwrap();
    let ours = edit(&ours, &[(&format!("{r2}\n"), "")]);
    let theirs = edit(base, &[("1kΩ", "3kΩ")]);
    let versions = [base, ours.as_str(), theirs.as_str()];
    let (names, gone) = settled(versions, &[Choice::Ours]);
    assert_eq!(names, ["Main.r2"]);
    assert!(!gone.unwrap().contains("let r2"));
    let (_, stays) = settled(versions, &[Choice::Theirs]);
    assert!(stays.unwrap().contains("3kΩ"));
}

#[test]
fn a_chosen_name_reaches_both_sides_and_the_layout() {
    let (main, layout) = (BASE, LAYOUT);
    let files = |r1: &str, at: &str| {
        let layout = layout.replace("r1", r1).replace("(3mm, 2mm)", at);
        two_files(&main.replace("r1", r1), &layout)
    };
    let base = files("r1", "(3mm, 2mm)");
    let (ours, theirs) = (files("lower", "(4mm, 2mm)"), files("upper", "(5mm, 2mm)"));
    let found = conflicts("Main", &base, &ours, &theirs);
    let names: Vec<_> = found
        .iter()
        .map(|c| (c.file.as_str(), c.property.rsplit('.').next().unwrap()))
        .collect();
    assert_eq!(names, [("", "name"), ("src/main.pcb.zap", "at")]);
    let choose = |name: Choice| settle("Main", &base, &ours, &theirs, &[name, Choice::Theirs]);
    for (choice, name) in [
        (Choice::Ours, "lower"),
        (Choice::Theirs, "upper"),
        (Choice::Text("r_top".to_owned()), "r_top"),
    ] {
        assert_eq!(choose(choice).unwrap(), files(name, "(5mm, 2mm)"));
    }
    assert_eq!(choose(Choice::Text("r 1".to_owned())), Err(Unsettled::Name(0)));
}

#[test]
fn lines_and_whole_files_are_settled_too() {
    let files = |toml: Option<&str>, readme: &str| {
        let mut out = Files::from([("README.md".to_owned(), Arc::from(readme))]);
        out.extend(toml.map(|t| ("zap.toml".to_owned(), Arc::from(t))));
        out
    };
    let base = files(Some("a = 1\n"), "one\ntwo\nthree\n");
    let ours = files(None, "one\n2\nthree\n");
    let theirs = files(Some("a = 2\n"), "one\nzwei\nthree\n");
    let asked = conflicts("Main", &base, &ours, &theirs);
    assert_eq!(asked.len(), 2);
    assert!(asked[0].takes_both() && !asked[1].takes_both());
    let settle = |choices: &[Choice]| settle("Main", &base, &ours, &theirs, choices).unwrap();
    assert_eq!(
        settle(&[Choice::Both, Choice::Ours]),
        files(None, "one\n2\nzwei\nthree\n")
    );
    assert_eq!(
        settle(&[Choice::Text("II".to_owned()), Choice::Theirs]),
        files(Some("a = 2\n"), "one\nII\nthree\n")
    );
}

/// A file large enough for the shared statements to be left out, with nested bodies, comments and lists between them.
fn large() -> String {
    let mut out = "// The board.\nuse a::b\n\nmodule Main() {\n".to_owned();
    for i in 0..120 {
        out += &format!(
            "    let r{i} = Resistor({i}kΩ, package: Chip) {{\n        a: n{i}\n        b: gnd\n    }}\n"
        );
        if i % 7 == 0 {
            out += "    // the same words\n\n";
        }
        if i % 40 == 39 {
            out += "    when r1.value < 5kΩ {\n        net x\n        net y // behind\n    }\n";
        }
    }
    out += "}\n";
    for i in 0..120 {
        out += &format!("place(r{i}, at: ({i}mm, 1mm))\n");
        out += &format!("let t{i} = track([\n    r{i}.a,\n    (1mm, {i}mm),\n])\n");
    }
    assert!(parses("main.zap", &out), "{out}");
    out
}

/// The merge without leaving anything out.
fn whole<G: Grammar>(base: &str, ours: &str, theirs: &str, prefer: Prefer) -> (String, Vec<Conflict>) {
    let versions = Versions::<3>::whole::<G>([base, ours, theirs]).unwrap();
    let [b, o, t] = versions.parts();
    let mut judge = Judge::preferring(prefer);
    let text = Merger::new(&mut judge).part(Some(b), o, t).unwrap();
    (text, judge.conflicts)
}

/// The merge as it is made, which leaves out what it can.
fn short<G: Grammar>(base: &str, ours: &str, theirs: &str, prefer: Prefer) -> (String, Vec<Conflict>) {
    let mut judge = Judge::preferring(prefer);
    match by_tree::<G, 3>([base, ours, theirs], &mut judge) {
        ByTree::Merged(text) => (text, judge.conflicts),
        _ => panic!("the versions parse and fit"),
    }
}

/// `text` with one line changed, dropped, followed by a new one, or commented.
fn disturbed(text: &str, at: usize, how: usize) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    // Only lines that are a statement each, so that the result parses.
    let whole: Vec<usize> = (0..lines.len())
        .filter(|i| {
            let line = lines[*i].trim_start();
            let (open, close) = (
                line.matches(['(', '{', '[']).count(),
                line.matches([')', '}', ']']).count(),
            );
            open == close
                && (line.starts_with("place") || line.starts_with("track") || line.starts_with("net"))
        })
        .collect();
    let at = whole[at % whole.len()];
    let line = lines[at];
    let new = match how % 4 {
        0 => line.replace("1mm", "7mm").replace("net x", "net xx"),
        1 => String::new(),
        2 => format!("{line}net fresh{at}\n"),
        _ => format!("// new\n{line}"),
    };
    [&lines[..at].concat(), new.as_str(), &lines[at + 1..].concat()].concat()
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(48))]
    /// Leaving out what the versions share changes neither the text nor the conflicts.
    #[test]
    fn a_short_merge_is_the_merge(
        ours in proptest::collection::vec((0usize..1000, 0usize..4), 1..4),
        theirs in proptest::collection::vec((0usize..1000, 0usize..4), 1..4),
        base_side in proptest::bool::ANY,
    ) {
            let base = large();
            let edit = |edits: &[(usize, usize)]| edits.iter().fold(base.clone(), |t, (at, how)| disturbed(&t, *at, *how));
            let (o, t) = (edit(&ours), edit(&theirs));
            for text in [&o, &t] {
                proptest::prop_assert!(parses("main.zap", text), "{:?}", lines::edits(&base, text));
            }
            let prefer = if base_side { Prefer::Base } else { Prefer::Ours };
            proptest::prop_assert!(o == base || Cut::new::<Zap>([&base, &o, &t]).is_some());
                        let (short, full) = (short::<Zap>(&base, &o, &t, prefer), whole::<Zap>(&base, &o, &t, prefer));
            proptest::prop_assert_eq!(short, full);
    }
}

#[test]
fn a_header_changed_around_shared_statements_keeps_them() {
    let base = large();
    let changed = ("Resistor(7kΩ,", "Resistor(9.1kΩ,");
    let ours = edit(&base, &[("module Main() {", "module Main(n: Int = 1) {")]);
    let theirs = edit(&base, &[changed]);
    let (text, _) = merge_text(&base, &ours, &theirs, Prefer::Ours);
    assert_eq!(text, edit(&ours, &[changed]));
    let one = |text: &str| Files::from([("main.zap".to_owned(), Arc::from(text))]);
    let gone = edit(&base, &[("module Main() {", "module Other(n: Int = 1) {")]);
    let found = changes(&one(&base), &one(&gone));
    assert!(
        found.iter().all(|c| !format!("{c:?}").contains("\\t")),
        "{found:?}"
    );
}

#[test]
fn a_base_of_bases_takes_no_side() {
    let base = BASE;
    let ours = edit(base, &[("10kΩ", "12kΩ"), ("1kΩ", "3kΩ")]);
    let theirs = edit(base, &[("10kΩ", "15kΩ")]);
    let (text, conflicts) = merge_text(base, &ours, &theirs, Prefer::Base);
    assert_eq!(text, edit(base, &[("1kΩ", "3kΩ")]));
    assert_eq!(conflicts.len(), 1);
    let named = |name: &str| rename::apply_for_test(base, "Main", "r1", name);
    let (text, conflicts) = merge_text(base, &named("r_a"), &named("r_b"), Prefer::Base);
    assert_eq!((text.as_str(), conflicts.len()), (base, 1));
}

#[test]
fn markers_stand_around_what_conflicts_only() {
    let base = BASE;
    let ours = edit(base, &[("10kΩ", "12kΩ"), ("5kΩ", "6kΩ")]);
    let theirs = edit(base, &[("10kΩ", "15kΩ"), ("1kΩ", "3kΩ")]);
    let side = |prefer| merge_text(base, &ours, &theirs, prefer).0;
    let text = marked([&side(Prefer::Ours), &side(Prefer::Theirs)], ["HEAD", "topic"], 7);
    let line = |value: &str| {
        let r1 = base.lines().find(|l| l.contains("let r1")).unwrap();
        r1.replace("10kΩ", value)
    };
    let expected = format!(
        "<<<<<<< HEAD\n{}\n=======\n{}\n>>>>>>> topic",
        line("12kΩ"),
        line("15kΩ")
    );
    let merged = edit(base, &[("1kΩ", "3kΩ"), ("5kΩ", "6kΩ")]);
    assert_eq!(text, edit(&merged, &[(&line("10kΩ"), &expected)]));
}

#[test]
fn a_rename_in_another_file_reaches_the_file_merged_alone() {
    let (main, layout) = (BASE, LAYOUT);
    let base = two_files(main, layout);
    let ours = two_files(
        &rename::apply_for_test(main, "Main", "r1", "r_top"),
        &layout.replace("r1", "r_top"),
    );
    let moved = edit(layout, &[("(1mm, 2mm)", "(7mm, 2mm)")]);
    let theirs = two_files(main, &moved);
    let versions = [&base, &ours, &theirs];
    let merged = merge_file("Main", "src/main.pcb.zap", versions, Prefer::Ours);
    assert_eq!(merged.conflicts, []);
    let text = moved.replace("r1", "r_top");
    assert_eq!(
        merged.files,
        Files::from([("src/main.pcb.zap".to_owned(), Arc::from(text))])
    );
    let told = difference("Main", &base, &ours);
    assert_eq!((told.renames.len(), told.changes), (1, vec![]));
}

/// What a person chooses goes into a file whose shared statements a merge without questions leaves out.
#[test]
fn a_large_file_is_settled_as_a_small_one() {
    let base = large();
    let with = |value: &str| edit(&base, &[("Resistor(60kΩ", value)]);
    let (ours, theirs) = (with("Resistor(61kΩ"), with("Resistor(62kΩ"));
    let versions = [base.as_str(), ours.as_str(), theirs.as_str()];
    let (names, text) = settled(versions, &[Choice::Text("63kΩ".to_owned())]);
    assert_eq!(names.len(), 1, "{names:?}");
    assert_eq!(text.unwrap(), with("Resistor(63kΩ"));
}

#[test]
fn renames_follow_each_other_to_the_last_name() {
    let rename = |scope: Option<&str>, old: &str, new: &str| rename::Rename {
        scope: scope.map(str::to_owned),
        old: old.to_owned(),
        new: new.to_owned(),
    };
    let mut all = Vec::new();
    for step in [
        vec![rename(Some("Amp"), "a", "b"), rename(Some("Amp"), "x", "y")],
        vec![rename(None, "Amp", "Gain")],
        // Two names swapped at once, in the component as it is called now.
        vec![rename(Some("Gain"), "b", "y"), rename(Some("Gain"), "y", "b")],
        vec![rename(Some("Gain"), "b", "x")],
    ] {
        rename::Rename::follow(&mut all, &step);
    }
    all.sort();
    // `x` has its first name again: nothing to tell.
    assert_eq!(all, [rename(None, "Amp", "Gain"), rename(Some("Amp"), "a", "y")]);
}
