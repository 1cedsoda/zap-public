use super::{describe, merge, merge_text};
use crate::supply::lock::Lock;

fn lock(modules: &[(&str, &str)]) -> Lock {
    let mut out = Lock::new(0);
    let of = modules
        .iter()
        .map(|(path, hash)| ((*path).to_owned(), (*hash).to_owned()));
    out.modules = of.collect();
    out
}

#[test]
fn modules_of_both_sides_are_taken() {
    let base = lock(&[("a.wasm", "1"), ("b.wasm", "1"), ("c.wasm", "1")]);
    let ours = lock(&[("a.wasm", "2"), ("b.wasm", "1"), ("c.wasm", "1"), ("d.wasm", "1")]);
    let theirs = lock(&[("a.wasm", "1"), ("b.wasm", "2")]);
    let merged = merge(Some(&base), &ours, &theirs);
    assert_eq!(merged.unsettled, Vec::<String>::new());
    assert_eq!(
        merged.lock,
        lock(&[("a.wasm", "2"), ("b.wasm", "2"), ("d.wasm", "1")])
    );
}

#[test]
fn a_module_both_sides_changed_goes_back_to_the_base() {
    let base = lock(&[("a.wasm", "1")]);
    let ours = lock(&[("a.wasm", "2"), ("n.wasm", "1")]);
    let theirs = lock(&[("a.wasm", "3"), ("n.wasm", "2")]);
    let merged = merge(Some(&base), &ours, &theirs);
    assert_eq!(merged.lock, base);
    assert_eq!(merged.unsettled, ["modules.a.wasm", "modules.n.wasm"]);
}

#[test]
fn what_this_build_does_not_know_is_not_dropped() {
    let text = lock(&[("a.wasm", "1")]).to_toml().unwrap();
    assert!(merge_text(Some(&text), &text, &text).is_ok());
    let newer = format!("{text}\n[packages.a]\nversion = \"1.0.0\"\n");
    assert!(merge_text(Some(&text), &newer, &text).is_err());
}

#[test]
fn a_difference_reads_by_module() {
    let (before, after) = (
        lock(&[("a.wasm", "1"), ("b.wasm", "1")]),
        lock(&[("a.wasm", "2"), ("b.wasm", "1"), ("c.wasm", "3")]),
    );
    assert_eq!(
        describe(&before, &after),
        ["~ a.wasm: 1 becomes 2", "~ c.wasm: none becomes 3"]
    );
}
