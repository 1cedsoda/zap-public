use std::collections::{BTreeMap, BTreeSet};

use zap_geom::board::fingerprint::Fingerprint;

use super::pins::{self, MergedPins};
use super::*;

/// Gives every name a number of its own, the least that is free; a stated number is fixed.
struct Numbers;

type Wanted = BTreeMap<String, Option<u64>>;

fn asked(stated: Option<u64>) -> String {
    stated.map(|n| n.to_string()).unwrap_or_default()
}

impl Solver for Numbers {
    const ID: SolverId = SolverId {
        name: "numbers",
        version: 1,
    };
    const CLASS: RunClass = RunClass::Background;
    type Input<'a> = Wanted;
    type Item = u64;

    fn inputs(&self, input: &Wanted) -> Fingerprint {
        let mut read = Fingerprint::new();
        read.debug(input);
        read
    }

    fn objective(&self, input: &Wanted) -> Objective {
        Objective {
            wishes: input.keys().map(|name| (name.clone(), 1)).collect(),
            rate: None,
        }
    }

    fn solve(
        &self,
        input: &Wanted,
        previous: Option<&Pins<u64>>,
        _: &Objective,
        bounds: &Bounds,
        _: Budget,
    ) -> Solved<u64> {
        let mut result = Pins::default();
        let mut taken: BTreeSet<u64> = input.values().flatten().copied().collect();
        for (name, stated) in input {
            let before = previous.and_then(|p| p.items.get(name));
            let kept = before.filter(|p| !bounds.allows(name) || p.asked == asked(*stated));
            if let Some(kept) =
                kept.filter(|k| k.result.is_some_and(|n| *stated == Some(n) || taken.insert(n)))
            {
                result.items.insert(name.clone(), kept.clone());
            }
        }
        for (name, stated) in input {
            if result.items.contains_key(name) {
                continue;
            }
            let number = stated.or_else(|| (1..).find(|n| taken.insert(*n)));
            if let Some(number) = number {
                result
                    .items
                    .insert(name.clone(), Pin::solved(asked(*stated), number));
            }
        }
        Solved {
            result,
            derivation: Vec::new(),
        }
    }

    fn verify(&self, input: &Wanted, result: &Pins<u64>) -> Vec<Conflict> {
        let mut seen = BTreeMap::new();
        let mut out = Vec::new();
        for (name, number) in result.results() {
            let stated = input.get(name).copied().flatten();
            if stated.is_some_and(|s| s != *number) || seen.insert(*number, name).is_some() {
                out.push(Conflict {
                    item: name.to_owned(),
                    why: format!("{number} is taken"),
                });
            }
        }
        out
    }

    fn follow(&self, input: &Wanted, previous: &Pins<u64>) -> Pins<u64> {
        let mut left = previous.clone();
        left.items.retain(|name, _| input.contains_key(name));
        left
    }

    fn measure(&self, _: &Wanted, result: &Pins<u64>) -> Measure {
        let score = |n: &u64| 1000 - u32::try_from(*n).unwrap_or(1000).min(1000);
        Measure {
            cost: None,
            scores: result
                .results()
                .map(|(name, n)| (name.to_owned(), score(n)))
                .collect(),
        }
    }
}

/// The same, run only when asked.
struct Asked;

impl Solver for Asked {
    const ID: SolverId = Numbers::ID;
    const CLASS: RunClass = RunClass::Explicit;
    type Input<'a> = Wanted;
    type Item = u64;

    fn inputs(&self, input: &Wanted) -> Fingerprint {
        Numbers.inputs(input)
    }

    fn solve(
        &self,
        input: &Wanted,
        previous: Option<&Pins<u64>>,
        objective: &Objective,
        bounds: &Bounds,
        budget: Budget,
    ) -> Solved<u64> {
        Numbers.solve(input, previous, objective, bounds, budget)
    }

    fn verify(&self, input: &Wanted, result: &Pins<u64>) -> Vec<Conflict> {
        Numbers.verify(input, result)
    }

    fn follow(&self, input: &Wanted, previous: &Pins<u64>) -> Pins<u64> {
        Numbers.follow(input, previous)
    }
}

fn wanted(names: &[&str]) -> Wanted {
    names.iter().map(|n| ((*n).to_owned(), None)).collect()
}

fn request<'a>(user: &'a str, ask: &'a Ask) -> Request<'a> {
    Request {
        user,
        ask,
        frozen: false,
        budget: Budget::default(),
    }
}

fn numbers(of: &Pins<u64>) -> Vec<(&str, u64)> {
    of.results().map(|(name, n)| (name, *n)).collect()
}

/// `names` solved from nothing and pinned for `user`.
fn pinned(names: &[&str], user: &str, file: Option<&PinFile>) -> PinFile {
    run(&Numbers, &wanted(names), file, request(user, &Ask::Build))
        .pinned(file, Numbers::ID, user)
        .expect("something to pin")
}

