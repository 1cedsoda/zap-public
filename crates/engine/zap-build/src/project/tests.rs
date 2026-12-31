use std::path::Path;

use zap_base::world::{DependencyId, MemoryDisk, Root, RootedPath, VPath};
use zap_lang::project::LinkProblem;

use super::{Project, between, files, root_dir};

fn at(path: &str) -> &Path {
    Path::new(path)
}

#[test]
fn the_nearest_manifest_above_a_path_is_the_project() {
    let disk = MemoryDisk::new()
        .file("/repo/zap.toml", "[package]\nmain = \"src/top.zap\"\n")
        .file("/repo/src/a/b.zap", "")
        .file("/repo/blocks/zap.toml", "")
        .file("/repo/blocks/src/main.zap", "");
    let outer = Project::discover(&disk, at("/repo/src/a")).unwrap();
    assert_eq!(
        (outer.dir.as_path(), outer.main.as_str()),
        (at("/repo"), "src/top.zap")
    );
    let file = Project::discover(&disk, at("/repo/src/a/b.zap")).unwrap();
    assert_eq!(
        (file.dir.as_path(), file.main.as_str()),
        (at("/repo"), "src/a/b.zap")
    );
    // A nested project is a project like any other when it is the one opened.
    let inner = Project::discover(&disk, at("/repo/blocks/src")).unwrap();
    assert_eq!(inner.dir, at("/repo/blocks"));
    assert_eq!(inner.name(), "blocks");
}

#[test]
fn a_std_on_the_disk_has_its_folders_too() {
    let disk = MemoryDisk::new()
        .file("/p/zap.toml", "[std]\npath = \"../std\"\n")
        .file("/p/src/main.zap", "")
        .file("/std/package.zap", "a")
        .file("/std/package/chip.zap", "b")
        .file("/std/package/README.md", "");
    let project = Project::discover(&disk, at("/p")).unwrap();
    let files = project.std_files(&disk, None).unwrap();
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    assert_eq!(files, [("package.zap", "a"), ("package/chip.zap", "b")]);
}

#[test]
fn the_search_stays_in_the_git_repository() {
    let disk = MemoryDisk::new()
        .file("/home/zap.toml", "")
        .file("/home/repo/.git/HEAD", "")
        .file("/home/repo/src/main.zap", "")
        // A worktree or submodule has a file.
        .file("/home/tree/.git", "gitdir: ..")
        .file("/home/tree/zap.toml", "")
        .file("/home/tree/src/main.zap", "");
    assert_eq!(root_dir(&disk, at("/home/repo/src")), None);
    assert_eq!(
        root_dir(&disk, at("/home/tree/src")).as_deref(),
        Some(at("/home/tree"))
    );
    assert_eq!(root_dir(&disk, at("/home")).as_deref(), Some(at("/home")));
    let error = Project::discover(&disk, at("/home/repo")).unwrap_err();
    assert_eq!(error.code(), "project.not_found");
    let missing = Project::discover(&disk, at("/home/none")).unwrap_err();
    assert_eq!(missing.code(), "project.disk");
}

#[test]
fn a_file_in_no_project_is_one_of_its_own() {
    let disk = MemoryDisk::new()
        .file("/tmp/try.zap", "")
        .file("/tmp/other/zap.toml", "");
    let project = Project::discover(&disk, at("/tmp/try.zap")).unwrap();
    assert!(!project.has_manifest);
    assert_eq!(
        (project.dir.as_path(), project.main.as_str()),
        (at("/tmp"), "try.zap")
    );
    assert_eq!(project.link(&disk, None).unwrap(), super::Linked::default());
}

#[test]
fn links_name_directories_from_the_project() {
    let disk = MemoryDisk::new()
        .file(
            "/w/board/zap.toml",
            "[dependencies]\na = { path = \"../a\" }\nv = { path = \"vendor/v\" }\n",
        )
        .file("/w/board/vendor/v/zap.toml", "")
        .file("/w/board/target/x/zap.toml", "")
        .file("/w/board/loose/zap.toml", "")
        .file(
            "/w/a/zap.toml",
            "[dependencies]\nback = { path = \"../board\" }\nv = { path = \"../board/vendor/v\" }\n",
        )
        .file("/w/a/sub/zap.toml", "");
    let project = Project::discover(&disk, at("/w/board")).unwrap();
    let linked = project.link(&disk, None).unwrap();
    let dependency = |dir: &str| Root::Dependency(DependencyId::new(dir));
    let link = |root: &Root, name: &str| linked.links.dependency(root, name).cloned();
    assert_eq!(link(&Root::Project, "a"), Some(Ok(dependency("../a"))));
    assert_eq!(link(&Root::Project, "v"), Some(Ok(dependency("vendor/v"))));
    assert_eq!(link(&dependency("../a"), "v"), Some(Ok(dependency("vendor/v"))));
    assert_eq!(link(&dependency("../a"), "back"), Some(Err(LinkProblem::Cycle)));
    let nested: Vec<RootedPath> = linked.links.nested.iter().cloned().collect();
    let folder = |root: Root, path: &str| RootedPath::new(root, VPath::new(path).unwrap());
    assert_eq!(
        nested,
        [
            folder(Root::Project, "loose"),
            folder(Root::Project, "vendor/v"),
            folder(dependency("../a"), "sub"),
        ]
    );
    let own: Vec<String> = files(&disk, &project.dir)
        .unwrap()
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    assert_eq!(own, ["zap.toml"]);
}

#[test]
fn between_two_directories() {
    assert_eq!(between(at("/w/board"), at("/w/shared/x")), "../shared/x");
    assert_eq!(between(at("/w/board"), at("/w/board/vendor/v")), "vendor/v");
    assert_eq!(between(at("/w/board"), at("/w")), "..");
}
