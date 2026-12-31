#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! A session that stays open over midnight: a waiver expires while nobody types.

use zap_base::world::Date;
use zap_build::date::SessionDate;
use zap_protocol::{Cause, ClientMessage, Hello, Request, RequestId, Role, ServerMessage, Subscription};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const ADA: ClientId = ClientId(1);
/// 2027-03-01T00:00:00Z; the waivers hold until this day.
const LAST_DAY: u64 = 1_803_859_200;
const DAY: u64 = 86_400;

const MAIN: &str = "use std::electrical::Net\nuse std::design::waive\n\nmodule Main {\n  port a: Net\n  \
                   waive(\"erc.single_pin\", at: a, because: \"later\", until: 2027-03-01)\n}\n";

fn open(date: SessionDate) -> Editor {
    let mut editor = Editor::open(ProjectFiles {
        name: "p".to_owned(),
        root: "src/main.zap".to_owned(),
        files: vec![
            ("src/main.zap".to_owned(), MAIN.to_owned()),
            ("zap.toml".to_owned(), "[package]\nname = \"p\"\n".to_owned()),
        ],
        std: zap_lang::project::stdlib::embedded(),
        date,
        ..ProjectFiles::default()
    })
    .unwrap();
    editor.handle(Input::Connect(ADA, Authority::Owner));
    let requests = [
        Request::Hello(Hello::new("ada", Role::Writer)),
        Request::Subscribe(Subscription::all(Vec::new())),
    ];
    for (id, request) in requests.into_iter().enumerate() {
        let id = RequestId(id as u64);
        editor.handle(Input::Message(ADA, ClientMessage { id, request }));
    }
    editor
}

fn expired(editor: &Editor) -> bool {
    editor.findings().iter().any(|f| f.code == "waive.expired")
}

#[test]
fn a_waiver_expires_at_midnight() {
    {
        let mut editor = open(SessionDate::Current(Date::new(2027, 3, 1).unwrap()));
        assert!(!expired(&editor), "{:#?}", editor.findings());
        let revision = editor.revision();
        assert!(editor.set_time(LAST_DAY + DAY - 1).is_empty());
        let out = editor.set_time(LAST_DAY + DAY);
        let [Output::Send(ADA, ServerMessage::Delta(delta))] = out.as_slice() else {
            panic!("{out:?}")
        };
        assert_eq!((&delta.cause, delta.revision), (&Cause::Date, revision));
        let told = delta.findings.as_ref().expect("the findings changed");
        assert!(told.iter().any(|f| f.code == "waive.expired"), "{told:#?}");
        assert!(expired(&editor));
        assert!(editor.set_time(LAST_DAY + DAY + 60).is_empty(), "once a day");
    }
}

#[test]
fn a_stated_date_stays() {
    let mut editor = open(SessionDate::Stated(Date::new(2027, 3, 1).unwrap()));
    assert!(editor.set_time(LAST_DAY + 400 * DAY).is_empty());
    assert!(!expired(&editor));
}
