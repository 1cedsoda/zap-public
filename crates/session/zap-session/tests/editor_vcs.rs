// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What Git says of the files, through the editor core: told to the clients, and an open merge settled by choices.

use zap_protocol::{
    ClientMessage, FileMark, Hello, MarkState, MergeChoice, MergeConflict, MergeId, OpenMerge,
    ParticipantKind, Reply, Request, RequestId, Role, ServerMessage, Subscription, VcsState,
};
use zap_session::editor::{
    ClientId, ConflictReport, DiskChange, DocumentChange, Editor, Input, Output, ProjectFiles, Settled,
    VcsReport, Versions, codes,
};

const PERSON: ClientId = ClientId(1);
const VIEWER: ClientId = ClientId(2);

const MAIN: &str = "\
use std::electrical::Net

component R(value: Int, size: Int = 1) {
  port a: Net
}

module Main() {
  port vin: Net

  let r1 = R(value: 1, size: 1) { a: vin }
}
";
const MANIFEST: &str = "[package]\nname = \"p\"\n";

fn ours() -> String {
    MAIN.replace("value: 1, size: 1", "value: 10, size: 1")
        .replace("a: vin }\n", "a: vin }\n  let mine = R(value: 3) { a: vin }\n")
}

fn theirs() -> String {
    MAIN.replace("value: 1, size: 1", "value: 20, size: 2")
        .replace("a: vin }\n", "a: vin }\n  let other = R(value: 4) { a: vin }\n")
}

/// As Git leaves a file: whole, because the lines are neighbours.
fn marked(ours: &str, theirs: &str) -> String {
    format!("<<<<<<< HEAD\n{ours}=======\n{theirs}>>>>>>> side\n")
}

fn conflict(path: &str, base: &str, ours: &str, theirs: &str) -> ConflictReport {
    ConflictReport {
        path: path.to_owned(),
        versions: Some(Versions {
            base: Some(base.to_owned()),
            ours: Some(ours.to_owned()),
            theirs: Some(theirs.to_owned()),
        }),
        working: Some(marked(ours, theirs)),
    }
}

fn report(conflicts: Vec<ConflictReport>) -> VcsReport {
    VcsReport {
        branch: Some("main".to_owned()),
        commit: Some("0123456".to_owned()),
        files: conflicts
            .iter()
            .map(|c| FileMark {
                path: c.path.clone(),
                state: MarkState::Conflicted,
            })
            .collect(),
        conflicts,
    }
}

struct Harness {
    editor: Editor,
    next: u64,
}

impl Harness {
    fn new(main: &str, manifest: &str) -> Harness {
        let editor = Editor::open(ProjectFiles {
            name: "p".to_owned(),
            root: "src/main.zap".to_owned(),
            files: vec![
                ("zap.toml".to_owned(), manifest.to_owned()),
                ("src/main.zap".to_owned(), main.to_owned()),
            ],
            std: zap_lang::project::stdlib::embedded(),
            ..ProjectFiles::default()
        })
        .unwrap();
        Harness { editor, next: 0 }
    }

    /// The merge of [`ours`] and [`theirs`], seen by a person.
    fn merging() -> (Harness, OpenMerge) {
        let mut h = Harness::new(&marked(&ours(), &theirs()), MANIFEST);
        h.join(PERSON, Hello::new("ada", Role::Writer));
        let merge = h.vcs(report(vec![conflict("src/main.zap", MAIN, &ours(), &theirs())]));
        (h, merge)
    }

    fn send(&mut self, client: ClientId, request: Request) -> Vec<Output> {
        self.next += 1;
        let id = RequestId(self.next);
        self.editor
            .handle(Input::Message(client, ClientMessage { id, request }))
    }

    fn join(&mut self, client: ClientId, hello: Hello) -> Vec<Output> {
        self.editor
            .handle(Input::Connect(client, zap_session::rights::Authority::Owner));
        self.send(client, Request::Hello(hello));
        self.send(client, Request::Subscribe(Subscription::all(Vec::new())))
    }