#[test]
fn a_change_moves_nothing_it_does_not_touch() {
    let file = pinned(&["b", "c"], "Default", None);
    let answer = run(
        &Numbers,
        &wanted(&["a", "b", "c"]),
        Some(&file),
        request("Default", &Ask::Build),
    );
    assert_eq!(answer.state, State::Solved);
    assert_eq!(numbers(&answer.result), [("a", 3), ("b", 1), ("c", 2)]);
    assert_eq!(answer.changed, BTreeSet::from(["a".to_owned()]));
}

#[test]
fn equal_inputs_share_one_pin_and_write_nothing() {
    let file = pinned(&["a", "b"], "Proto", None);
    let again = run(
        &Numbers,
        &wanted(&["a", "b"]),
        Some(&file),
        request("Proto", &Ask::Build),
    );
    assert_eq!(again.state, State::Reused);
    assert!(again.pinned(Some(&file), Numbers::ID, "Proto").is_none());

    let series = run(
        &Numbers,
        &wanted(&["a", "b"]),
        Some(&file),
        request("Series", &Ask::Build),
    );
    assert_eq!(series.state, State::Reused);
    let file = series
        .pinned(Some(&file), Numbers::ID, "Series")
        .expect("a new user");
    assert_eq!(file.claims().len(), 1);

    // One of them moves on; the other keeps what it had.
    let file = pinned(&["a", "b", "c"], "Proto", Some(&file));
    assert_eq!(file.claims().len(), 2);
    assert_eq!(
        diverged(&file, |_, _| true),
        [("Proto".to_owned(), "Series".to_owned())]
    );
    assert!(diverged(&file, |_, _| false).is_empty());
}

#[test]
fn an_explicit_solver_goes_stale_until_asked() {
    let file = pinned(&["a", "b"], "Default", None);
    let input = wanted(&["b", "c"]);
    let built = run(&Asked, &input, Some(&file), request("Default", &Ask::Build));
    assert_eq!(built.state, State::Stale);
    assert_eq!(numbers(&built.result), [("b", 2)]);
    assert!(built.pinned(Some(&file), Asked::ID, "Default").is_none());

    let solved = run(
        &Asked,
        &input,
        Some(&file),
        request("Default", &Ask::Solve(Bounds::All)),
    );
    assert_eq!(solved.state, State::Solved);
    assert_eq!(numbers(&solved.result), [("b", 2), ("c", 1)]);
}

#[test]
fn a_result_nobody_pinned_is_provisional_for_an_explicit_solver() {
    let built = run(&Asked, &wanted(&["a"]), None, request("Default", &Ask::Build));
    assert_eq!(built.state, State::Provisional);
    assert_eq!(numbers(&built.result), [("a", 1)]);
    assert!(built.pinned(None, Asked::ID, "Default").is_none());
}

#[test]
fn a_frozen_context_solves_nothing() {
    let file = pinned(&["a"], "Default", None);
    let frozen = Request {
        frozen: true,
        ..request("Default", &Ask::Build)
    };
    let same = run(&Numbers, &wanted(&["a"]), Some(&file), frozen);
    assert_eq!(same.state, State::Reused);
    let other = run(&Numbers, &wanted(&["a", "b"]), Some(&file), frozen);
    assert_eq!(other.state, State::Stale);
    assert_eq!(numbers(&other.result), [("a", 1)]);
}

#[test]
fn fresh_reproduces_and_shows_what_least_change_cost() {
    let names = ["a", "b", "c"];
    let first = pinned(&names, "Default", None);
    let grown = pinned(&["c"], "Default", Some(&first));
    let input = wanted(&["c"]);
    let kept = run(&Numbers, &input, Some(&grown), request("Default", &Ask::Build));
    assert_eq!(numbers(&kept.result), [("c", 3)]);
    let fresh = run(
        &Numbers,
        &input,
        Some(&grown),
        request("Default", &Ask::Fresh(Bounds::All)),
    );
    assert_eq!(numbers(&fresh.result), [("c", 1)]);
    let gap = gap(&Numbers, &input, &kept.result, Budget::default());
    assert_eq!((gap.pinned.missed, gap.fresh.missed), (3, 1));

    // From nothing the same input gives the same file, whatever was pinned before.
    let again = run(
        &Numbers,
        &wanted(&names),
        Some(&grown),
        request("Default", &Ask::Fresh(Bounds::All)),
    );
    assert_eq!(again.pinned(None, Numbers::ID, "Default"), Some(first));
}

