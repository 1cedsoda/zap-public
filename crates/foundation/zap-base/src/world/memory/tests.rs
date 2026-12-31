use super::*;
use crate::world::{ContentHash, Date, PackageVersion};

fn p(text: &str) -> VPath {
    VPath::new(text).unwrap()
}

fn passives() -> PackageSpec {
    PackageSpec::new(
        PackageName::parse("zap/passives").unwrap(),
        PackageVersion::new(1, 2, 0),
    )
}

fn project() -> MemoryWorld {
    MemoryWorld::builder()
        .file("src/board.zap", "board")
        .file("zap.toml", "[project]")
        .file("/src/psu/../lib.zap", "lib")
        .file("assets/logo.bin", vec![0u8, 159, 146, 150])
        .package_file(passives(), "src/lib.zap", "resistor")
        .lock(Lock::new().with(
            PackageName::parse("zap/passives").unwrap(),
            PackageVersion::new(1, 2, 0),
        ))
        .inputs(
            Inputs::new()
                .with_today(Date::new(2026, 12, 14).unwrap())
                .with_input("variant", "b"),
        )
        .build()
        .unwrap()
}

#[test]
fn ids_follow_path_order() {
    let world = project();
    let id = |text: &str| world.resolve(&Root::Project, &p(text)).unwrap();
    assert_eq!(id("assets/logo.bin"), FileId(0));
    assert_eq!(id("src/board.zap"), FileId(1));
    assert_eq!(id("src/lib.zap"), FileId(2));
    assert_eq!(id("zap.toml"), FileId(3));
    let package_file = world
        .resolve(&Root::Package(passives()), &p("src/lib.zap"))
        .unwrap();
    assert_eq!(package_file, FileId(4));
    assert_eq!(world.path(FileId(2)), Some(RootedPath::project(p("src/lib.zap"))));
    assert_eq!(world.path(FileId(9)), None);
}

#[test]
fn ids_do_not_depend_on_insertion_order() {
    let files = [("b.zap", "b"), ("a/c.zap", "c"), ("a.zap", "a")];
    let forward = MemoryWorld::from_files(files).unwrap();
    let mut reversed = files;
    reversed.reverse();
    let backward = MemoryWorld::from_files(reversed).unwrap();
    for (path, _) in files {
        assert_eq!(
            forward.resolve(&Root::Project, &p(path)).unwrap(),
            backward.resolve(&Root::Project, &p(path)).unwrap()
        );
    }
}

#[test]
fn reads_sources_and_bytes() {
    let world = project();
    let board = world.resolve(&Root::Project, &p("src/board.zap")).unwrap();
    let source = world.source(board).unwrap();
    assert_eq!(source.text(), "board");
    assert_eq!(source.id(), board);
    assert_eq!(source.hash(), ContentHash::of(b"board"));

    let logo = world.resolve(&Root::Project, &p("assets/logo.bin")).unwrap();
    let bytes = world.bytes(logo).unwrap();
    assert_eq!(bytes.as_slice(), [0u8, 159, 146, 150]);
    assert_eq!(bytes.hash(), ContentHash::of(&[0, 159, 146, 150]));
    let error = world.source(logo).unwrap_err();
    assert_eq!(error.code(), "world.not_utf8");
    assert!(matches!(
        error.kind(),
        crate::world::WorldErrorKind::NotUtf8 { path, valid_up_to: 1 } if path == "assets/logo.bin"
    ));

    assert_eq!(world.source(FileId(77)).unwrap_err().code(), "world.unknown_file");
    assert_eq!(
        world
            .resolve(&Root::Project, &p("src/none.zap"))
            .unwrap_err()
            .code(),
        "world.not_found"
    );
}

#[test]
fn build_rejects_bad_and_duplicate_paths() {
    let duplicate = MemoryWorld::from_files([("a.zap", "1"), ("./a.zap", "2")]).unwrap_err();
    assert_eq!(duplicate.code(), "world.duplicate_path");
    let escaping = MemoryWorld::from_files([("../a.zap", "1")]).unwrap_err();
    assert_eq!(escaping.code(), "world.invalid_path");
    assert!(matches!(
        escaping.kind(),
        crate::world::WorldErrorKind::InvalidPath { source } if source.code() == "world.path_escapes_root"
    ));
    assert_eq!(
        MemoryWorld::from_files([("/", "1")]).unwrap_err().code(),
        "world.is_directory"
    );
}

