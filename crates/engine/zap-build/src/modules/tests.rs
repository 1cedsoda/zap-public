use std::collections::{BTreeMap, BTreeSet};

use zap_base::world::{ContentHash, MemoryWorld};

use super::{Module, Named, Standing, accepted, lock_findings, trusting};

fn named(path: &str, bytes: &str, standing: Standing) -> Module {
    Module {
        named: Named {
            path: path.to_owned(),
            dependency: None,
            hash: Some(ContentHash::of(bytes.as_bytes())),
            size: bytes.len(),
            standing,
            defs: Vec::new(),
        },
        declares: Vec::new(),
        changed: false,
    }
}

#[test]
fn trust_is_added_to_a_manifest_that_stays_as_it_was() {
    let [a, b] = ["a", "b"].map(|t| ContentHash::of(t.as_bytes()));
    let trust = |text: &str, path: &str, hash| trusting(text, &BTreeMap::from([(path.to_owned(), hash)]));
    let text = "[package]\nname = \"x\" # mine\n\n[lints]\nunused_let = \"deny\"\n";
    let first = trust(text, "lib/m.wasm", a).unwrap();
    assert_eq!(first, format!("{text}\n[trust]\n\"lib/m.wasm\" = \"{a}\"\n"));
    assert_eq!(accepted(&first), BTreeSet::from([a]));
    // Another file at the same path: the old one is not trusted any more.
    let second = trust(&first, "lib/m.wasm", b).unwrap();
    assert_eq!(accepted(&second), BTreeSet::from([b]));
    let both = trust(&second, "../rf/n.wasm", a).unwrap();
    assert_eq!(accepted(&both), BTreeSet::from([a, b]));

    assert_eq!(trust("[package", "m.wasm", a), None);
    assert_eq!(trust("trust = 1\n", "m.wasm", a), None);
    assert_eq!(accepted("[trust]\nx = \"12\"\n"), BTreeSet::new());
}

#[test]
fn a_lock_with_other_modules_is_stale() {
    let hash = ContentHash::of(b"a");
    let lock = format!("version = 1\nboards = 1\n\n[modules]\n\"m.wasm\" = \"{hash}\"\n");
    let world = MemoryWorld::from_files([("zap.lock/parts.toml", lock.into_bytes())]).unwrap();
    let found = |modules: &[Module]| -> Vec<String> {
        let found = lock_findings(&world, modules);
        assert!(found.iter().all(|d| d.code.as_str() == "lock.stale"));
        found.into_iter().map(|d| d.message).collect()
    };
    let same = named("m.wasm", "a", Standing::Trusted);
    assert_eq!(found(std::slice::from_ref(&same)), Vec::<String>::new());
    let more = [same, named("n.wasm", "b", Standing::Trusted)];
    assert_eq!(found(&more), ["the module `n.wasm` is not in zap.lock"]);
    let other = [named("m.wasm", "b", Standing::Trusted)];
    assert_eq!(
        found(&other),
        ["the module `m.wasm` is another one than zap.lock was written with"]
    );
    assert_eq!(
        found(&[]),
        ["zap.lock has the module `m.wasm`, which the design no longer names"]
    );
}
