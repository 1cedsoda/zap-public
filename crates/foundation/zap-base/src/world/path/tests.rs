use super::*;

fn p(text: &str) -> VPath {
    VPath::new(text).unwrap()
}

#[test]
fn normalizes() {
    assert_eq!(p("src/./psu//regulator.zap").as_str(), "src/psu/regulator.zap");
    assert_eq!(p("/src/board.zap").as_str(), "src/board.zap");
    assert_eq!(p("src/psu/../board.zap").as_str(), "src/board.zap");
    assert_eq!(p("src/").as_str(), "src");
    assert!(p("").is_root());
    assert!(p("/").is_root());
    assert!(p("a/..").is_root());
    assert_eq!(p("a/b"), p("./a/./b/"));
}

#[test]
fn rejects_escapes_and_backslashes() {
    for escaping in ["..", "../a", "a/../../b", "/..", "a/b/../../.."] {
        assert_eq!(
            VPath::new(escaping).unwrap_err().code(),
            "world.path_escapes_root",
            "{escaping}"
        );
    }
    assert_eq!(
        VPath::new("src\\board.zap").unwrap_err().code(),
        "world.path_backslash"
    );
    assert_eq!(VPath::new("a\0b").unwrap_err().code(), "world.path_nul");
}

#[test]
fn joins() {
    let src = p("src");
    assert_eq!(src.join("psu/regulator.zap").unwrap(), p("src/psu/regulator.zap"));
    assert_eq!(src.join("../lib/r.zap").unwrap(), p("lib/r.zap"));
    assert_eq!(src.join("/rules/jlc.zap").unwrap(), p("rules/jlc.zap"));
    assert_eq!(src.join("../../x").unwrap_err().code(), "world.path_escapes_root");

    let board = p("src/board.zap");
    assert_eq!(
        board.join_from_file("psu/regulator.zap").unwrap(),
        p("src/psu/regulator.zap")
    );
    assert_eq!(board.join_from_file("../lib/r.zap").unwrap(), p("lib/r.zap"));
    assert_eq!(p("board.zap").join_from_file("lib.zap").unwrap(), p("lib.zap"));
    assert_eq!(
        p("board.zap").join_from_file("../x").unwrap_err().code(),
        "world.path_escapes_root"
    );
}

#[test]
fn parts() {
    let path = p("src/board.pcb.zap");
    assert_eq!(path.parent(), Some(p("src")));
    assert_eq!(p("zap.toml").parent(), Some(VPath::root()));
    assert_eq!(VPath::root().parent(), None);
    assert_eq!(path.file_name(), Some("board.pcb.zap"));
    assert_eq!(VPath::root().file_name(), None);
    assert_eq!(path.extension(), Some("zap"));
    assert_eq!(p(".gitignore").extension(), None);
    assert_eq!(p("Makefile").extension(), None);
    assert_eq!(path.components().collect::<Vec<_>>(), ["src", "board.pcb.zap"]);
    assert!(path.starts_with(&p("src")));
    assert!(path.starts_with(&VPath::root()));
    assert!(!p("src2/a").starts_with(&p("src")));
    assert_eq!(VPath::manifest(), p("zap.toml"));
}

#[test]
fn orders_by_component() {
    // Byte order would put `a-b` (0x2d) before `a/b` (0x2f); component order keeps a directory together.
    let mut paths = [p("a-b"), p("b"), p("a/c"), p("a/b"), p("a")];
    paths.sort();
    let sorted: Vec<&str> = paths.iter().map(VPath::as_str).collect();
    assert_eq!(sorted, ["a", "a/b", "a/c", "a-b", "b"]);
}

#[test]
fn rooted_paths_display_and_order() {
    let spec = crate::world::PackageSpec::new(
        crate::world::PackageName::parse("zap/passives").unwrap(),
        crate::world::PackageVersion::new(1, 2, 3),
    );
    let in_package = RootedPath::package(spec, p("src/lib.zap"));
    let in_project = RootedPath::project(p("z.zap"));
    assert_eq!(in_package.to_string(), "@zap/passives:1.2.3/src/lib.zap");
    assert_eq!(in_project.to_string(), "z.zap");
    assert!(in_project < in_package);
}
