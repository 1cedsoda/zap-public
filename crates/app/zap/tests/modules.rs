// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! `examples/antenna`, whose copper a WebAssembly module computes, through every front end with the real runtime: one
//! geometry, and none without trust (docs 19, "Security of imported code").

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zap::cli::Env;
use zap_base::world::ContentHash;
use zap_build::{Build, Checks};
use zap_lang::query::value::Value;
use zap_protocol::Standing;
use zap_session::editor::Editor;

use crate::common;

/// `examples/antenna/lib/antenna.wasm`.
const MODULE: &str = "48e07538da5ad4da67dc3800ea3460bd9243b8a832de661bb8885136c4176a61";
/// The hash of [`geometry`]. Another value on any machine is a bug, unless the module or the design changed.
const GEOMETRY: &str = "d9079b3a56b307d0fc576fa79eba6d2efc4811c370d62126e0bdc3c48daab184";

const UNTRUSTED: &str = "[package]\nname = \"antenna\"\n";

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/antenna")
}

struct Copy(PathBuf);

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Copy {
    /// The example in a directory of its own, with another `zap.toml` if given.
    fn new(name: &str, manifest: Option<&str>) -> Copy {
        let to =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("antenna-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&to);
        let _ = zap::server::state::forget(&to);
        for file in ["zap.toml", "src/main.zap", "src/main.pcb.zap", "lib/antenna.wasm"] {
            let target = to.join(file);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::copy(example().join(file), &target).unwrap();
        }
        if let Some(manifest) = manifest {
            fs::write(to.join("zap.toml"), manifest).unwrap();
        }
        Copy(to)
    }

    /// `zap` as a program, with a home directory in this copy: another machine as far as it can tell.
    fn zap(&self, args: &[&str]) -> (i32, String) {
        let run = Command::new(env!("CARGO_BIN_EXE_zap"))
            .args(args)
            .current_dir(&self.0)
            .env_remove("XDG_CACHE_HOME")
            .env("HOME", self.0.join("home"))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&run.stdout) + String::from_utf8_lossy(&run.stderr);
        (run.status.code().unwrap(), text.into_owned())
    }

    fn read(&self, file: &str) -> Vec<u8> {
        fs::read(self.0.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
    }
}

/// The shapes of every fact the module makes, in whole nanometres.
fn geometry(build: &Build) -> String {
    let mut text = String::new();
    let instances = &build.design().unwrap().instances;
    for instance in instances.iter().filter(|i| !i.path.is_root()) {
        for fact in instance.fragment.facts.iter() {
            if let Some(Value::Geometry(shape)) = fact.value.field("shape").or(fact.value.field("area")) {
                writeln!(text, "{} {} {shape:?}", instance.path, fact.identity).unwrap();
            }
        }
    }
    assert_eq!(text.lines().count(), 2, "copper and keepout: {text}");
    ContentHash::of(text.as_bytes()).to_string()
}

fn command_line(dir: &Path) -> Arc<Build> {
    let env = Env {
        cwd: dir.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    let project = zap::server::open(dir).unwrap();
    let run = zap::cli::commands::open(project, &env, None, zap::code::for_build([])).unwrap();
    run.build
}

/// As `zap edit` and the desktop program open a project.
fn editor(dir: &Path) -> Editor {
    let project = zap::server::open(dir).unwrap();
    Editor::open(zap::server::project_files(&project, None).unwrap()).unwrap()
}

#[test]
fn the_geometry_is_the_same_in_every_front_end() {
    let elsewhere = Copy::new("elsewhere", None);
    for dir in [&example(), &elsewhere.0] {
        let build = command_line(dir);
        let found = &build.analysis(Checks::Program).diagnostics;
        assert!(!found.iter().any(|d| d.is_error()), "{found:?}");
        assert_eq!(geometry(&build), GEOMETRY, "command line");

        let editor = editor(dir);
        assert_eq!(
            geometry(editor.build().unwrap()),
            GEOMETRY,
            "editor server, desktop"
        );

        let loaded = zap::lsp::project::open(dir, None).unwrap();
        let root = zap::lsp::project::uri_of_dir(&loaded.dir);
        let workspace = zap::lsp::Workspace::with_std(&root, loaded.files, loaded.std.files, loaded.std.uri)
            .unwrap()
            .with_code(zap::code::for_preview(&loaded.dir));
        let main = format!("{root}/src/main.zap").parse().unwrap();
        let build = workspace.build(workspace.file_of(&main).unwrap());
        assert_eq!(geometry(&build), GEOMETRY, "language server");
    }
}

#[test]
fn a_trusted_project_builds_identically_on_another_machine() {
    let machines = [Copy::new("one", None), Copy::new("two", None)];
    let made = machines.each_ref().map(|m| {
        // The second build of each has the compiled module on disk.
        for _ in 0..2 {
            for args in [
                &["build", "--netlist", "n"][..],
                &["view", "--schematic", "--svg", "s"],
                &["view", "--board", "--svg", "b"],
                &["lock"],
                &["check"],
            ] {
                let (code, text) = m.zap(args);
                assert_eq!(code, 0, "{args:?}: {text}");
            }
        }
        assert!(
            m.0.join("home/.cache/zap/wasm").is_dir(),
            "nothing kept in the project"
        );
        ["n", "s", "b", "zap.lock/parts.toml"].map(|file| m.read(file))
    });
    assert_eq!(made[0], made[1]);
    let lock = String::from_utf8(made[0][3].clone()).unwrap();
    assert!(
        lock.contains(&format!("[modules]\n\"lib/antenna.wasm\" = \"{MODULE}\"\n")),
        "{lock}"
    );
}

#[test]
fn nothing_is_made_with_a_module_nobody_trusts() {
    let project = Copy::new("untrusted", Some(UNTRUSTED));
    for args in [
        &["check"][..],
        &["build", "--netlist", "made"],
        &["build", "--netlist", "made", "--format", "kicad"],
        &["export", "--fab", "made"],
        &["export", "--kicad", "made", "--step", "made"],
        &["view", "--schematic", "--svg", "made"],
        &["view", "--board", "--svg", "made"],
        &["drc", "--svg", "made"],
        &["lock"],
        &["select"],
        &["parts", "antenna"],
    ] {
        let (code, text) = project.zap(args);
        assert_eq!(code, 1, "{args:?}: {text}");
        assert!(text.contains("wasm.untrusted"), "{args:?}: {text}");
    }
    for made in ["made", "out", "zap.lock", "home"] {
        assert!(!project.0.join(made).exists(), "{made}");
    }
    let (code, text) = project.zap(&["build", "--trust", MODULE]);
    assert_eq!(code, 0, "{text}");
}

#[test]
fn a_waiver_does_not_hide_a_missing_module() {
    let project = Copy::new("waived", Some(UNTRUSTED));
    let main = project.0.join("src/main.zap");
    let text = fs::read_to_string(&main).unwrap();
    let text = text
        .replace(
            "use std::layers::*\n",
            "use std::layers::*\nuse std::design::waive\n",
        )
        .replace(
            "  port rf: Net\n",
            "  port rf: Net\n  waive(\"wasm.untrusted\", because: \"later\")\n",
        );
    fs::write(&main, text).unwrap();
    let (code, text) = project.zap(&["check"]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("error[wasm.untrusted]"), "{text}");
}

/// A command attaches to a running editor, which also runs what only its person trusts.
#[test]
fn a_command_beside_an_editor_ignores_personal_trust() {
    let project = Copy::new("beside", Some(UNTRUSTED));
    trust_personally(&project);
    let _server = common::serve(&project.0);
    assert!(zap::server::running(&project.0).is_some());

    for (args, wanted) in [
        (&["check"][..], "error[wasm.untrusted]"),
        (&["build"], "error[wasm.untrusted]"),
        (&["lock"], "error[wasm.untrusted]"),
        (&["select"], "error[wasm.untrusted]"),
        (&["export"], "error[wasm.personal]"),
    ] {
        let (code, text) = project.zap(args);
        assert_eq!(code, 1, "{args:?}: {text}");
        assert!(text.contains(wanted), "{args:?}: {text}");
    }
    for made in ["out", "zap.lock"] {
        assert!(!project.0.join(made).exists(), "{made}");
    }
    for command in ["check", "build"] {
        let (code, text) = project.zap(&[command, "--trust", MODULE]);
        assert_eq!(code, 0, "{command}: {text}");
    }
}

/// A module of a dependency that changes on disk, and that still runs after the dependencies were read again.
#[test]
fn the_editor_follows_modules_of_dependencies() {
    use zap::server::{Host, watch};
    use zap_client::Connection as _;
    use zap_protocol::{ClientMessage, Hello, Request, RequestId, Role, ServerMessage, Subscription};

    let base = Copy::new("dependency", None);
    let source = fs::read_to_string(base.0.join("src/main.zap")).unwrap();
    let (library, board) = source.split_at(source.find("board Main").unwrap());
    fs::write(base.0.join("src/trace.zap"), library).unwrap();
    fs::write(base.0.join("src/main.zap"), "module Main() {\n}\n").unwrap();
    let dir = base.0.join("board");
    fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = format!(
        "[package]\nname = \"board\"\n\n[dependencies]\nantenna = {{ path = \"..\" }}\n\n\
         [trust]\n\"../lib/antenna.wasm\" = \"{MODULE}\"\n"
    );
    fs::write(dir.join("zap.toml"), manifest).unwrap();
    let main = format!(
        "use std::units::*\nuse std::electrical::Net\nuse std::geometry::*\nuse std::layers::*\n\
         use antenna::trace::MeanderAntenna\n\n{board}"
    );
    fs::write(dir.join("src/main.zap"), main).unwrap();
    fs::rename(base.0.join("src/main.pcb.zap"), dir.join("src/main.pcb.zap")).unwrap();

    let host = Host::start(editor(&dir), Some(dir.clone()));
    let _watcher = watch::watch(&dir, host.handle()).unwrap();
    let mut link = host.handle().in_process();
    let hello = Request::Hello(Hello::new("ada", Role::Writer));
    let subscribe = Request::Subscribe(Subscription::all(Vec::new()));
    for (id, request) in [(1, hello), (2, subscribe)] {
        let id = RequestId(id);
        link.send(ClientMessage { id, request }).unwrap();
    }
    let (mut standing, mut refused) = (None, false);
    let mut until = |wanted: Standing| {
        let of_modules = |found: &[zap_base::diag::Report]| found.iter().any(|f| f.code.starts_with("wasm."));
        let deadline = Instant::now() + Duration::from_secs(60);
        while standing != Some(wanted) || refused != (wanted == Standing::Missing) {
            let left = deadline.saturating_duration_since(Instant::now());
            match link.recv_timeout(left).expect("told in time") {
                ServerMessage::Modules { modules } => standing = modules.first().map(|m| m.standing),
                ServerMessage::Snapshot { snapshot, .. } => {
                    refused = snapshot.findings.is_some_and(|f| of_modules(&f));
                }
                ServerMessage::Delta(delta) => {
                    refused = delta.findings.map_or(refused, |f| of_modules(&f));
                }
                _ => {}
            }
        }
    };
    until(Standing::Trusted);
    let module = base.0.join("lib/antenna.wasm");
    let bytes = fs::read(&module).unwrap();
    fs::write(&module, b"another").unwrap();
    until(Standing::Missing);
    fs::write(&module, bytes).unwrap();
    until(Standing::Trusted);
}

const PERSONAL: &str = "[trust]\n\"lib/antenna.wasm\" = ";

/// As the person at this machine does it.
fn trust_personally(project: &Copy) {
    let file = zap::server::state::file(&project.0, "trust.toml").unwrap();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, format!("{PERSONAL}\"{MODULE}\"\n")).unwrap();
}

/// The author of a repository does not trust their own modules in the name of others.
#[test]
fn personal_trust_does_not_come_with_the_project() {
    let project = Copy::new("planted", Some(UNTRUSTED));
    fs::create_dir(project.0.join(".zap")).unwrap();
    fs::write(
        project.0.join(".zap/trust.toml"),
        format!("{PERSONAL}\"{MODULE}\"\n"),
    )
    .unwrap();
    assert!(zap::code::personal(&project.0).is_empty());
    let (_, text) = project.zap(&["view", "--board", "--svg", "seen"]);
    assert!(
        text.contains("wasm.untrusted") && !text.contains("wasm.personal"),
        "{text}"
    );
}

#[test]
fn personal_trust_is_a_preview() {
    let project = Copy::new("personal", Some(UNTRUSTED));
    trust_personally(&project);

    let (code, text) = project.zap(&["view", "--board", "--svg", "seen"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("warning[wasm.personal]"), "{text}");
    let (code, text) = project.zap(&["export"]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("error[wasm.personal]"), "{text}");
    for args in [&["build"][..], &["check"], &["lock"]] {
        let (code, text) = project.zap(args);
        assert_eq!(code, 1, "{args:?}");
        assert!(text.contains("wasm.untrusted"), "{args:?}: {text}");
    }
    assert!(!project.0.join("out").exists());
    let editor = editor(&project.0);
    let module = &editor.modules()[0];
    assert_eq!(module.standing, Standing::Personal);
    assert_eq!(
        module.declares,
        [
            "extern module MeanderAntenna(f0: Frequency, path: Curve, width: Length = 0.5mm, pitch: Length = 1.5mm, \
          reach: Length = 8mm, ambient stackup: Stackup) -> [layout]"
        ],
        "without its comments"
    );
    assert_eq!(geometry(editor.build().unwrap()), GEOMETRY);
}

#[test]
fn fuel_of_the_project_stops_a_module() {
    let trusted = fs::read_to_string(example().join("zap.toml")).unwrap();
    let project = Copy::new("fuel", Some(&format!("{trusted}\n[limits]\nwasm_fuel = 1000\n")));
    let (code, text) = project.zap(&["build"]);
    assert_eq!(code, 1, "{text}");
    assert!(
        text.contains("error[wasm.error]") && text.contains("1000 units of fuel"),
        "{text}"
    );
}

/// A module replaced on disk while the editor runs, and trust for this machine kept for the next start.
#[test]
fn the_editor_follows_modules_on_disk_and_keeps_trust() {
    use zap::server::{Host, watch};
    use zap_client::Connection as _;
    use zap_protocol::{
        ClientMessage, Hello, Request, RequestId, Role, ServerMessage, Subscription, TrustScope,
    };

    let project = Copy::new("watch", Some(UNTRUSTED));
    let host = Host::start(editor(&project.0), Some(project.0.clone()));
    let _watcher = watch::watch(&project.0, host.handle()).unwrap();
    let mut link = host.handle().in_process();
    let mut send = |id, request| {
        let id = RequestId(id);
        link.send(ClientMessage { id, request }).unwrap();
    };
    send(1, Request::Hello(Hello::new("ada", Role::Writer)));
    send(2, Request::Subscribe(Subscription::all(Vec::new())));
    send(
        3,
        Request::Trust {
            modules: vec![MODULE.to_owned()],
            scope: TrustScope::Personal,
        },
    );
    let until = |wanted: Standing| {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let message = link.recv_timeout(left).expect("told in time");
            if let ServerMessage::Modules { modules } = message
                && modules[0].standing == wanted
            {
                return;
            }
        }
    };
    until(Standing::Personal);
    let module = project.0.join("lib/antenna.wasm");
    let bytes = fs::read(&module).unwrap();
    fs::write(&module, b"another").unwrap();
    until(Standing::Missing);
    fs::write(&module, bytes).unwrap();
    until(Standing::Personal);
    drop(host);
    assert_eq!(zap::code::personal(&project.0).len(), 1);
    assert_eq!(fs::read_to_string(project.0.join("zap.toml")).unwrap(), UNTRUSTED);
}
