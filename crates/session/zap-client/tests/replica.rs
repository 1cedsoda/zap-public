// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The replica against a model: random text deltas keep it equal to the model's texts, and a delta that
//! does not fit (another revision, a range past the end or inside a character, unsorted or overlapping
//! ranges, a file it does not have) changes nothing at all, so the client can resubscribe from a clean
//! state.

use std::collections::BTreeMap;

use proptest::prelude::*;
use zap_client::Replica;
use zap_protocol::{Cause, Change, Delta, FileDelta, FileState, Revision, Snapshot, TextRange};

const FILES: [&str; 3] = ["src/main.zap", "src/lib.zap", "zap.toml"];

/// One step of the model: an edit given by character positions, a new file, or a deletion.
#[derive(Clone, Debug)]
enum Step {
    Edit {
        file: usize,
        at: usize,
        len: usize,
        insert: String,
    },
    Create {
        file: usize,
        text: String,
    },
    Delete {
        file: usize,
    },
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        6 => (0usize..3, any::<usize>(), 0usize..6, "[a-zΩµ→ \n]{0,6}")
            .prop_map(|(file, at, len, insert)| Step::Edit { file, at, len, insert }),
        1 => (0usize..3, "[a-zΩ\n]{0,12}").prop_map(|(file, text)| Step::Create { file, text }),
        1 => (0usize..3).prop_map(|file| Step::Delete { file }),
    ]
}

fn byte_of(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |(i, _)| i)
}

/// Applies `step` to the model and returns the delta the server would send for it (`None` when the step
/// does not apply: an edit of a missing file, a creation of an existing one).
fn advance(model: &mut BTreeMap<String, String>, revision: u64, step: &Step) -> Option<Delta> {
    let (path, change) = match step {
        Step::Edit {
            file,
            at,
            len,
            insert,
        } => {
            let path = FILES[*file].to_owned();
            let text = model.get_mut(&path)?;
            let count = text.chars().count();
            let at = at % (count + 1);
            let end = (at + len).min(count);
            let (start, stop) = (byte_of(text, at), byte_of(text, end));
            text.replace_range(start..stop, insert);
            let change = Change::Edit {
                edits: vec![TextRange {
                    start: start as u32,
                    end: stop as u32,
                    insert: insert.clone(),
                }],
            };
            (path, change)
        }
        Step::Create { file, text } => {
            let path = FILES[*file].to_owned();
            if model.contains_key(&path) {
                return None;
            }
            model.insert(path.clone(), text.clone());
            (path, Change::Create { text: text.clone() })
        }
        Step::Delete { file } => {
            let path = FILES[*file].to_owned();
            model.remove(&path)?;
            (path, Change::Delete)
        }
    };
    Some(Delta {
        base: Revision(revision),
        revision: Revision(revision + 1),
        cause: Cause::Disk,
        files: vec![FileDelta { path, change }],
        findings: None,
        proposals: None,
        checking: false,
        scenes: Vec::new(),
    })
}

fn start() -> (Replica, BTreeMap<String, String>) {
    let model: BTreeMap<String, String> = [
        ("src/main.zap", "module Main() {\n  Ω\n}\n"),
        ("zap.toml", "[package]\n"),
    ]
    .into_iter()
    .map(|(p, t)| (p.to_owned(), t.to_owned()))
    .collect();
    let mut replica = Replica::default();
    replica.reset(Snapshot {
        revision: Revision(0),
        files: Some(
            model
                .iter()
                .map(|(path, text)| FileState {
                    path: path.clone(),
                    text: text.clone(),
                })
                .collect(),
        ),
        findings: None,
        scenes: Vec::new(),
        proposals: Vec::new(),
        checking: false,
    });
    (replica, model)
}

fn texts(replica: &Replica) -> BTreeMap<String, String> {
    replica
        .files
        .iter()
        .map(|(p, f)| (p.clone(), f.text.clone()))
        .collect()
}

/// A delta that cannot fit the replica at `revision` with `text` in `path`.
fn misfit(kind: u8, revision: u64, path: &str, text: &str) -> Delta {
    let edit = |edits: Vec<TextRange>| Change::Edit { edits };
    let range = |start: usize, end: usize| TextRange {
        start: start as u32,
        end: end as u32,
        insert: "x".to_owned(),
    };
    let inside_char = text
        .char_indices()
        .find(|(_, c)| c.len_utf8() > 1)
        .map(|(i, _)| i + 1);
    let (base, path, change) = match kind % 6 {
        0 => (revision + 1, path.to_owned(), edit(vec![range(0, 0)])),
        1 => (
            revision,
            path.to_owned(),
            edit(vec![range(text.len() + 1, text.len() + 2)]),
        ),
        2 => (revision, path.to_owned(), edit(vec![range(2, 1)])),
        3 => (revision, path.to_owned(), edit(vec![range(1, 2), range(0, 1)])),
        4 => (revision, "src/absent.zap".to_owned(), edit(vec![range(0, 0)])),
        _ => match inside_char {
            Some(i) => (revision, path.to_owned(), edit(vec![range(i, i)])),
            None => (revision + 7, path.to_owned(), edit(vec![range(0, 0)])),
        },
    };
    Delta {
        base: Revision(base),
        revision: Revision(base + 1),
        cause: Cause::Disk,
        // A good change of another file first: the misfit must undo it too.
        files: vec![
            FileDelta {
                path: "src/new.zap".to_owned(),
                change: Change::Create {
                    text: "changed".to_owned(),
                },
            },
            FileDelta { path, change },
        ],
        findings: None,
        proposals: None,
        checking: false,
        scenes: Vec::new(),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

    #[test]
    fn deltas_keep_the_replica_equal_to_the_model(steps in prop::collection::vec(step(), 0..40)) {
        let (mut replica, mut model) = start();
        let mut revision = 0;
        for step in &steps {
            if let Some(delta) = advance(&mut model, revision, step) {
                prop_assert!(replica.apply(&delta), "{delta:?}");
                revision += 1;
                prop_assert_eq!(replica.revision, Revision(revision));
                prop_assert_eq!(texts(&replica), model.clone());
            }
        }
    }

    #[test]
    fn a_delta_that_does_not_fit_changes_nothing(
        steps in prop::collection::vec(step(), 0..10),
        kind in any::<u8>(),
    ) {
        let (mut replica, mut model) = start();
        let mut revision = 0;
        for step in &steps {
            if let Some(delta) = advance(&mut model, revision, step) {
                replica.apply(&delta);
                revision += 1;
            }
        }
        let before = replica.clone();
        let Some((path, text)) = model.iter().next() else {
            return Ok(());
        };
        let delta = misfit(kind, revision, path, text);
        prop_assert!(!replica.apply(&delta), "{delta:?} was applied to {text:?}");
        prop_assert_eq!(replica, before);
    }
}

/// A connection to nobody.
#[derive(Debug)]
struct Nobody;

impl zap_client::Connection for Nobody {
    fn send(&mut self, _: zap_protocol::ClientMessage) -> Result<(), zap_client::ConnectionError> {
        Ok(())
    }
}

#[test]
fn the_state_of_the_repository_is_kept() {
    let mut client = zap_client::Client::new(Nobody);
    assert_eq!(client.replica().vcs, None);
    let state = zap_protocol::VcsState {
        branch: Some("main".to_owned()),
        ..zap_protocol::VcsState::default()
    };
    let events = client.receive(zap_protocol::ServerMessage::Vcs {
        state: Box::new(state.clone()),
    });
    assert_eq!(events, [zap_client::Event::Vcs]);
    assert_eq!(client.replica().vcs, Some(state));
}
