// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeSet, VecDeque};

use proptest::prelude::*;
use zap_base::diag::TextEdit;
use zap_protocol::TextRange;

use super::{Merge, TextSync, apply, carried, diff, kept_apart, rebase};

fn range(start: u32, end: u32, insert: &str) -> TextRange {
    TextRange {
        start,
        end,
        insert: insert.to_owned(),
    }
}

#[test]
fn diff_keeps_prefix_and_suffix_at_char_boundaries() {
    assert_eq!(diff("abc", "abc"), None);
    assert_eq!(diff("abc", "aXc"), Some(range(1, 2, "X")));
    assert_eq!(diff("aΩc", "aµc"), Some(range(1, 3, "µ")));
    assert_eq!(diff("", "x"), Some(range(0, 0, "x")));
}

#[test]
fn a_remote_change_is_merged_under_our_unsent_typing() {
    let mut sync = TextSync::new("let a = 1\nlet b = 2\n");
    // We typed at the end and sent it; then typed more.
    let sent = sync.local("let a = 1\nlet b = 2\nx").unwrap();
    assert_eq!(sent, range(20, 20, "x"));
    assert_eq!(
        sync.local("let a = 1\nlet b = 2\nxy"),
        None,
        "one change in flight"
    );
    // Someone changes the first line before our change reached the server.
    let merged = sync.remote(&[range(8, 9, "10")], false, "let a = 1\nlet b = 2\nxy");
    assert_eq!(merged, Merge::Merged("let a = 10\nlet b = 2\nxy".to_owned()));
    // The server moved ours past theirs: the echo is ours.
    assert_eq!(
        sync.remote(&[range(21, 21, "x")], true, "let a = 10\nlet b = 2\nxy"),
        Merge::Same
    );
    assert_eq!(sync.server(), "let a = 10\nlet b = 2\nx");
    // The reply: the rest goes out, against the text with both.
    assert_eq!(
        sync.reply(false, "let a = 10\nlet b = 2\nxy"),
        Some(range(22, 22, "y"))
    );
}

#[test]
fn overlapping_changes_keep_both() {
    let mut sync = TextSync::new("value = 1k");
    assert!(sync.local("value = 2k").is_some());
    let merge = sync.remote(&[range(8, 10, "47k")], false, "value = 2k");
    // Theirs replaced the text ours replaced: theirs stays, ours goes in just after it.
    assert_eq!(merge, Merge::Overlapped("value = 47k2".to_owned()));
    // The server refused ours as stale; the buffer's text goes again, against theirs.
    assert_eq!(sync.reply(true, "value = 47k2"), Some(range(11, 11, "2")));
    assert_eq!(
        sync.remote(&[range(11, 11, "2")], true, "value = 47k2"),
        Merge::Same
    );
    assert_eq!(sync.reply(false, "value = 47k2"), None);
    assert_eq!(
        sync.remote(&[range(0, 1, "x")], false, "value = 47k2"),
        Merge::Merged("xalue = 47k2".to_owned())
    );
    assert_eq!(
        sync.remote(&[range(90, 91, "x")], false, "xalue = 47k2"),
        Merge::OutOfStep
    );
}

#[test]
fn kept_apart_leaves_their_text_and_keeps_the_rest_of_ours() {
    // "abcdefgh": we replace "cdef" by "X", they replace "de" by "Y" and insert "Z" at f.
    let ours = range(2, 6, "X");
    let theirs = [range(3, 5, "Y"), range(5, 5, "Z")];
    let pieces = kept_apart(&ours, &theirs);
    assert_eq!(pieces, vec![range(2, 3, "X"), range(5, 6, "")]);
    let theirs_applied = apply("abcdefgh", &theirs).unwrap();
    assert_eq!(theirs_applied, "abcYZfgh");
    let moved = rebase(&pieces, &theirs).unwrap();
    assert_eq!(apply(&theirs_applied, &moved).unwrap(), "abXYZgh");
    // Typing inside text they deleted goes just after the deletion.
    assert_eq!(
        kept_apart(&range(4, 4, "q"), &[range(2, 6, "")]),
        vec![range(6, 6, "q")]
    );
}