    /// The open merge after `report`.
    fn vcs(&mut self, report: VcsReport) -> OpenMerge {
        self.editor.handle(Input::Vcs(Some(Box::new(report))));
        self.editor.vcs().unwrap().merge.clone().unwrap()
    }

    fn resolve(&mut self, client: ClientId, merge: MergeId, choices: Vec<MergeChoice>) -> Vec<Output> {
        self.send(client, Request::Resolve { merge, choices })
    }

    fn text(&self, path: &str) -> Option<String> {
        self.editor.text(path)
    }
}

fn states(out: &[Output], client: ClientId) -> Vec<VcsState> {
    out.iter()
        .filter_map(|o| match o {
            Output::Send(c, ServerMessage::Vcs { state }) if *c == client => Some((**state).clone()),
            _ => None,
        })
        .collect()
}

fn replies(out: &[Output]) -> Vec<&Reply> {
    out.iter()
        .filter_map(|o| match o {
            Output::Send(_, ServerMessage::Reply { reply, .. }) => Some(reply),
            _ => None,
        })
        .collect()
}

fn failure(out: &[Output]) -> &str {
    match replies(out)[..] {
        [Reply::Failed { code, .. }] => code,
        ref other => panic!("{other:?}"),
    }
}

/// The files written and those staged after them.
fn settled(out: &[Output]) -> (Vec<(String, Option<String>)>, Vec<Settled>) {
    let written = out.iter().position(|o| matches!(o, Output::Write(_)));
    let staged = out.iter().position(|o| matches!(o, Output::Stage { .. }));
    assert!(written < staged, "{out:?}");
    let writes = match written.map(|i| &out[i]) {
        Some(Output::Write(writes)) => writes.iter().map(|w| (w.path.clone(), w.text.clone())).collect(),
        _ => Vec::new(),
    };
    match staged.map(|i| &out[i]) {
        Some(Output::Stage { files, .. }) => (writes, files.clone()),
        _ => panic!("nothing staged: {out:?}"),
    }
}

fn of<'a>(merge: &'a OpenMerge, property: &str) -> &'a MergeConflict {
    let found = merge.conflicts.iter().find(|c| c.property.contains(property));
    found.unwrap_or_else(|| panic!("no {property}: {merge:#?}"))
}

#[test]
fn a_client_hears_of_the_repository_on_subscribing_and_when_it_changes() {
    let mut h = Harness::new(MAIN, MANIFEST);
    let out = h.join(PERSON, Hello::new("ada", Role::Writer));
    assert_eq!(states(&out, PERSON), []);

    let modified = VcsReport {
        files: vec![FileMark {
            path: "src/main.zap".to_owned(),
            state: MarkState::Modified,
        }],
        ..report(Vec::new())
    };
    let input = || Input::Vcs(Some(Box::new(modified.clone())));
    let told = states(&h.editor.handle(input()), PERSON);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].files, modified.files);
    assert_eq!(told[0].branch.as_deref(), Some("main"));
    assert_eq!(told[0].merge, None);
    assert_eq!(h.editor.handle(input()), [], "the same state is no news");

    let late = h.join(VIEWER, Hello::new("bob", Role::Viewer));
    assert_eq!(states(&late, VIEWER), told);
    let gone = h.editor.handle(Input::Vcs(None));
    assert_eq!(states(&gone, VIEWER), [VcsState::default()]);
}

