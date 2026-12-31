// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Decoding is the server's first contact with untrusted input: no text may make it panic, and whatever
//! it accepts must survive a round trip unchanged (so the server and the client agree on what was sent).

use proptest::prelude::*;
use serde_json::Value;
use zap_protocol::{
    Change, ClientMessage, EditText, FileChange, Hello, Presence, Query, Request, RequestId, Revision, Role,
    Subscription, TextRange, ViewKey, decode_client, decode_server, encode,
};

fn samples() -> Vec<String> {
    let messages = vec![
        Request::Hello(Hello::new("charlie", Role::Writer)),
        Request::Hello(Hello::agent("claude")),
        Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet(), ViewKey::Board])),
        Request::EditText(EditText {
            live: true,
            propose: false,
            dry_run: false,
            intent: None,
            base: Revision(7),
            files: vec![FileChange {
                path: "src/main.zap".to_owned(),
                change: Change::Edit {
                    edits: vec![TextRange {
                        start: 3,
                        end: 9,
                        insert: "Ω → µ".to_owned(),
                    }],
                },
            }],
        }),
        Request::Undo,
        Request::Accept {
            proposal: zap_protocol::ProposalId(3),
        },
        Request::Presence(Presence {
            selection: vec!["psu.r_hi".to_owned()],
            view: Some(ViewKey::Board),
            viewport: None,
            file: None,
        }),
        Request::Query(Query::Fields {
            prefix: Some("ldo".to_owned()),
        }),
    ];
    messages
        .into_iter()
        .enumerate()
        .map(|(i, request)| {
            encode(&ClientMessage {
                id: RequestId(i as u64),
                request,
            })
            .unwrap()
        })
        .collect()
}

/// `text` with one edit at a character boundary: kind 0 deletes `len` characters at `at`, 1 inserts
/// `insert` there, 2 replaces the `len` characters with it.
fn mutate(text: &str, at: usize, len: usize, insert: &str, kind: u8) -> String {
    let chars: Vec<char> = text.chars().collect();
    let at = at % (chars.len() + 1);
    let end = (at + len).min(chars.len());
    let mut out: String = chars[..at].iter().collect();
    let rest = match kind % 3 {
        0 => end,
        1 => {
            out.push_str(insert);
            at
        }
        _ => {
            out.push_str(insert);
            end
        }
    };
    out.extend(&chars[rest..]);
    out
}

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>().prop_map(|f| serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number)),
        ".{0,12}".prop_map(Value::String),
        prop_oneof![
            Just("type"),
            Just("hello"),
            Just("edit_text"),
            Just("subscribe"),
            Just("query"),
            Just("edit"),
            Just("writer"),
            Just("board"),
        ]
        .prop_map(|s| Value::String(s.to_owned())),
    ];
    leaf.prop_recursive(6, 64, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::btree_map(
                prop_oneof![
                    Just("id".to_owned()),
                    Just("request".to_owned()),
                    Just("type".to_owned()),
                    Just("base".to_owned()),
                    Just("files".to_owned()),
                    Just("protocol".to_owned()),
                    Just("name".to_owned()),
                    Just("role".to_owned()),
                    "[a-z_]{1,8}",
                ],
                inner,
                0..6
            )
            .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

fn accepted_round_trips(text: &str) {
    if let Ok(message) = decode_client(text) {
        let again = encode(&message).unwrap();
        assert_eq!(decode_client(&again).unwrap(), message, "{text}");
    }
    if let Ok(message) = decode_server(text) {
        let again = encode(&message).unwrap();
        assert_eq!(decode_server(&again).unwrap(), message, "{text}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn arbitrary_text_never_panics(text in ".{0,256}") {
        accepted_round_trips(&text);
    }

    #[test]
    fn arbitrary_json_never_panics(value in json_value()) {
        accepted_round_trips(&value.to_string());
    }

    #[test]
    fn mutated_messages_never_panic(
        which in 0usize..8,
        at in 0usize..400,
        len in 0usize..8,
        insert in prop_oneof![
            Just(String::new()),
            ".{1,4}",
            Just("\"".to_owned()),
            Just("}".to_owned()),
            Just("9999999999999999999999".to_owned()),
        ],
        kind in any::<u8>(),
    ) {
        let samples = samples();
        let text = &samples[which % samples.len()];
        accepted_round_trips(&mutate(text, at, len, &insert, kind));
    }

    #[test]
    fn edits_round_trip(
        base in any::<u64>(),
        path in "[a-z/._-]{0,24}",
        ranges in prop::collection::vec((any::<u32>(), any::<u32>(), ".{0,16}"), 0..5),
        id in any::<u64>(),
    ) {
        let message = ClientMessage {
            id: RequestId(id),
            request: Request::EditText(EditText {
                live: true,
                propose: false,
                dry_run: false,
                intent: None,
                base: Revision(base),
                files: vec![FileChange {
                    path,
                    change: Change::Edit {
                        edits: ranges
                            .into_iter()
                            .map(|(start, end, insert)| TextRange { start, end, insert })
                            .collect(),
                    },
                }],
            }),
        };
        let text = encode(&message).unwrap();
        prop_assert_eq!(decode_client(&text).unwrap(), message);
    }
}

#[test]
fn deep_nesting_is_an_error_not_a_stack_overflow() {
    for open in ["[", "{\"a\":"] {
        let text = open.repeat(200_000);
        assert!(decode_client(&text).is_err());
        assert!(decode_server(&text).is_err());
    }
}
