#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zap_base::world::{
    Date, DependencyId, FileId, IdeWorld, Inputs, Lock, PackageFiles, PackageName, PackageSpec,
    PackageVersion, Root, VPath, World,
};
use zap_fs::FsWorld;

/// A fresh directory under cargo's per-crate scratch space (never the shared `/tmp`).
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zap-fs").join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: PathBuf, contents: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn p(text: &str) -> VPath {
    VPath::new(text).unwrap()
}

#[test]
fn reads_a_project_directory() {
    let dir = scratch("project");
    write(dir.join("zap.toml"), b"[project]");
    write(dir.join("src/board.zap"), b"board");
    write(dir.join("src/psu/regulator.zap"), b"regulator");
    write(dir.join("assets/data.bin"), &[0xff, 0x00]);
    write(dir.join("out/board.gbr"), b"output");
    write(dir.join(".git/HEAD"), b"ref");

    let world = FsWorld::builder(&dir)
        .inputs(
            Inputs::new()
                .with_today(Date::new(2026, 12, 14).unwrap())
                .with_input("variant", "a"),
        )
        .build()
        .unwrap();

    let id = |text: &str| world.resolve(&Root::Project, &p(text)).unwrap();
    assert_eq!(id("assets/data.bin"), FileId(0));
    assert_eq!(id("src/board.zap"), FileId(1));
    assert_eq!(id("src/psu/regulator.zap"), FileId(2));
    assert_eq!(id("zap.toml"), FileId(3));
    assert_eq!(world.manifest(), Some(FileId(3)));
    assert_eq!(world.today(), Some(Date::new(2026, 12, 14).unwrap()));
    assert_eq!(world.input("variant"), Some("a"));

    assert_eq!(world.source(FileId(1)).unwrap().text(), "board");
    assert_eq!(world.bytes(FileId(0)).unwrap().as_slice(), [0xff, 0x00]);
    assert_eq!(world.source(FileId(0)).unwrap_err().code(), "world.not_utf8");

    assert_eq!(
        world
            .resolve(&Root::Project, &p("missing.zap"))
            .unwrap_err()
            .code(),
        "world.not_found"
    );
    assert_eq!(
        world.resolve(&Root::Project, &p("src")).unwrap_err().code(),
        "world.is_directory"
    );
    assert_eq!(world.source(FileId(40)).unwrap_err().code(), "world.unknown_file");

    let listed: Vec<String> = world
        .files()
        .unwrap()
        .into_iter()
        .map(|id| world.path(id).unwrap().to_string())
        .collect();
    assert_eq!(
        listed,
        [
            "assets/data.bin",
            "src/board.zap",
            "src/psu/regulator.zap",
            "zap.toml"
        ]
    );
}

#[test]
fn new_files_get_new_ids_and_changes_need_invalidation() {
    let dir = scratch("changes");
    write(dir.join("b.zap"), b"one");
    let world = FsWorld::builder(&dir).build().unwrap();
    let b = world.resolve(&Root::Project, &p("b.zap")).unwrap();
    assert_eq!(world.source(b).unwrap().text(), "one");

    write(dir.join("b.zap"), b"two");
    assert_eq!(world.source(b).unwrap().text(), "one");
    world.invalidate(b);
    assert_eq!(world.source(b).unwrap().text(), "two");

    write(dir.join("a.zap"), b"late");
    assert_eq!(world.resolve(&Root::Project, &p("a.zap")).unwrap(), FileId(1));
    assert_eq!(world.resolve(&Root::Project, &p("b.zap")).unwrap(), b);
}

#[test]
fn packages_come_from_the_packages_dir_via_the_lock() {
    let dir = scratch("packages");
    let project = dir.join("project");
    let packages = dir.join("packages");
    write(project.join("src/board.zap"), b"board");
    write(packages.join("zap/passives/1.2.0/src/lib.zap"), b"resistor");
    write(packages.join("zap/passives/1.1.0/src/lib.zap"), b"old");

    let name = PackageName::parse("zap/passives").unwrap();
    let world = FsWorld::builder(&project)
        .packages_dir(&packages)
        .lock(Lock::new().with(name.clone(), PackageVersion::new(1, 2, 0)))
        .build()
        .unwrap();

    let spec = world.package(&name).unwrap();
    assert_eq!(spec, PackageSpec::new(name.clone(), PackageVersion::new(1, 2, 0)));
    let lib = world
        .resolve(&Root::Package(spec.clone()), &p("src/lib.zap"))
        .unwrap();
    assert_eq!(lib, FileId(1));
    assert_eq!(world.source(lib).unwrap().text(), "resistor");
    assert_eq!(world.packages(), [spec]);

    let unlocked = world
        .package(&PackageName::parse("zap/actives").unwrap())
        .unwrap_err();
    assert_eq!(unlocked.code(), "world.package_not_locked");

    let without_dir = FsWorld::builder(&project)
        .lock(Lock::new().with(name.clone(), PackageVersion::new(1, 2, 0)))
        .build()
        .unwrap();
    assert_eq!(
        without_dir.package(&name).unwrap_err().code(),
        "world.package_missing"
    );
}