#[test]
fn a_merge_is_settled_statement_by_statement_in_one_step() {
    let (mut h, merge) = Harness::merging();
    // `size` changed on one side and the two new parts are independent: only the value is left to decide.
    assert_eq!(merge.conflicts.len(), 1, "{merge:#?}");
    let value = of(&merge, "value");
    assert_eq!(
        (value.file.as_str(), value.path.as_str()),
        ("src/main.zap", "Main.r1")
    );
    assert_eq!(
        (
            value.base.as_deref(),
            value.ours.as_deref(),
            value.theirs.as_deref()
        ),
        (Some("value: 1"), Some("value: 10"), Some("value: 20"))
    );
    assert!(!value.both, "an argument has one value");
    assert_eq!(merge.files, ["src/main.zap"]);

    for (choice, wanted) in [
        (MergeChoice::Ours, "value: 10, size: 2"),
        (MergeChoice::Theirs, "value: 20, size: 2"),
        (
            MergeChoice::Text {
                text: "value: 15".to_owned(),
            },
            "value: 15, size: 2",
        ),
    ] {
        let (mut h, merge) = Harness::merging();
        let out = h.resolve(PERSON, merge.id, vec![choice]);
        let (written, staged) = settled(&out);
        let [(path, Some(text))] = &written[..] else {
            panic!("{written:?}")
        };
        assert_eq!(path, "src/main.zap");
        assert!(text.contains(wanted), "{text}");
        assert!(text.contains("let mine") && text.contains("let other"), "{text}");
        assert!(
            !text.contains("<<<<") && !text.contains("====") && !text.contains(">>>>"),
            "{text}"
        );
        assert_eq!(
            staged,
            [Settled {
                path: path.clone(),
                text: Some(text.clone())
            }]
        );
        assert_eq!(replies(&out), Vec::<&Reply>::new(), "answered once it is staged");
    }

    let before = h.text("src/main.zap");
    h.resolve(PERSON, merge.id, vec![MergeChoice::Ours]);
    assert_ne!(h.text("src/main.zap"), before);
    h.send(PERSON, Request::Undo);
    assert_eq!(h.text("src/main.zap"), before);
}

#[test]
fn both_sides_statements_are_kept_with_both() {
    let add = |value: &str| {
        let part = format!("a: vin }}\n  let r2 = R(value: {value}) {{ a: vin }}\n");
        MAIN.replace("a: vin }\n", &part)
    };
    let (ours, theirs) = (add("6"), add("7"));
    let mut h = Harness::new(&marked(&ours, &theirs), MANIFEST);
    h.join(PERSON, Hello::new("ada", Role::Writer));
    let merge = h.vcs(report(vec![conflict("src/main.zap", MAIN, &ours, &theirs)]));
    assert_eq!(merge.conflicts.len(), 1, "{merge:#?}");
    assert!(merge.conflicts[0].both, "{merge:#?}");
    h.resolve(PERSON, merge.id, vec![MergeChoice::Both]);
    let text = h.text("src/main.zap").unwrap();
    let (first, second) = (text.find("value: 6").unwrap(), text.find("value: 7").unwrap());
    assert!(first < second, "{text}");
}

#[test]
fn the_reply_says_whether_the_files_are_staged() {
    let (mut h, merge) = Harness::merging();
    h.resolve(PERSON, merge.id, vec![MergeChoice::Ours]);
    let staged = |result| Input::Staged {
        client: PERSON,
        id: RequestId(9),
        result,
    };
    assert!(matches!(
        replies(&h.editor.handle(staged(Ok(()))))[..],
        [Reply::Done { .. }]
    ));
    let out = h.editor.handle(staged(Err("no space".to_owned())));
    assert_eq!(failure(&out), codes::NOT_STAGED);
}

