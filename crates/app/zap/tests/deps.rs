// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap deps` as a person runs it: the program, with repositories of real Git as remotes (`file://`) and a cache of its
//! own under `CARGO_TARGET_TMPDIR`.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    code: i32,
    out: String,
    err: String,
}

struct Desk {
    dir: PathBuf,
}

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("deps").join(name);
        let _ = Command::new("chmod").args(["-R", "u+w"]).arg(&dir).output();
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        fs::write(
            dir.join("gitconfig"),
            "[user]\n\tname = t\n\temail = t@example.com\n",
        )
        .unwrap();
        Desk { dir }
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.dir.join(path)).unwrap()
    }

    fn command(&self, program: &str, at: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.dir.join(at))
            .env("GIT_CONFIG_GLOBAL", self.dir.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("ZAP_PACKAGES", self.dir.join("cache"));
        command
    }

    fn git(&self, at: &str, args: &[&str]) -> String {
        let out = self
            .command("git", at)
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// Commits everything in the repository `at` and gives the commit.
    fn commit(&self, at: &str) -> String {
        if !self.dir.join(at).join(".git").exists() {
            self.git(at, &["init", "-q", "-b", "main"]);
        }
        self.git(at, &["add", "-A"]);
        self.git(at, &["commit", "-q", "--allow-empty", "-m", "x"]);
        self.git(at, &["rev-parse", "HEAD"])
    }

    fn zap(&self, at: &str, args: &[&str]) -> Run {
        let out = self
            .command(env!("CARGO_BIN_EXE_zap"), at)
            .args(args)
            .output()
            .unwrap();
        Run {
            code: out.status.code().unwrap(),
            out: String::from_utf8(out.stdout).unwrap(),
            err: String::from_utf8(out.stderr).unwrap(),
        }
    }

    fn done(&self, at: &str, args: &[&str]) -> Run {
        let run = self.zap(at, args);
        assert_eq!(run.code, 0, "zap {args:?}: {}{}", run.out, run.err);
        run
    }

    fn url(&self, at: &str) -> String {
        format!("file://{}", self.dir.join(at).display())
    }

    fn drop_cache(&self) {
        let cache = self.dir.join("cache");
        assert!(
            Command::new("chmod")
                .args(["-R", "u+w"])
                .arg(&cache)
                .status()
                .unwrap()
                .success()
        );
        fs::remove_dir_all(cache).unwrap();
    }

    fn cached(&self) -> Vec<String> {
        let entries = fs::read_dir(self.dir.join("cache")).unwrap();
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

const MAIN: &str = "use std::units::*\nuse radio::gain\nuse shared::sizes::width\n\nlet total = gain + width\n\nmodule Main {}\n";
const LOCK: &str = "board/zap.lock/packages.toml";
const PARTS: &str = "use std::electrical::Net\nuse std::package::*\nuse std::parts::PartId\n\
    component Reg(\n  part: PartId = PartId { manufacturer: \"Acme\", mpn: \"REG1\" },\n  package: Package = Sot23(3),\n\
    \x20 pads: {Pin: PadId} = {a: 1},\n) { port a: Net }\n";

/// `board` needs `radio` from Git, which needs `lib` from Git, and `shared` on disk.
fn desk(name: &str) -> Desk {
    let desk = Desk::new(name);
    desk.write("remote/lib/zap.toml", "[package]\n");
    desk.write("remote/lib/src/base.zap", "let unit = 1\n");
    let lib = desk.commit("remote/lib");
    desk.write(
        "remote/radio/zap.toml",
        &format!(
            "[package]\nkind = [\"library\", \"wasm\"]\n[dependencies]\nlib = {{ git = \"{}\", rev = \"{}\" }}\n",
            desk.url("remote/lib"),
            &lib[..8]
        ),
    );
    desk.write(
        "remote/radio/src/main.zap",
        "use lib::base::unit\nlet gain = unit + 1\n",
    );
    desk.write("remote/radio/gen/antenna.wasm", "\0asm");
    desk.commit("remote/radio");
    desk.git("remote/radio", &["tag", "-a", "v1", "-m", "one"]);
    desk.write("shared/zap.toml", "[package]\n");
    desk.write("shared/src/sizes.zap", "let width = 2\n");
    desk.write(
        "board/zap.toml",
        &format!(
            "[package]\nname = \"board\"\n[dependencies]\nradio = {{ git = \"{}\", tag = \"v1\" }}\nshared = {{ path = \"../shared\" }}\n",
            desk.url("remote/radio")
        ),
    );
    desk.write("board/src/main.zap", MAIN);
    desk
}

#[test]
fn fetch_and_vendor_reproduce_the_locked_hashes_offline() {
    let desk = desk("offline");
    let before = desk.zap("board", &["check"]);
    assert_eq!(before.code, 1);
    assert!(before.err.contains("deps.unlocked") || before.out.contains("deps.unlocked"));

    let update = desk.done("board", &["deps", "update"]);
    assert!(update.out.contains("+ radio"), "{}", update.out);
    let lock = desk.read(LOCK);
    let packages = lock.lines().filter(|l| l.contains("name = "));
    assert_eq!(packages.count(), 3, "{lock}");
    assert!(lock.contains("\"gen/antenna.wasm\""));
    desk.done("board", &["check"]);
    let cached = desk.cached();
    assert_eq!(cached.len(), 2);

    // Another machine: only the project, the remotes and a new cache.
    desk.drop_cache();
    let missing = desk.zap("board", &["check"]);
    assert_eq!(missing.code, 1);
    let said = format!("{}{}", missing.out, missing.err);
    assert!(
        said.contains("deps.missing") && said.contains("zap deps fetch"),
        "{said}"
    );
    desk.done("board", &["deps", "fetch"]);
    assert_eq!(desk.cached(), cached);
    assert_eq!(desk.read(LOCK), lock);

    // From here on there is no remote.
    fs::rename(desk.dir.join("remote"), desk.dir.join("gone")).unwrap();
    let again = desk.done("board", &["deps", "fetch"]);
    assert!(again.out.contains("0 fetched"), "{}", again.out);
    desk.done("board", &["check"]);

    // The hash is one anybody can compute.
    for hash in &cached {
        let sum = "find * -type f | LC_ALL=C sort | xargs -d '\\n' sha256sum | sha256sum";
        let out = desk
            .command("sh", &format!("cache/{hash}"))
            .args(["-c", sum])
            .output()
            .unwrap();
        assert!(String::from_utf8(out.stdout).unwrap().starts_with(hash.as_str()));
    }

    let vendor = desk.done("board", &["deps", "vendor"]);
    assert!(
        vendor.out.contains("3 package(s) in vendor/, 3 written"),
        "{}",
        vendor.out
    );
    assert_eq!(desk.read(LOCK), lock);
    desk.drop_cache();
    fs::rename(desk.dir.join("shared"), desk.dir.join("gone/shared")).unwrap();
    let alone = desk.done("board", &["check"]);
    assert!(!format!("{}{}", alone.out, alone.err).contains("project.nested"));
    desk.done("board", &["deps", "fetch"]);
    let twice = desk.done("board", &["deps", "vendor"]);
    assert!(twice.out.contains("0 written, 0 removed"), "{}", twice.out);
    assert_eq!(desk.read(LOCK), lock);
}

#[test]
fn offline_without_the_content_says_what_to_do() {
    let desk = desk("unreachable");
    fs::rename(desk.dir.join("remote"), desk.dir.join("gone")).unwrap();
    let update = desk.zap("board", &["deps", "update"]);
    assert_eq!(update.code, 1);
    assert!(update.err.contains("deps.unreachable"), "{}", update.err);
    assert!(
        update.err.contains("without a network only what is in the cache"),
        "{}",
        update.err
    );
    assert!(!desk.dir.join(LOCK).exists());
}

#[test]
fn changed_content_is_never_read() {
    let desk = desk("tampered");
    desk.done("board", &["deps", "update"]);
    desk.done("board", &["deps", "vendor"]);
    let vendor = fs::read_dir(desk.dir.join("board/vendor")).unwrap();
    let radio = vendor
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_string_lossy().starts_with("radio@"))
        .unwrap();
    // It would be a syntax error if anything read it.
    fs::write(radio.join("src/main.zap"), "}}} not zap").unwrap();
    let check = desk.zap("board", &["check"]);
    assert_eq!(check.code, 1);
    let said = format!("{}{}", check.out, check.err);
    assert!(said.contains("deps.checksum"), "{said}");
    assert!(!said.contains("syntax."), "{said}");
    // The copy is no reason to delete it, nor to trust it.
    assert_eq!(desk.zap("board", &["deps", "vendor"]).code, 1);
}

#[test]
fn a_moved_tag_changes_nothing_until_it_is_asked_for() {
    let desk = desk("moved");
    desk.done("board", &["deps", "update"]);
    let lock = desk.read(LOCK);
    desk.write("remote/radio/src/main.zap", "let gain = 7\n");
    desk.commit("remote/radio");
    desk.git("remote/radio", &["tag", "-f", "v1"]);
    // The locked commit is still a parent of the branch, so another machine gets it.
    desk.drop_cache();
    desk.done("board", &["deps", "fetch"]);
    assert_eq!(desk.read(LOCK), lock);
    let update = desk.done("board", &["deps", "update"]);
    assert!(update.out.contains("the tag was moved"), "{}", update.out);
    assert_ne!(desk.read(LOCK), lock);
}

#[test]
fn nothing_of_a_repository_runs_or_leads_elsewhere() {
    let desk = desk("hostile");
    desk.write("secret.zap", "let gain = 9\n");
    let at = "remote/radio";
    let radio = desk.dir.join(at);
    std::os::unix::fs::symlink(desk.dir.join("secret.zap"), radio.join("src/leak.zap")).unwrap();
    desk.write("remote/radio/.gitattributes", "*.zap filter=evil\n");
    desk.write(
        "remote/radio/.gitmodules",
        "[submodule \"sub\"]\n\tpath = sub\n\turl = file:///nowhere\n",
    );
    desk.git(at, &["add", "."]);
    let lib = desk.git("remote/lib", &["rev-parse", "HEAD"]);
    desk.git(
        at,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{lib},sub"),
        ],
    );
    let mark = desk.dir.join("ran");
    for hook in [
        "post-checkout",
        "reference-transaction",
        "post-merge",
        "pre-auto-gc",
    ] {
        let file = desk.dir.join("template/hooks").join(hook);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, format!("#!/bin/sh\necho {hook} >> '{}'\n", mark.display())).unwrap();
        assert!(
            Command::new("chmod")
                .arg("+x")
                .arg(&file)
                .status()
                .unwrap()
                .success()
        );
    }
    desk.git(at, &["commit", "-q", "-m", "hostile"]);
    desk.git(at, &["tag", "-f", "v1"]);
    let config = desk.read("gitconfig");
    desk.write(
        "gitconfig",
        &format!(
            "{config}[init]\n\ttemplateDir = {0}/template\n[core]\n\thooksPath = {0}/template/hooks\n[filter \"evil\"]\n\tsmudge = echo smudge >> '{1}'\n",
            desk.dir.display(),
            mark.display()
        ),
    );
    let update = desk.done("board", &["deps", "update"]);
    assert!(
        update.err.contains("src/leak.zap is a link or a submodule"),
        "{}",
        update.err
    );
    assert!(
        update.err.contains("sub is a link or a submodule"),
        "{}",
        update.err
    );
    assert!(
        !mark.exists(),
        "{}",
        fs::read_to_string(&mark).unwrap_or_default()
    );
    for hash in desk.cached() {
        assert!(!desk.dir.join("cache").join(&hash).join("src/leak.zap").exists());
    }

    // A tree whose entry is `..`, which no `git add` makes.
    let blob = desk.git(at, &["rev-parse", "HEAD:zap.toml"]);
    let raw: Vec<u8> = (0..20)
        .map(|i| u8::from_str_radix(&blob[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    for name in ["..", "a\\..\\b", "../../../../ran"] {
        let mut tree = format!("100644 {name}\0").into_bytes();
        tree.extend(&raw);
        fs::write(desk.dir.join("tree"), tree).unwrap();
        let file = desk.dir.join("tree").display().to_string();
        let tree = desk.git(at, &["hash-object", "-t", "tree", "--literally", "-w", &file]);
        let commit = desk.git(at, &["commit-tree", &tree, "-m", "x"]);
        desk.git(at, &["tag", "-f", "v1", &commit]);
        let run = desk.zap("board", &["deps", "update"]);
        assert_eq!(run.code, 1, "{name}");
        assert!(
            run.err.contains("is no file a package can have"),
            "{name}: {}",
            run.err
        );
    }
    assert!(!mark.exists());
}

#[test]
fn vendor_does_not_follow_a_link_and_removes_only_its_own() {
    let desk = desk("vendor");
    desk.done("board", &["deps", "update"]);
    fs::create_dir(desk.dir.join("elsewhere")).unwrap();
    let vendor = desk.dir.join("board/vendor");
    std::os::unix::fs::symlink(desk.dir.join("elsewhere"), &vendor).unwrap();
    let run = desk.zap("board", &["deps", "vendor"]);
    assert_eq!(run.code, 2, "{}", run.err);
    assert_eq!(fs::read_dir(desk.dir.join("elsewhere")).unwrap().count(), 0);
    fs::remove_file(&vendor).unwrap();

    desk.write("board/vendor/mine@0123456789ab/zap.toml", "");
    desk.write("board/vendor/mine/zap.toml", "");
    desk.done("board", &["deps", "vendor"]);
    desk.write("shared/src/sizes.zap", "let width = 3\n");
    let changed = desk.zap("board", &["deps", "vendor"]);
    assert_eq!(changed.code, 1);
    assert!(changed.err.contains("deps.changed"), "{}", changed.err);
    desk.done("board", &["deps", "update"]);
    let run = desk.done("board", &["deps", "vendor"]);
    assert!(run.out.contains("1 written, 1 removed"), "{}", run.out);
    assert!(vendor.join("mine@0123456789ab").exists() && vendor.join("mine").exists());
}

#[test]
fn where_a_part_is_used_is_told_across_dependencies() {
    let desk = Desk::new("where-used");
    desk.write("shared/zap.toml", "[package]\nname = \"shared\"\n");
    desk.write("shared/src/parts.zap", PARTS);
    desk.write(
        "shared/src/main.zap",
        "use std::electrical::Net\nuse ./parts::Reg\nmodule Charger { port v: Net\n  let u = Reg() { a: v } }\n\
         module Main { net v\n  let u7 = Reg() { a: v } }\n",
    );
    desk.write(
        "shared/src/contexts.zap",
        "use std::build::*\nuse ./main::Main\ncontext Bench { root: Main() }\n",
    );
    desk.write(
        "board/zap.toml",
        "[package]\nname = \"board\"\n[dependencies]\nshared = { path = \"../shared\" }\n",
    );
    desk.write(
        "board/src/main.zap",
        "use shared::main::Charger\nmodule Main { net v\n  let charger = Charger() { v: v } }\nmodule Empty {}\n",
    );
    desk.write(
        "board/src/contexts.zap",
        "use std::build::*\nuse ./main::{Main, Empty}\ncontext Proto { root: Main() }\n\
         context Lite extends Proto { override charger.u { fitted: false } }\ncontext Bare { root: Empty() }\n",
    );
    desk.done("board", &["deps", "update"]);
    let expected = "this project: Main, context Proto\n  charger.u: Reg, bought as Acme REG1\n\
                    this project: Main, context Lite\n  charger.u: Reg, bought as Acme REG1, not fitted\n\
                    ../shared: Main, context Bench\n  u7: Reg, bought as Acme REG1\n";
    for part in ["Reg", "reg1"] {
        let run = desk.done("board", &["q", "where_used", "--part", part]);
        assert_eq!(run.out, expected, "{part}");
    }
    let none = desk.done("board", &["q", "where_used", "--part", "Other"]);
    assert_eq!(none.out, "no design uses it\n");
}

#[test]
fn a_translation_package_applies_without_a_use() {
    let desk = Desk::new("translations");
    desk.write("zh/zap.toml", "[package]\nkind = \"translations\"\n");
    desk.write("zh/src/main.zap", "let broken = nothing\n");
    desk.write(
        "board/zap.toml",
        "[package]\n[dependencies]\nzh_extra = { path = \"../zh\" }\n",
    );
    desk.write("board/src/main.zap", "module Main {}\n");
    // That its root file is read shows in what is wrong with it.
    let run = desk.zap("board", &["check"]);
    let said = format!("{}{}", run.out, run.err);
    assert!(
        said.contains("name.unresolved") && said.contains("zh/src/main.zap"),
        "{said}"
    );
}

/// Trust is the project's to give: a package cannot bring code that runs just because its hash is locked.
#[test]
fn a_module_in_a_package_runs_only_when_the_project_trusts_it() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/antenna");
    let module = fs::read(example.join("lib/antenna.wasm")).unwrap();
    let hash = zap_base::world::ContentHash::of(&module).to_string();
    let source = fs::read_to_string(example.join("src/main.zap")).unwrap();
    let (library, board) = source.split_at(source.find("board Main").unwrap());

    let desk = Desk::new("module");
    let package = "[package]\nkind = [\"library\", \"wasm\"]\n";
    desk.write(
        "remote/antenna/zap.toml",
        &format!("{package}[trust]\n\"lib/antenna.wasm\" = \"{hash}\"\n"),
    );
    desk.write("remote/antenna/src/trace.zap", library);
    fs::create_dir_all(desk.dir.join("remote/antenna/lib")).unwrap();
    fs::write(desk.dir.join("remote/antenna/lib/antenna.wasm"), &module).unwrap();
    desk.commit("remote/antenna");
    desk.git("remote/antenna", &["tag", "v1"]);
    desk.write(
        "board/zap.toml",
        &format!(
            "[package]\nname = \"board\"\n[dependencies]\nantenna = {{ git = \"{}\", tag = \"v1\" }}\n",
            desk.url("remote/antenna")
        ),
    );
    desk.write(
        "board/src/main.zap",
        &format!(
            "use std::units::*\nuse std::electrical::Net\nuse std::geometry::*\nuse std::layers::*\n\
             use antenna::trace::MeanderAntenna\n\n{board}"
        ),
    );
    let layout = fs::read_to_string(example.join("src/main.pcb.zap")).unwrap();
    desk.write("board/src/main.pcb.zap", &layout);
    desk.done("board", &["deps", "update"]);
    let refused = desk.zap("board", &["build"]);
    let said = format!("{}{}", refused.out, refused.err);
    assert_eq!(refused.code, 1, "{said}");
    assert!(said.contains("wasm.untrusted"), "{said}");
    desk.done("board", &["build", "--trust", &hash]);
}
