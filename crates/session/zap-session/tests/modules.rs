#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! WebAssembly modules in a session: who lets one run, for whom, and what the clients hear of it (docs 19, "Security of
//! imported code"). The host is a stand-in that returns one number; `zap-wasm` has the tests of the real one.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use zap_base::abi::{Cbor, Encode as _, Quantity};
use zap_base::num::{Bound, Rational};
use zap_base::world::{ContentHash, Root, RootedPath, VPath};
use zap_build::modules::Runtime;
use zap_lang::code::{CodeError, CodeHost, CodeLimits, ModuleBytes};
use zap_protocol::{
    Cause, ClientMessage, Hello, Level, ModuleInfo, ParticipantId, ParticipantKind, Reply, Request,
    RequestId, Rights, Role, ServerMessage, Standing, Subscription, TrustScope,
};
use zap_session::editor::{ClientId, Editor, Input, ModuleChange, Output, ProjectFiles};
use zap_session::rights::{Authority, Grant, TokenHash};

const MODULE: &[u8] = b"the bytes of a module";
const TOML: &str = "[package]\nname = \"w\"\nversion = \"1\" # stays\n";
const ADA: ClientId = ClientId(1);
const OTHER: ClientId = ClientId(2);

#[derive(Debug, Default)]
struct OneMillimetre(AtomicUsize);

impl CodeHost for OneMillimetre {
    fn call(&self, _: &ModuleBytes, _: &str, _: &[u8], _: &CodeLimits) -> Result<Vec<u8>, CodeError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let value = Rational::new(1, 1000).unwrap();
        let value: Cbor = Quantity::point(Bound::Exact(value)).encode();
        Ok(value.to_bytes())
    }
}

fn hash() -> String {
    ContentHash::of(MODULE).to_string()
}

struct World {
    editor: Editor,
    host: Arc<OneMillimetre>,
    next: u64,
}

impl World {
    fn new(manifest: &str) -> World {
        let main = format!(
            "use std::units::*\nextern fn width(n: Int) -> Length from wasm(\"m.wasm\", sha256: \"{}\")\n\
             module Main() {{\n  assert width(1) == 1mm\n}}\n",
            hash()
        );
        let host = Arc::new(OneMillimetre::default());
        let files = [("src/main.zap", main.as_str()), ("zap.toml", manifest)];
        let editor = Editor::open(ProjectFiles {
            name: "w".to_owned(),
            root: "src/main.zap".to_owned(),
            files: files.map(|(p, t)| (p.to_owned(), t.to_owned())).into(),
            std: zap_lang::project::stdlib::embedded(),
            modules: vec![(
                RootedPath::new(Root::Project, VPath::new("src/m.wasm").unwrap()),
                MODULE.to_vec(),
            )],
            code: Runtime {
                host: Some(Arc::clone(&host) as Arc<dyn CodeHost>),
                ..Runtime::default()
            },
            ..ProjectFiles::default()
        })
        .unwrap();
        let mut world = World {
            editor,
            host,
            next: 0,
        };
        world.join(ADA, Authority::Owner, Hello::new("ada", Role::Writer));
        world
    }

    fn join(&mut self, client: ClientId, authority: Authority, hello: Hello) -> Vec<Output> {
        self.editor.handle(Input::Connect(client, authority));
        self.ask(client, Request::Hello(hello));
        self.ask(client, Request::Subscribe(Subscription::all(Vec::new())))
    }

    fn ask(&mut self, client: ClientId, request: Request) -> Vec<Output> {
        self.next += 1;
        let id = RequestId(self.next);
        self.editor
            .handle(Input::Message(client, ClientMessage { id, request }))
    }

    fn trust(&mut self, client: ClientId, scope: TrustScope) -> Vec<Output> {
        let modules = vec![hash()];
        self.ask(client, Request::Trust { modules, scope })
    }

    fn standing(&self) -> Standing {
        self.editor.modules()[0].standing
    }

    fn codes(&self) -> Vec<&str> {
        self.editor.findings().iter().map(|r| r.code.as_str()).collect()
    }

    fn manifest(&self) -> String {
        self.editor.text("zap.toml").unwrap()
    }
}

fn told(out: &[Output], client: ClientId) -> Option<Vec<ModuleInfo>> {
    out.iter().rev().find_map(|o| match o {
        Output::Send(c, ServerMessage::Modules { modules }) if *c == client => Some(modules.clone()),
        _ => None,
    })
}