#[test]
fn a_refused_change_is_not_sent_again_and_again() {
    let mut sync = TextSync::new("a");
    let sent = sync.local("ab").unwrap();
    assert_eq!(sync.reply(true, "ab"), None, "the same change was refused");
    assert_eq!(sync.local("ab"), Some(sent), "a later edit tries again");
}

#[test]
fn an_overtaken_change_still_waits_for_its_reply() {
    let mut sync = TextSync::new("value = 1k");
    assert!(sync.local("value = 2k").is_some());
    let merge = sync.remote(&[range(8, 10, "47k")], false, "value = 2k");
    assert_eq!(merge, Merge::Overlapped("value = 47k2".to_owned()));
    // The server has yet to refuse the first change: a second one now would be answered by its reply.
    assert!(sync.in_flight());
    assert_eq!(sync.local("value = 47k25"), None);
    assert_eq!(sync.reply(true, "value = 47k25"), Some(range(11, 11, "25")));
}

#[test]
fn typing_after_a_change_in_flight_lands_where_the_server_puts_that_change() {
    let mut sync = TextSync::new("ab");
    // "x" is sent; "y" is typed before it and waits.
    assert_eq!(sync.local("axb"), Some(range(1, 1, "x")));
    assert_eq!(sync.local("yaxb"), None);
    // Theirs goes first where both inserted, as on the server; one difference "yax" would overlap nothing
    // and still put "x" before "T".
    assert_eq!(
        sync.remote(&[range(1, 1, "T")], false, "yaxb"),
        Merge::Merged("yaTxb".to_owned())
    );
    assert_eq!(sync.remote(&[range(2, 2, "x")], true, "yaTxb"), Merge::Same);
    assert_eq!(sync.server(), "aTxb");
    assert_eq!(sync.reply(false, "yaTxb"), Some(range(0, 0, "y")));
}

/// The editor server's side of `EditText`, as `zap_session::editor` does it: a change made against an older revision
/// is moved past every change since with the same rule (theirs first at a tie), refused when it overlaps.
#[derive(Default)]
struct Server {
    text: String,
    history: Vec<Vec<TextEdit>>,
}

impl Server {
    fn revision(&self) -> usize {
        self.history.len()
    }

    /// Applies `edits` made at `base`; the edits applied, or `None` when refused.
    fn edit(&mut self, base: usize, edits: &[TextRange]) -> Option<Vec<TextRange>> {
        let mut edits: Vec<TextEdit> = edits
            .iter()
            .map(|r| TextEdit {
                start: r.start,
                end: r.end,
                insert: r.insert.clone(),
            })
            .collect();
        for change in &self.history[base..] {
            edits = zap_base::diag::edits::rebase(&edits, change)?;
        }
        self.text = zap_base::diag::edits::apply(&self.text, &edits)?;
        self.history.push(edits.clone());
        Some(
            edits
                .into_iter()
                .map(|e| TextRange {
                    start: e.start,
                    end: e.end,
                    insert: e.insert,
                })
                .collect(),
        )
    }
}

/// What reaches our client, in order.
enum Incoming {
    Delta { edits: Vec<TextRange>, ours: bool },
    Reply { refused: bool },
}

#[derive(Clone, Debug)]
enum Step {
    /// We type: at a position (modulo the buffer length) delete up to 3 bytes and insert lowercase text.
    Type(u16, u8, String),
    /// Someone else inserts one uppercase letter, or deletes a range, at the server's head.
    Remote(u16, u8),
    /// The server takes our oldest message.
    ToServer,
    /// Our client takes its oldest message.
    ToClient,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (any::<u16>(), any::<u8>(), "[a-z]{0,3}").prop_map(|(p, d, s)| Step::Type(p, d, s)),
        (any::<u16>(), any::<u8>()).prop_map(|(p, d)| Step::Remote(p, d)),
        Just(Step::ToServer),
        Just(Step::ToClient),
    ]
}

