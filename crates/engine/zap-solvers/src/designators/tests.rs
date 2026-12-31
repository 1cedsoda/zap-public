use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;

use super::*;
use crate::solver::{Answer, Ask, PinFile, Request, State, run};

fn parts(of: &[&str]) -> Numbers {
    let mut out = Numbers::default();
    for name in of {
        let prefix = name.split('_').next().unwrap().to_ascii_uppercase();
        let part = Numbered {
            prefix,
            ..Numbered::default()
        };
        out.parts.insert((*name).to_owned(), part);
        out.order.push((*name).to_owned());
    }
    out
}

fn ask<S: Solver<Item = String>>(
    solver: &S,
    input: &S::Input<'_>,
    file: Option<&PinFile>,
    user: &str,
) -> Answer<String> {
    let request = Request {
        user,
        ask: &Ask::Build,
        frozen: false,
        budget: Budget::default(),
    };
    run(solver, input, file, request)
}

fn texts(pins: &Pins<String>) -> BTreeMap<&str, &str> {
    pins.results().map(|(name, text)| (name, text.as_str())).collect()
}

/// Solves and pins, one after the other.
fn after(edits: &[Numbers]) -> (PinFile, Pins<String>) {
    let mut file = None;
    let mut last = Pins::default();
    for input in edits {
        let answer = ask(&NumberSolver, input, file.as_ref(), "Default");
        assert_eq!(answer.conflicts, []);
        file = answer.pinned(file.as_ref(), ID, "Default").or(file);
        last = answer.result;
    }
    (file.unwrap(), last)
}

#[test]
fn numbers_stay_and_are_not_used_again() {
    let (file, all) = after(&[
        parts(&["r_a", "r_b", "r_c", "c_a"]),
        parts(&["r_a", "r_b", "c_a"]),
        parts(&["r_0", "r_a", "r_b", "c_a"]),
    ]);
    let want = [("c_a", "C1"), ("r_0", "R4"), ("r_a", "R1"), ("r_b", "R2")];
    assert_eq!(texts(&all), want.into());
    let read = PinFile::from_text(&file.to_text()).unwrap();
    assert_eq!(read, file);
    assert_eq!(read.claims()[0].high["R"], 4);
}

#[test]
fn a_part_of_another_class_gets_a_new_number() {
    let mut changed = parts(&["r_a", "r_b"]);
    changed.parts.get_mut("r_a").unwrap().prefix = "FB".to_owned();
    let (_, all) = after(&[parts(&["r_a", "r_b"]), changed, parts(&["r_a", "r_b"])]);
    assert_eq!(texts(&all), [("r_a", "R3"), ("r_b", "R2")].into());
}

#[test]
fn an_assigned_text_is_the_only_one_that_moves_another() {
    let mut fixed = parts(&["r_a", "r_b", "r_c"]);
    fixed.parts.get_mut("r_c").unwrap().assigned = Some("R1".to_owned());
    let (_, fresh) = after(std::slice::from_ref(&fixed));
    assert_eq!(
        texts(&fresh),
        [("r_a", "R2"), ("r_b", "R3"), ("r_c", "R1")].into()
    );
    let (_, later) = after(&[
        parts(&["r_a", "r_b", "r_c"]),
        fixed,
        parts(&["r_a", "r_b", "r_c"]),
    ]);
    // `r_c` keeps what it was assigned when the assignment goes.
    assert_eq!(
        texts(&later),
        [("r_a", "R4"), ("r_b", "R2"), ("r_c", "R1")].into()
    );
}

#[test]
fn a_name_that_is_a_designator_counts() {
    let mut named = parts(&["r_a", "r_x"]);
    named.parts.get_mut("r_x").unwrap().named = Some("R7".to_owned());
    let (_, all) = after(&[named]);
    assert_eq!(texts(&all), [("r_a", "R8"), ("r_x", "R7")].into());
}

#[test]
fn another_context_numbers_a_new_part_alike() {
    let (file, _) = after(&[parts(&["r_a"])]);
    let series = ask(&NumberSolver, &parts(&["r_a", "r_pro"]), Some(&file), "Series");
    let file = series.pinned(Some(&file), ID, "Series").unwrap();
    // `Default` gets the part of `Series` and one of its own.
    let mut both = parts(&["r_0", "r_a", "r_pro"]);
    both.elsewhere = file.claims().iter().filter_map(|c| c.read()).collect();
    let all = ask(&NumberSolver, &both, Some(&file), "Default").result;
    assert_eq!(
        texts(&all),
        [("r_0", "R3"), ("r_a", "R1"), ("r_pro", "R2")].into()
    );
}

