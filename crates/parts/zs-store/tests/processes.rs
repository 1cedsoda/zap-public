//! Two processes on one home, the way the CLI worker and the web app share it.

use std::path::Path;
use std::process::Command;
use zs_model::{EntityKind, Id, Identity, IdentityStatus, Key};
use zs_store::{Event, Reads, Store};

const HOME: &str = "ZS_STORE_TEST_HOME";
const NAME: &str = "ZS_STORE_TEST_NAME";
const EACH: usize = 40;

fn part(number: &str) -> Event {
    Event::IdentityCreated {
        identity: Identity {
            id: Id(String::new()),
            kind: EntityKind::Part,
            label: number.into(),
            keys: vec![Key::new("mpn", format!("acme/{number}"))],
            status: IdentityStatus::Active,
            parents: vec![],
        },
    }
}

/// Every process sees the shared part and adds its own ones.
fn write(home: &Path, name: &str) {
    let s = Store::open(home).unwrap();
    for n in 0..EACH {
        s.append(vec![part("SHARED"), part(&format!("{name}-{n}"))])
            .unwrap();
    }
}

#[test]
fn processes_append_side_by_side() {
    if let (Some(home), Ok(name)) = (std::env::var_os(HOME), std::env::var(NAME)) {
        return write(Path::new(&home), &name);
    }
    let home = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let children: Vec<_> = ["A", "B", "C"]
        .into_iter()
        .map(|name| {
            Command::new(&exe)
                .args(["--exact", "processes_append_side_by_side"])
                .env(HOME, home.path())
                .env(NAME, name)
                .spawn()
                .unwrap()
        })
        .collect();
    for mut c in children {
        assert!(c.wait().unwrap().success());
    }
    let s = Store::open(home.path()).unwrap();
    assert_eq!(s.identities(EntityKind::Part).len(), 3 * EACH + 1);
    let log = s.facts().since(0).unwrap();
    assert_eq!(log.len(), 3 * EACH * 2);
    assert!(
        log.iter().zip(1..).all(|(e, n)| e.seq == n),
        "no gap and no number twice"
    );
}