#[test]
fn only_a_writing_person_settles_a_merge_and_only_the_one_they_saw() {
    let (mut h, merge) = Harness::merging();
    let before = h.text("src/main.zap");
    h.join(VIEWER, Hello::new("bob", Role::Viewer));
    let out = h.resolve(VIEWER, merge.id, vec![MergeChoice::Ours]);
    assert_eq!(failure(&out), codes::READ_ONLY);
    let out = h.resolve(PERSON, MergeId(merge.id.0 ^ 1), vec![MergeChoice::Ours]);
    assert_eq!(failure(&out), codes::STALE);
    let out = h.resolve(PERSON, merge.id, Vec::new());
    assert_eq!(failure(&out), codes::UNSETTLED);
    let broken = MergeChoice::Text { text: ")".to_owned() };
    let out = h.resolve(PERSON, merge.id, vec![broken]);
    assert_eq!(failure(&out), codes::UNSETTLED);
    assert_eq!(h.text("src/main.zap"), before);

    let other = h.vcs(report(vec![conflict("src/main.zap", MAIN, &ours(), MAIN)]));
    assert_ne!(other.id, merge.id);

    let mut h = Harness::new(&marked(&ours(), &theirs()), MANIFEST);
    let agent = Hello {
        kind: ParticipantKind::Agent,
        ..Hello::new("robot", Role::Writer)
    };
    h.join(PERSON, agent);
    let merge = h.vcs(report(vec![conflict("src/main.zap", MAIN, &ours(), &theirs())]));
    let out = h.resolve(PERSON, merge.id, vec![MergeChoice::Ours]);
    assert_eq!(failure(&out), codes::HUMAN_ONLY);
}

#[test]
fn a_document_nobody_opened_and_the_manifest_are_settled_too() {
    let versions = |name: &str| format!("{MANIFEST}version = \"{name}\"\n");
    let (mine, other) = (versions("0.2.0"), versions("0.3.0"));
    let mut h = Harness::new(MAIN, &marked(&mine, &other));
    h.editor.handle(Input::Documents(vec![DocumentChange {
        path: "data/stock.csv".to_owned(),
        bytes: Some(60),
    }]));
    h.join(PERSON, Hello::new("ada", Role::Writer));
    let merge = h.vcs(report(vec![
        conflict("data/stock.csv", "R1,1\n", "R1,2\n", "R1,3\n"),
        conflict("zap.toml", &versions("0.1.0"), &mine, &other),
        ConflictReport {
            path: "photo.png".to_owned(),
            versions: None,
            working: None,
        },
    ]));
    assert_eq!(merge.others, ["photo.png"]);
    assert_eq!(merge.files, ["data/stock.csv", "zap.toml"]);
    assert_eq!(merge.conflicts.len(), 2, "{merge:#?}");
    let choices = merge
        .conflicts
        .iter()
        .map(|c| match c.file.as_str() {
            "zap.toml" => MergeChoice::Ours,
            _ => MergeChoice::Both,
        })
        .collect();
    let (written, staged) = settled(&h.resolve(PERSON, merge.id, choices));
    let wanted = [
        ("data/stock.csv".to_owned(), Some("R1,2\nR1,3\n".to_owned())),
        ("zap.toml".to_owned(), Some(mine)),
    ];
    assert_eq!(written, wanted);
    let staged: Vec<_> = staged.into_iter().map(|s| (s.path, s.text)).collect();
    assert_eq!(staged, wanted);
}

#[test]
fn a_file_one_side_deleted_is_deleted_or_kept() {
    for (choice, stays) in [(MergeChoice::Ours, false), (MergeChoice::Theirs, true)] {
        let mut h = Harness::new(MAIN, MANIFEST);
        let there = DiskChange {
            path: "src/old.zap".to_owned(),
            text: Some("connection Old: electrical {}\n// used\n".to_owned()),
        };
        h.editor.handle(Input::Disk(vec![there]));
        h.join(PERSON, Hello::new("ada", Role::Writer));
        let merge = h.vcs(report(vec![ConflictReport {
            path: "src/old.zap".to_owned(),
            versions: Some(Versions {
                base: Some("connection Old: electrical {}\n".to_owned()),
                ours: None,
                theirs: Some("connection Old: electrical {}\n// used\n".to_owned()),
            }),
            working: Some("connection Old: electrical {}\n// used\n".to_owned()),
        }]));
        assert_eq!(merge.conflicts.len(), 1, "{merge:#?}");
        let (_, staged) = settled(&h.resolve(PERSON, merge.id, vec![choice]));
        assert_eq!(staged[0].text.is_some(), stays);
        assert_eq!(h.text("src/old.zap").is_some(), stays);
    }
}