#[test]
fn only_the_items_asked_for_change() {
    let mut file = PinFile::new(Numbers::ID);
    let mut held = Pins::default();
    for (name, n) in [("a", 7), ("b", 8)] {
        held.items.insert(name.to_owned(), Pin::solved("", n));
    }
    let input = wanted(&["a", "b"]);
    file.pin(Numbers::ID, "Default", &InputHash("old".to_owned()), &held);
    let ask = Ask::Fresh(Bounds::Only(BTreeSet::from(["a".to_owned()])));
    let answer = run(&Numbers, &input, Some(&file), request("Default", &ask));
    assert_eq!(numbers(&answer.result), [("a", 1), ("b", 8)]);
}

#[test]
fn text_edited_by_hand_is_verified() {
    let file = pinned(&["a", "b"], "Default", None);
    let text = file.to_text().replace("result = 2", "result = 1");
    let edited = PinFile::from_text(&text).unwrap();
    let answer = run(
        &Numbers,
        &wanted(&["a", "b"]),
        Some(&edited),
        request("Default", &Ask::Build),
    );
    assert_eq!(answer.state, State::Solved);
    assert_eq!(numbers(&answer.result), [("a", 1), ("b", 2)]);
}

#[test]
fn a_file_reads_back_as_written() {
    let mut file = pinned(&["a \"quoted\" -> b", "c[(0, 1)].d"], "Default", None);
    let mut more = Pins::default();
    more.items
        .insert("x".to_owned(), Pin::<u64>::unsolved("1", "no way"));
    more.high.insert("R".to_owned(), 12);
    file.pin(Numbers::ID, "Series", &InputHash("0f".to_owned()), &more);
    let text = file.to_text();
    assert_eq!(PinFile::from_text(&text).unwrap(), file, "{text}");
    assert_eq!(PinFile::from_text(&text).unwrap().to_text(), text);
    let unknown = PinFile::from_text(&format!("later = 1\n{text}")).unwrap_err();
    assert_eq!(unknown.code(), "pins.shape");
}

#[test]
fn a_result_keeps_the_version_that_made_it_when_another_user_solves_again() {
    let old = pinned(&["a"], "Default", None).to_text();
    let old = old.replace("version = 1", "version = 0");
    let mut file = PinFile::from_text(&old).unwrap();
    file.pin(
        Numbers::ID,
        "Series",
        &InputHash("0f".to_owned()),
        &Pins::<u64>::default(),
    );
    let text = file.to_text();
    let read = PinFile::from_text(&text).unwrap();
    assert_eq!(read, file, "{text}");
    let version = |user: &str| read.for_user(user).unwrap().version;
    assert_eq!((version("Default"), version("Series")), (0, 1), "{text}");
    let MergedPins { file: merged, .. } = pins::merge(None, &read, &read);
    assert_eq!(merged, read);
}

#[test]
fn a_seeded_conflict_solves_again_from_the_base() {
    let base = pinned(&["a", "b"], "Default", None);
    let ours = pinned(&["a", "b", "c"], "Default", Some(&base));
    let theirs = pinned(
        &["a", "b", "c", "d"],
        "Default",
        Some(&pinned(&["a", "b", "d"], "Default", Some(&base))),
    );
    let MergedPins { file, unsettled } = pins::merge(Some(&base), &ours, &theirs);
    assert_eq!(unsettled, ["Default: c"]);
    assert!(file.claims()[0].is_unsettled());

    let merged = wanted(&["a", "b", "c", "d"]);
    let explicit = run(&Asked, &merged, Some(&file), request("Default", &Ask::Build));
    assert_eq!(explicit.state, State::Stale);
    let answer = run(&Numbers, &merged, Some(&file), request("Default", &Ask::Build));
    assert_eq!(answer.state, State::Solved);
    let found = numbers(&answer.result);
    assert_eq!(found[..2], [("a", 1), ("b", 2)]);
    assert!(Numbers.verify(&merged, &answer.result).is_empty());
}

#[test]
fn a_change_on_one_side_merges_without_a_question() {
    let base = pinned(&["a", "b"], "Default", None);
    let ours = pinned(&["a", "b", "c"], "Default", Some(&base));
    let merged = pins::merge(Some(&base), &ours, &base);
    assert_eq!((merged.file, merged.unsettled), (ours.clone(), Vec::new()));
    // Another context on the other side: both are there.
    let theirs = run(
        &Numbers,
        &wanted(&["a", "b"]),
        Some(&base),
        request("Series", &Ask::Build),
    )
    .pinned(Some(&base), Numbers::ID, "Series")
    .unwrap();
    let merged = pins::merge(Some(&base), &ours, &theirs);
    assert!(merged.unsettled.is_empty());
    assert_eq!(merged.file.claims().len(), 2);
}

#[test]
fn only_files_of_a_solver_are_pin_files() {
    assert_eq!(
        pins::parse_path(&pins::path("route", "Main")),
        Some(("route", "Main"))
    );
    for other in [
        "zap.lock",
        "zap.lock/packages.toml",
        "zap.lock/a/b/c.toml",
        "lock/a/b.toml",
    ] {
        assert_eq!(pins::parse_path(other), None, "{other}");
    }
}