#[test]
fn missing_root_is_an_error() {
    let dir = scratch("no-root");
    let error = FsWorld::builder(dir.join("absent")).build().unwrap_err();
    assert_eq!(error.code(), "world.not_found");
}

#[test]
fn a_path_must_match_the_spelling_on_disk() {
    let dir = scratch("case");
    write(dir.join("src/board.zap"), b"board");
    let world = FsWorld::builder(&dir).build().unwrap();
    assert!(world.resolve(&Root::Project, &p("src/board.zap")).is_ok());
    // Linux reports the file as missing; a case-insensitive file system finds it, and the spelling check
    // refuses it, so the project behaves the same on both.
    let code = world
        .resolve(&Root::Project, &p("src/Board.zap"))
        .unwrap_err()
        .code();
    assert!(
        code == "world.not_found" || code == "world.case_mismatch",
        "{code}"
    );
    let code = world
        .resolve(&Root::Project, &p("SRC/board.zap"))
        .unwrap_err()
        .code();
    assert!(
        code == "world.not_found" || code == "world.case_mismatch",
        "{code}"
    );
}

#[cfg(unix)]
#[test]
fn symlinks_out_of_the_project_are_not_project_files() {
    let outside = scratch("outside");
    write(outside.join("secret.txt"), b"secret");
    let dir = scratch("links");
    write(dir.join("board.zap"), b"board");
    write(dir.join("lib/part.zap"), b"part");
    std::os::unix::fs::symlink(outside.join("secret.txt"), dir.join("secret.txt")).unwrap();
    std::os::unix::fs::symlink(dir.join("lib/part.zap"), dir.join("alias.zap")).unwrap();
    let world = FsWorld::builder(&dir).build().unwrap();

    let listed: Vec<String> = world
        .files()
        .unwrap()
        .into_iter()
        .map(|id| world.path(id).unwrap().to_string())
        .collect();
    assert!(!listed.iter().any(|path| path.contains("secret")), "{listed:?}");
    assert!(listed.iter().any(|path| path.contains("alias.zap")), "{listed:?}");
    assert_eq!(
        world
            .resolve(&Root::Project, &p("secret.txt"))
            .unwrap_err()
            .code(),
        "world.outside_root"
    );
    let alias = world.resolve(&Root::Project, &p("alias.zap")).unwrap();
    assert_eq!(world.source(alias).unwrap().text(), "part");
}

#[test]
fn a_verified_package_is_not_read_from_disk_again() {
    let dir = scratch("verified");
    write(dir.join("board/main.zap"), b"board");
    write(dir.join("radio/main.zap"), b"changed after the check");
    write(dir.join("radio/new.zap"), b"new");
    let mut files = PackageFiles::new();
    for (path, data) in [
        ("main.zap", "checked"),
        ("demo/zap.toml", ""),
        ("demo/main.zap", "demo"),
    ] {
        files.add(path, data.as_bytes()).unwrap();
    }
    let id = DependencyId::new("../radio");
    let root = Root::Dependency(id.clone());
    let world = FsWorld::builder(dir.join("board"))
        .dependencies(BTreeMap::from([(id.clone(), dir.join("radio"))]))
        .verified(BTreeMap::from([(id, Arc::new(files))]))
        .build()
        .unwrap();
    let main = world.resolve(&root, &p("main.zap")).unwrap();
    assert_eq!(world.source(main).unwrap().text(), "checked");
    let code = |path: &str| world.resolve(&root, &p(path)).unwrap_err().code();
    assert_eq!(code("new.zap"), "world.not_found");
    assert_eq!(code("Main.zap"), "world.case_mismatch");
    // The project in `demo` is another one.
    assert_eq!(world.files().unwrap().len(), 2);
}