/// What we type to recognize it later.
const OWN: &[u8] = b"0123456789!#$%&*+,-./:;<=>?@";

/// Someone's mark: an uppercase letter (theirs), a digit or punctuation (ours).
fn is_mark(c: char) -> bool {
    !c.is_ascii_lowercase() && c != '\n'
}

struct World {
    server: Server,
    sync: TextSync,
    buffer: String,
    /// The revision our replica is at (the base of what we send).
    replica: usize,
    outbox: VecDeque<(usize, TextRange)>,
    inbox: VecDeque<Incoming>,
    next_mark: u8,
    /// Uppercase letters someone else inserted, and those deleted since (by anyone, knowingly).
    marks: BTreeSet<char>,
    deleted: BTreeSet<char>,
    /// Digits and punctuation we typed, one each: never lost unless deleted.
    own: BTreeSet<char>,
    next_own: u8,
}

impl World {
    fn new(text: &str) -> World {
        World {
            server: Server {
                text: text.to_owned(),
                history: Vec::new(),
            },
            sync: TextSync::new(text),
            buffer: text.to_owned(),
            replica: 0,
            outbox: VecDeque::new(),
            inbox: VecDeque::new(),
            next_mark: 0,
            marks: BTreeSet::new(),
            deleted: BTreeSet::new(),
            own: BTreeSet::new(),
            next_own: 0,
        }
    }

    fn send(&mut self, change: Option<TextRange>) {
        if let Some(change) = change {
            self.outbox.push_back((self.replica, change));
        }
    }

    fn run(&mut self, step: &Step) {
        match step {
            Step::Type(p, d, s) => {
                let start = usize::from(*p) % (self.buffer.len() + 1);
                let end = (start + usize::from(*d % 4)).min(self.buffer.len());
                self.deleted
                    .extend(self.buffer[start..end].chars().filter(|c| is_mark(*c)));
                let mut typed = s.clone();
                if !s.is_empty() && usize::from(self.next_own) < OWN.len() {
                    let mark = char::from(OWN[usize::from(self.next_own)]);
                    self.next_own += 1;
                    self.own.insert(mark);
                    typed.insert(0, mark);
                }
                self.buffer.replace_range(start..end, &typed);
                let change = self.sync.local(&self.buffer);
                self.send(change);
            }
            Step::Remote(p, d) => {
                let len = self.server.text.len();
                let start = usize::from(*p) % (len + 1);
                let edit = if d % 3 == 0 && start < len {
                    let end = (start + 1 + usize::from(*d % 5)).min(len);
                    self.deleted
                        .extend(self.server.text[start..end].chars().filter(|c| is_mark(*c)));
                    range(start as u32, end as u32, "")
                } else if self.next_mark < 26 {
                    let mark = char::from(b'A' + self.next_mark);
                    self.next_mark += 1;
                    self.marks.insert(mark);
                    range(start as u32, start as u32, &mark.to_string())
                } else {
                    return;
                };
                let head = self.server.revision();
                let edits = self.server.edit(head, &[edit]).unwrap();
                self.inbox.push_back(Incoming::Delta { edits, ours: false });
            }
            Step::ToServer => {
                if let Some((base, change)) = self.outbox.pop_front() {
                    match self.server.edit(base, &[change]) {
                        Some(edits) => {
                            self.inbox.push_back(Incoming::Delta { edits, ours: true });
                            self.inbox.push_back(Incoming::Reply { refused: false });
                        }
                        None => self.inbox.push_back(Incoming::Reply { refused: true }),
                    }
                }
            }
            Step::ToClient => match self.inbox.pop_front() {
                Some(Incoming::Delta { edits, ours }) => {
                    self.replica += 1;
                    match self.sync.remote(&edits, ours, &self.buffer) {
                        Merge::Same => {}
                        Merge::Merged(text) => self.buffer = text,
                        Merge::Overlapped(text) => self.buffer = text,
                        Merge::OutOfStep => panic!("a delta from the server did not fit"),
                    }
                }
                Some(Incoming::Reply { refused }) => {
                    let change = self.sync.reply(refused, &self.buffer);
                    self.send(change);
                }
                None => {}
            },
        }
    }