fn failure(out: &[Output]) -> &str {
    out.iter()
        .find_map(|o| match o {
            Output::Send(
                _,
                ServerMessage::Reply {
                    reply: Reply::Failed { code, .. },
                    ..
                },
            ) => Some(code.as_str()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no failure: {out:?}"))
}

#[test]
fn a_person_trusts_for_the_project_in_one_undoable_step() {
    let mut w = World::new(TOML);
    assert_eq!(w.codes(), ["wasm.untrusted"]);
    assert_eq!(w.host.0.load(Ordering::SeqCst), 0, "it did not run");

    let netlist = || Request::Query(zap_protocol::Query::Netlist);
    let out = w.ask(ADA, netlist());
    assert_eq!(
        failure(&out),
        "session.no_design",
        "no netlist without the module's part"
    );

    let out = w.trust(ADA, TrustScope::Project);
    assert!(matches!(
        w.ask(ADA, netlist())[..],
        [Output::Send(_, ServerMessage::Answer { .. })]
    ));
    assert_eq!(
        w.manifest(),
        format!("{TOML}\n[trust]\n\"src/m.wasm\" = \"{}\"\n", hash())
    );
    assert!(
        out.iter()
            .any(|o| matches!(o, Output::Write(files) if files[0].path == "zap.toml"))
    );
    let modules = told(&out, ADA).expect("the clients hear of it");
    assert_eq!(modules[0].standing, Standing::Trusted);
    assert_eq!(modules[0].declares, ["extern fn width(n: Int) -> Length"]);
    assert_eq!(w.codes(), Vec::<&str>::new());

    w.ask(ADA, Request::Undo);
    assert_eq!((w.standing(), w.manifest().as_str()), (Standing::Untrusted, TOML));
}

#[test]
fn a_person_trusts_for_a_preview_only() {
    let mut w = World::new(TOML);
    let revision = w.editor.revision();
    let out = w.trust(ADA, TrustScope::Personal);
    assert_eq!(w.manifest(), TOML, "nothing others get");
    assert!(
        out.iter()
            .any(|o| matches!(o, Output::KeepTrust(kept) if kept["src/m.wasm"] == ContentHash::of(MODULE)))
    );
    let delta = out.iter().find_map(|o| match o {
        Output::Send(_, ServerMessage::Delta(delta)) => Some(delta),
        _ => None,
    });
    let delta = delta.expect("the findings changed");
    assert_eq!((&delta.cause, delta.revision), (&Cause::Modules, revision));
    assert_eq!(
        w.codes(),
        ["wasm.personal"],
        "it runs, and the design says what it is worth"
    );
    assert_eq!(w.standing(), Standing::Personal);
    assert!(w.editor.build().unwrap().preview_only().is_some());
}

#[test]
fn nobody_but_a_writing_person_trusts() {
    let granted = |kind, level| {
        let id = ParticipantId::new("guest");
        let rights = Rights::of(level);
        (
            Authority::Token(TokenHash::of("t")),
            Some(Grant { id, kind, rights }),
        )
    };
    let person = Hello::new("guest", Role::Writer);
    let command = Hello {
        kind: ParticipantKind::Cli,
        ..person.clone()
    };
    let cases = [
        // An agent of the owner, one with a token that says it is a person, a command.
        (
            (Authority::Owner, None),
            Hello::agent("claude"),
            "session.human_only",
        ),
        (
            granted(ParticipantKind::Agent, Level::Propose),
            person.clone(),
            "session.human_only",
        ),
        ((Authority::Owner, None), command, "session.human_only"),
        // People who view, or who may only propose.
        (
            (Authority::Owner, None),
            Hello::new("guest", Role::Viewer),
            "session.read_only",
        ),
        (
            granted(ParticipantKind::Human, Level::Propose),
            person,
            "session.read_only",
        ),
    ];
    for ((authority, grant), hello, code) in cases {
        let mut w = World::new(TOML);
        if let Some(grant) = grant {
            let hash = TokenHash::of("t");
            w.editor.grant(Authority::Owner, grant, hash).unwrap();
        }
        w.join(OTHER, authority, hello.clone());
        for scope in [TrustScope::Project, TrustScope::Personal] {
            let out = w.trust(OTHER, scope);
            assert_eq!(failure(&out), code, "{hello:?}");
            assert!(!out.iter().any(|o| matches!(o, Output::KeepTrust(_))));
        }
        assert_eq!((w.standing(), w.manifest().as_str()), (Standing::Untrusted, TOML));
        assert_eq!(w.host.0.load(Ordering::SeqCst), 0, "it did not run");
    }
}

/// The other way into `[trust]`: a change of the text of `zap.toml`.
#[test]
fn a_change_of_the_manifest_by_an_agent_is_a_proposal() {
    for hello in [
        Hello::agent("claude"),
        Hello {
            kind: ParticipantKind::Cli,
            ..Hello::new("zap", Role::Writer)
        },
    ] {
        let mut w = World::new(TOML);
        w.join(OTHER, Authority::Owner, hello);
        let at = u32::try_from(TOML.len()).unwrap();
        let edit = zap_protocol::EditText::new(
            w.editor.revision(),
            vec![zap_protocol::FileChange {
                path: "zap.toml".to_owned(),
                change: zap_protocol::Change::Edit {
                    edits: vec![zap_protocol::TextRange {
                        start: at,
                        end: at,
                        insert: format!("[trust]\nx = \"{}\"\n", hash()),
                    }],
                },
            }],
        );
        w.ask(OTHER, Request::EditText(edit));
        assert_eq!(w.editor.proposals().len(), 1);
        assert_eq!((w.standing(), w.manifest().as_str()), (Standing::Untrusted, TOML));
        assert_eq!(w.host.0.load(Ordering::SeqCst), 0, "a proposal runs nothing");
    }
}

/// An operation judges its result by the design with its modules, or it would refuse or allow the wrong things.
#[test]
fn an_operation_sees_what_the_modules_give() {
    use zap_base::world::MemoryWorld;
    use zap_session::ops::{Project, check};

    let main = format!(
        "use std::units::*\nextern fn width(n: Int) -> Length from wasm(\"m.wasm\", sha256: \"{}\")\n\
         module Main() {{\n  assert width(1) == 1mm\n}}\n",
        hash()
    );
    let manifest = format!("{TOML}\n[trust]\n\"src/m.wasm\" = \"{}\"\n", hash());
    let std = zap_lang::project::stdlib::embedded();
    let std = std.into_iter().map(|(p, t)| (format!("std/{p}"), t.into_bytes()));
    let own = [
        ("src/main.zap".to_owned(), main.into_bytes()),
        ("zap.toml".to_owned(), manifest.into_bytes()),
        ("src/m.wasm".to_owned(), MODULE.to_vec()),
    ];
    let world = MemoryWorld::from_files(std.chain(own)).unwrap();
    let project = Project::new(world, VPath::new("src/main.zap").unwrap());
    let op = |condition: &str| zap_protocol::op::Operation::AddAssert {
        condition: condition.to_owned(),
        in_component: None,
    };
    let codes = |project: &Project, condition: &str| -> Vec<String> {
        let report = check(project, &op(condition)).unwrap();
        report.diagnostics.iter().map(|d| d.code.to_string()).collect()
    };
    assert!(codes(&project, "width(2) == 1mm").contains(&"wasm.host".to_owned()));
    let project = project.with_code(Runtime {
        host: Some(Arc::new(OneMillimetre::default())),
        ..Runtime::default()
    });
    assert_eq!(codes(&project, "width(2) == 1mm"), [""; 0]);
    assert_eq!(codes(&project, "width(2) == 2mm"), ["assert.failed"]);
}

#[test]
fn trust_is_for_the_bytes_a_person_saw() {
    let trusted = format!("{TOML}\n[trust]\n\"src/m.wasm\" = \"{}\"\n", hash());
    let mut w = World::new(&trusted);
    assert_eq!(w.standing(), Standing::Trusted);
    let other = |bytes: Option<&[u8]>| {
        Input::Modules(vec![ModuleChange {
            path: "src/m.wasm".to_owned(),
            bytes: bytes.map(<[u8]>::to_vec),
        }])
    };
    let out = w.editor.handle(other(Some(b"something else")));
    let modules = told(&out, ADA).unwrap();
    assert_eq!(
        (modules[0].standing, modules[0].changed),
        (Standing::Missing, true)
    );
    assert_eq!(w.codes(), ["wasm.missing"]);
    // The file has neither the checksum that was shown nor one the program names.
    for wanted in [hash(), ContentHash::of(b"something else").to_string()] {
        let modules = vec![wanted];
        let scope = TrustScope::Project;
        let out = w.ask(ADA, Request::Trust { modules, scope });
        assert_eq!(failure(&out), "session.unknown_module");
    }
    w.editor.handle(other(None));
    assert_eq!(w.editor.modules()[0].sha256, None);
    w.editor.handle(other(Some(MODULE)));
    assert_eq!((w.standing(), w.codes().len()), (Standing::Trusted, 0));
}