#[test]
fn locked_takes_the_pins_of_any_policy_and_gives_none() {
    let (file, _) = after(&[parts(&["r_a", "r_b"])]);
    let locked = |of: &[&str]| Numbers {
        locked: true,
        ..parts(of)
    };
    let same = ask(&NumberSolver, &locked(&["r_a", "r_b"]), Some(&file), "Panel");
    assert_eq!(same.state, State::Reused);
    let more = ask(
        &NumberSolver,
        &locked(&["r_a", "r_b", "r_c"]),
        Some(&file),
        "Panel",
    )
    .result;
    assert_eq!(texts(&more), [("r_a", "R1"), ("r_b", "R2")].into());
    assert!(more.items["r_c"].unsolved.is_some());
}

#[test]
fn two_branches_that_gave_one_number_twice_are_told_apart() {
    let (base, _) = after(&[parts(&["r_a"])]);
    let with = |of: &[&str]| {
        let answer = ask(&NumberSolver, &parts(of), Some(&base), "Default");
        answer.pinned(Some(&base), ID, "Default").unwrap()
    };
    let merged = crate::solver::pins::merge(Some(&base), &with(&["r_a", "r_x"]), &with(&["r_a", "r_y"]));
    let all = ask(
        &NumberSolver,
        &parts(&["r_a", "r_x", "r_y"]),
        Some(&merged.file),
        "Default",
    );
    assert_eq!(all.conflicts, []);
    assert_eq!(
        texts(&all.result),
        [("r_a", "R1"), ("r_x", "R2"), ("r_y", "R3")].into()
    );
}

fn marks(of: &[(&str, &str)]) -> Marks {
    let marked = |(path, module): &(&str, &str)| Marked {
        path: (*path).to_owned(),
        module: (*module).to_owned(),
    };
    Marks {
        of: of.iter().map(marked).collect(),
        lettered: true,
    }
}

#[test]
fn boards_keep_their_marks_when_the_panel_grows() {
    let small = marks(&[("b[(0, 0)]", "Main"), ("b[(1, 0)]", "Tag")]);
    let first = ask(&MarkSolver, &small, None, "Panel");
    assert_eq!(
        texts(&first.result),
        [("b[(0, 0)]", "A1"), ("b[(1, 0)]", "B1")].into()
    );
    let file = first.pinned(None, ID, "Panel").unwrap();
    let large = marks(&[
        ("a", "Coupon"),
        ("b[(0, 0)]", "Main"),
        ("b[(0, 1)]", "Main"),
        ("b[(1, 0)]", "Tag"),
    ]);
    let grown = ask(&MarkSolver, &large, Some(&file), "Panel").result;
    let want = [
        ("a", "C1"),
        ("b[(0, 0)]", "A1"),
        ("b[(0, 1)]", "A2"),
        ("b[(1, 0)]", "B1"),
    ];
    assert_eq!(texts(&grown), want.into());
}

#[test]
fn letters_go_on_after_z() {
    let some = [0, 25, 26, 27, 701, 702].map(letters);
    assert_eq!(some, ["A", "Z", "AA", "AB", "ZZ", "AAA"]);
}

proptest! {
    /// Whatever parts come and go: no number changes, none stands twice, none comes back.
    #[test]
    fn edits_never_renumber(edits in prop::collection::vec(prop::collection::btree_set(0..12u8, 0..9), 1..8)) {
        let mut file: Option<PinFile> = None;
        let mut had: BTreeMap<String, String> = BTreeMap::new();
        let mut used: BTreeSet<String> = BTreeSet::new();
        for edit in edits {
            let names: Vec<String> = edit.iter().map(|i| format!("{}_{i}", if i % 3 == 0 { "c" } else { "r" })).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let answer = ask(&NumberSolver, &parts(&names), file.as_ref(), "Default");
            prop_assert!(answer.conflicts.is_empty());
            let now: BTreeMap<String, String> = answer.result.results().map(|(n, t)| (n.to_owned(), t.clone())).collect();
            prop_assert_eq!(now.len(), names.len());
            for (name, text) in &now {
                match had.get(name) {
                    Some(before) => prop_assert_eq!(before, text),
                    None => prop_assert!(used.insert(text.clone()), "{} again", text),
                }
            }
            file = answer.pinned(file.as_ref(), ID, "Default").or(file);
            had = now;
        }
    }
}