#[test]
fn edits_keep_ids_stable() {
    let mut world = MemoryWorld::from_files([("b.zap", "b"), ("d.zap", "d")]).unwrap();
    let b = world.resolve(&Root::Project, &p("b.zap")).unwrap();
    assert_eq!(world.set_file(Root::Project, p("b.zap"), "b2").unwrap(), b);
    assert_eq!(world.source(b).unwrap().text(), "b2");
    let a = world.set_file(Root::Project, p("a.zap"), "a").unwrap();
    assert_eq!(a, FileId(2));

    assert_eq!(world.remove_file(&Root::Project, &p("b.zap")), Some(b));
    assert_eq!(
        world.resolve(&Root::Project, &p("b.zap")).unwrap_err().code(),
        "world.not_found"
    );
    assert_eq!(world.source(b).unwrap_err().code(), "world.not_found");
    assert_eq!(world.remove_file(&Root::Project, &p("b.zap")), None);
    assert_eq!(world.set_file(Root::Project, p("b.zap"), "back").unwrap(), b);
}

#[test]
fn packages_resolve_through_the_lock() {
    let world = project();
    assert_eq!(
        world
            .package(&PackageName::parse("zap/passives").unwrap())
            .unwrap(),
        passives()
    );
    let unlocked = world
        .package(&PackageName::parse("zap/actives").unwrap())
        .unwrap_err();
    assert_eq!(unlocked.code(), "world.package_not_locked");

    let newer = MemoryWorld::builder()
        .package_file(passives(), "src/lib.zap", "x")
        .lock(Lock::new().with(
            PackageName::parse("zap/passives").unwrap(),
            PackageVersion::new(2, 0, 0),
        ))
        .build()
        .unwrap();
    let missing = newer
        .package(&PackageName::parse("zap/passives").unwrap())
        .unwrap_err();
    assert_eq!(missing.code(), "world.package_missing");
}

#[test]
fn manifest_and_inputs() {
    let world = project();
    assert_eq!(world.manifest(), Some(FileId(3)));
    assert_eq!(world.today(), Some(Date::new(2026, 12, 14).unwrap()));
    assert_eq!(world.input("variant"), Some("b"));
    assert_eq!(world.input("other"), None);

    let bare = MemoryWorld::from_files([("src/a.zap", "")]).unwrap();
    assert_eq!(bare.manifest(), None);
    assert_eq!(bare.today(), None);
}

#[test]
fn ide_listing_and_source_lookup() {
    let world = project();
    let listed: Vec<String> = world
        .files()
        .unwrap()
        .into_iter()
        .map(|id| world.path(id).unwrap().to_string())
        .collect();
    assert_eq!(
        listed,
        [
            "assets/logo.bin",
            "src/board.zap",
            "src/lib.zap",
            "zap.toml",
            "@zap/passives:1.2.0/src/lib.zap"
        ]
    );
    assert_eq!(world.packages(), [passives()]);

    assert_eq!(SourceLookup::name(&world, FileId(1)), Some("src/board.zap"));
    assert_eq!(SourceLookup::text(&world, FileId(1)), Some("board"));
    assert_eq!(SourceLookup::text(&world, FileId(0)), None);
}

#[test]
fn diagnostics_order_by_path_not_by_session_ids() {
    use crate::diag::{Code, Diagnostic, Span};

    let mut session = MemoryWorld::builder().file("b.zap", "b").build().unwrap();
    let b = session.resolve(&Root::Project, &p("b.zap")).unwrap();
    let a = session.set_file(Root::Project, p("a.zap"), "a").unwrap();
    // The file created later has the later id although its path sorts first.
    assert!(a > b);
    let fresh = MemoryWorld::builder()
        .file("a.zap", "a")
        .file("b.zap", "b")
        .build()
        .unwrap();

    let order = |world: &MemoryWorld| -> Vec<String> {
        let id = |name: &str| world.resolve(&Root::Project, &p(name)).unwrap();
        let mut items = vec![
            Diagnostic::error(Code("x.b"), Span::new(id("b.zap"), 0, 1), "in b"),
            Diagnostic::error(Code("x.a"), Span::new(id("a.zap"), 0, 1), "in a"),
        ];
        crate::diag::normalize_by_path(&mut items, world);
        items.into_iter().map(|d| d.message).collect()
    };
    assert_eq!(order(&session), ["in a", "in b"]);
    assert_eq!(order(&session), order(&fresh));
    assert_eq!(
        session.table.sort_key(a).map(ToString::to_string).as_deref(),
        Some("a.zap")
    );
}
