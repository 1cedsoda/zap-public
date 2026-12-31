use std::sync::Arc;

use super::*;

fn files(entries: &[(&str, &str)]) -> Files {
    entries
        .iter()
        .map(|(path, text)| ((*path).to_owned(), Arc::from(*text)))
        .collect()
}

fn actor(kind: ParticipantKind, level: Level) -> Actor {
    Actor {
        id: ParticipantId::new("x"),
        kind,
        rights: Rights::of(level),
    }
}

/// `commit`, `propose` or the code of the refusal.
fn verdict(actor: &Actor, act: Act<'_>, before: &Files, after: &Files) -> &'static str {
    match judge(actor, act, before, after) {
        Ok(Verdict::Commit(_)) => "commit",
        Ok(Verdict::Propose) => "propose",
        Err(d) => d.code.as_str(),
    }
}

fn grant(name: &str, kind: ParticipantKind, rights: Rights) -> Grant {
    Grant {
        id: ParticipantId::new(name),
        kind,
        rights,
    }
}

#[test]
fn a_level_and_a_kind_decide_between_commit_proposal_and_refusal() {
    let text = BTreeSet::from([OpGroup::Text]);
    let change = Act::Change(&text);
    let (before, after) = (files(&[("a.zap", "1")]), files(&[("a.zap", "2")]));
    for (kind, level, expected) in [
        (ParticipantKind::Human, Level::Read, "session.read_only"),
        (ParticipantKind::Human, Level::Propose, "propose"),
        (ParticipantKind::Human, Level::Write, "commit"),
        (ParticipantKind::Agent, Level::Read, "session.read_only"),
        (ParticipantKind::Agent, Level::Propose, "propose"),
        // Also when somebody managed to give it more.
        (ParticipantKind::Agent, Level::Write, "propose"),
        (ParticipantKind::Cli, Level::Write, "commit"),
        (ParticipantKind::Disk, Level::Write, "commit"),
    ] {
        let who = actor(kind, level);
        assert_eq!(
            verdict(&who, change, &before, &after),
            expected,
            "{kind:?} {level:?}"
        );
    }
}

#[test]
fn only_people_who_write_decide_on_proposals() {
    let none = BTreeSet::new();
    let empty = Files::new();
    for (kind, level, act, expected) in [
        (
            ParticipantKind::Agent,
            Level::Write,
            Act::Accept(&none),
            "session.human_only",
        ),
        (
            ParticipantKind::Cli,
            Level::Write,
            Act::Accept(&none),
            "session.human_only",
        ),
        (
            ParticipantKind::Human,
            Level::Propose,
            Act::Accept(&none),
            "session.read_only",
        ),
        (ParticipantKind::Human, Level::Write, Act::Accept(&none), "commit"),
        (
            ParticipantKind::Agent,
            Level::Write,
            Act::Approve,
            "session.human_only",
        ),
        (ParticipantKind::Human, Level::Write, Act::Approve, "commit"),
        (
            ParticipantKind::Agent,
            Level::Propose,
            Act::Reject { own: false },
            "session.human_only",
        ),
        (
            ParticipantKind::Human,
            Level::Propose,
            Act::Reject { own: false },
            "session.read_only",
        ),
    ] {
        assert_eq!(
            verdict(&actor(kind, level), act, &empty, &empty),
            expected,
            "{kind:?} {act:?}"
        );
    }
    assert!(
        admit(
            &actor(ParticipantKind::Agent, Level::Propose),
            Act::Reject { own: true }
        )
        .is_ok()
    );
}

#[test]
fn paths_are_whole_names_and_every_changed_file_counts() {
    let mut who = actor(ParticipantKind::Agent, Level::Propose);
    who.rights.paths = Some(["src/power".to_owned(), "src/a.zap".to_owned()].into());
    let text = BTreeSet::from([OpGroup::Text]);
    let before = files(&[
        ("src/power/x.zap", "1"),
        ("src/powerful.zap", "1"),
        ("src/a.zap", "1"),
    ]);
    let with = |path: &str, text: Option<&str>| {
        let mut after = before.clone();
        match text {
            Some(text) => after.insert(path.to_owned(), Arc::from(text)),
            None => after.remove(path),
        };
        after
    };
    let judged = |after: &Files| verdict(&who, Act::Change(&text), &before, after);
    assert_eq!(judged(&with("src/power/x.zap", Some("2"))), "propose");
    assert_eq!(judged(&with("src/a.zap", None)), "propose");
    assert_eq!(
        judged(&with("src/powerful.zap", Some("2"))),
        "session.path_not_allowed"
    );
    assert_eq!(
        judged(&with("src/powerful.zap", None)),
        "session.path_not_allowed"
    );
    assert_eq!(judged(&with("new.zap", Some("2"))), "session.path_not_allowed");
}

#[test]
fn a_group_left_out_is_refused_and_the_manifest_is_no_plain_text() {
    let mut who = actor(ParticipantKind::Agent, Level::Propose);
    who.rights.groups = Some([OpGroup::Text].into());
    assert_eq!(group_of_file("zap.toml"), OpGroup::Project);
    assert_eq!(group_of_file("zap.lock"), OpGroup::Project);
    assert_eq!(group_of_file("supply/today.json"), OpGroup::Project);
    // An agent confirms nothing of what it read from a datasheet: its change of the record is a proposal.
    assert_eq!(group_of_file("datasheets/parts/Ldo.toml"), OpGroup::Project);
    assert_eq!(group_of_file("src/zap.toml.zap"), OpGroup::Text);
    let refused = admit(
        &who,
        Act::Change(&BTreeSet::from([OpGroup::Text, OpGroup::Project])),
    );
    assert_eq!(refused.unwrap_err().code, codes::GROUP);
}

#[test]
fn trust_and_waivers_of_a_command_wait_for_a_person() {
    let cli = actor(ParticipantKind::Cli, Level::Write);
    let any = BTreeSet::new();
    let judged = |path: &str, old: &str, new: &str| {
        verdict(
            &cli,
            Act::Change(&any),
            &files(&[(path, old)]),
            &files(&[(path, new)]),
        )
    };
    let manifest = "[package]\nname = \"a\"\n[trust]\n\"x.wasm\" = \"12\"\n";
    assert_eq!(
        judged("zap.toml", manifest, &manifest.replace("\"a\"", "\"b\"")),
        "commit"
    );
    assert_eq!(
        judged("zap.toml", manifest, &manifest.replace("12", "13")),
        "propose"
    );
    assert_eq!(judged("zap.toml", "", "trust.\"x.wasm\" = \"12\"\n"), "propose");
    assert_eq!(judged("zap.toml", manifest, "[trust\n"), "propose", "unreadable");

    let source = "waive(\"drc.clearance\",\n  because: \"a (b\")\nlet r = 1\n";
    assert_eq!(
        judged("a.zap", source, &source.replace("r = 1", "r = 2")),
        "commit"
    );
    assert_eq!(
        judged("a.zap", source, &source.replace("a (b", "c (d")),
        "propose"
    );
    assert_eq!(judged("a.zap", "let r = 1\n", source), "propose");
    assert_eq!(
        judged("a.zap", source, "let r = 1\n"),
        "commit",
        "taking one away is no act of its own"
    );
    assert_eq!(
        judged(
            "b.zap",
            "",
            "waive(\"connect.unmatched\", at: r, because: \"x\")\n"
        ),
        "propose"
    );
    assert_eq!(judged("b.zap", "", "let waiver = 1\n"), "commit");
}

#[test]
fn rights_that_cannot_be_given() {
    let mut registry = Registry::default();
    registry.set_time(1000);
    let hash = TokenHash::of("t");
    let propose = || Rights::of(Level::Propose);
    let agent = ParticipantKind::Agent;
    let limited = |paths: &[&str]| Rights {
        paths: Some(paths.iter().map(|p| (*p).to_owned()).collect()),
        ..propose()
    };
    let bad = [
        grant("", agent, propose()),
        grant("../x", agent, propose()),
        grant("Claude", agent, propose()),
        grant("claude#2", agent, propose()),
        grant("-x", agent, propose()),
        grant(&"a".repeat(33), agent, propose()),
        grant("disk", agent, propose()),
        grant("claude", agent, Rights::of(Level::Write)),
        grant("claude", ParticipantKind::Disk, propose()),
        grant("claude", ParticipantKind::Cli, propose()),
        grant("claude", agent, limited(&[])),
        grant("claude", agent, limited(&[""])),
        grant("claude", agent, limited(&["../other"])),
        grant("claude", agent, limited(&["/etc"])),
        grant("claude", agent, limited(&["src/"])),
        grant(
            "claude",
            agent,
            Rights {
                groups: Some(BTreeSet::new()),
                ..propose()
            },
        ),
        grant(
            "claude",
            agent,
            Rights {
                expires: Some(1000),
                ..propose()
            },
        ),
    ];
    for grant in bad {
        let shown = format!("{grant:?}");
        let refused = registry.issue(grant, hash).expect_err(&shown);
        assert_eq!(refused.code, codes::BAD_GRANT, "{shown}");
    }
    registry.issue(grant("claude", agent, propose()), hash).unwrap();
    let again = registry.issue(grant("claude", agent, propose()), TokenHash::of("u"));
    assert_eq!(again.unwrap_err().code, codes::BAD_GRANT);
}

#[test]
fn a_token_is_found_by_its_hash_until_it_ends_and_a_clock_set_back_does_not_revive_it() {
    let mut registry = Registry::default();
    registry.set_time(1000);
    let rights = Rights {
        expires: Some(2000),
        ..Rights::of(Level::Propose)
    };
    let hash = TokenHash::of("secret");
    registry
        .issue(grant("claude", ParticipantKind::Agent, rights), hash)
        .unwrap();
    registry
        .issue(
            grant("bob", ParticipantKind::Human, Rights::of(Level::Write)),
            TokenHash::of("other"),
        )
        .unwrap();
    assert_eq!(registry.find(&hash).unwrap().id.0, "claude");
    assert!(registry.find(&TokenHash::of("Secret")).is_none());
    assert!(!format!("{registry:?}").contains("secret"));
    assert_eq!(TokenHash::parse(&hash.to_string()), Some(hash));

    registry.set_time(2000);
    assert!(registry.find(&hash).is_none());
    registry.set_time(1500);
    assert!(registry.find(&hash).is_none());
    assert!(
        registry.owns("claude"),
        "the name stays taken until it is revoked"
    );
    assert!(registry.revoke(&ParticipantId::new("claude")));
    assert!(!registry.owns("claude") && registry.find(&TokenHash::of("other")).is_some());
}