    /// Delivers everything until nothing moves.
    fn settle(&mut self) {
        for _ in 0..1000 {
            if self.outbox.is_empty() && self.inbox.is_empty() {
                return;
            }
            self.run(&Step::ToServer);
            self.run(&Step::ToClient);
        }
        panic!("did not settle");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Concurrent typing and remote changes over the protocol: once everything is delivered, the buffer is
    /// the server's text, and no letter someone else inserted is gone unless someone deleted it.
    #[test]
    fn concurrent_edits_converge_without_overwriting(
        text in "[a-z\n]{0,16}",
        steps in proptest::collection::vec(step(), 0..40),
    ) {
        let mut world = World::new(&text);
        for step in &steps {
            world.run(step);
        }
        world.settle();
        prop_assert_eq!(&world.buffer, &world.server.text);
        prop_assert_eq!(world.sync.server(), world.server.text.as_str());
        prop_assert!(!world.sync.in_flight());
        for mark in &world.own {
            prop_assert!(
                world.server.text.contains(*mark) || world.deleted.contains(mark),
                "our {mark} was lost: {:?}", world.server.text
            );
        }
        for mark in &world.marks {
            prop_assert!(
                world.server.text.contains(*mark) || world.deleted.contains(mark),
                "{mark} was overwritten: {:?}", world.server.text
            );
        }
    }

    /// TP1 of the transform the client and the server share: two concurrent changes applied in either order,
    /// each moved past the other, give the same text.
    #[test]
    fn the_shared_rebase_converges(
        text in "[a-z]{0,16}",
        a in (any::<u16>(), any::<u8>(), "[a-z]{0,3}"),
        b in (any::<u16>(), any::<u8>(), "[A-Z]{0,3}"),
    ) {
        let edit = |(p, d, s): &(u16, u8, String)| {
            let start = usize::from(*p) % (text.len() + 1);
            let end = (start + usize::from(*d % 4)).min(text.len());
            range(start as u32, end as u32, s)
        };
        let (a, b) = (edit(&a), edit(&b));
        let b_after_a = zap_base::diag::edits::rebase_tie(&to_ops(&b), &to_ops(&a), false);
        let a_after_b = super::rebase(std::slice::from_ref(&a), std::slice::from_ref(&b));
        if let (Some(b2), Some(a2)) = (b_after_a, a_after_b) {
            let one = zap_base::diag::edits::apply(&apply(&text, &[a]).unwrap(), &b2).unwrap();
            let two = apply(&apply(&text, &[b]).unwrap(), &a2).unwrap();
            prop_assert_eq!(one, two);
        }
    }
}

fn to_ops(r: &TextRange) -> Vec<TextEdit> {
    vec![TextEdit {
        start: r.start,
        end: r.end,
        insert: r.insert.clone(),
    }]
}

#[test]
fn a_cursor_is_carried_with_its_text() {
    let old = "net a\nnet  bé\nnet c\n";
    let new = "net a\nnet bé\nnet c\n";
    let at = |text: &str, what: &str| text.find(what).expect("in the text");
    for what in ["a\n", "é", "c\n"] {
        assert_eq!(carried(old, new, at(old, what)), at(new, what), "{what}");
    }
    assert_eq!(carried(old, new, old.len()), new.len());
    // Inside what changed: the same line and column, or the end of a shorter line.
    let (old, new) = ("x\n  a = 1\n  b = 2\ny", "z\na = 1\nb\nw");
    assert_eq!(carried(old, new, at(old, "= 1")), at(new, "1"));
    assert_eq!(carried(old, new, at(old, "2")), at(new, "\nw"));
    assert_eq!(carried("a\nb\nc", "z", 3), 1);
}
