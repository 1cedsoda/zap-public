use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use zap_base::world::{
    Checkout, CommitId, GitRequest, GitUrl, MemoryDisk, PackageFiles, RemoteError, Remotes, Root,
};
use zap_lang::project::LinkProblem;

use super::{Mode, PackageCache, PackagePins, Resolved, read_package, resolve};
use crate::project::{Linked, Project};

const LANGUAGE: &str = "[package]\n[dependencies]\n";
const CACHE: &str = "/cache";

/// Repositories by address and request; counts what is asked of them.
#[derive(Default)]
struct Hosts {
    commits: BTreeMap<(String, String), (char, PackageFiles)>,
    asked: RefCell<Vec<String>>,
}

fn package(files: &[(&str, &str)]) -> PackageFiles {
    let mut out = PackageFiles::new();
    for (path, text) in files {
        out.add(path, text.as_bytes()).unwrap();
    }
    out
}

impl Hosts {
    fn with(mut self, url: &str, request: &str, commit: char, files: &[(&str, &str)]) -> Hosts {
        self.commits
            .insert((url.to_owned(), request.to_owned()), (commit, package(files)));
        self
    }
}

impl Remotes for Hosts {
    fn fetch(
        &self,
        url: &GitUrl,
        request: &GitRequest,
        _: Option<&CommitId>,
    ) -> Result<Checkout, RemoteError> {
        self.asked.borrow_mut().push(format!("{url} {request}"));
        let found = self.commits.get(&(url.to_string(), request.to_string()));
        let (commit, files) =
            found.ok_or_else(|| RemoteError::unreachable(url.to_string(), "no network".to_owned()))?;
        Ok(Checkout {
            commit: CommitId::new(commit.to_string().repeat(40)),
            files: files.clone(),
            left_out: Vec::new(),
        })
    }
}

fn project(disk: &MemoryDisk) -> Project {
    Project::discover(disk, Path::new("/w/board")).unwrap()
}

fn run(disk: &MemoryDisk, hosts: &Hosts, mode: Mode<'_>) -> Resolved {
    let cache = PackageCache {
        disk,
        dir: Path::new(CACHE),
    };
    resolve(&project(disk), disk, Some(cache), hosts, mode).unwrap()
}

const UPDATE: Mode<'static> = Mode::Update { names: &[] };

fn put(mut disk: MemoryDisk, dir: &str, files: &PackageFiles) -> MemoryDisk {
    for (path, data) in files.iter() {
        disk = disk.file(format!("{dir}/{path}"), data.to_vec());
    }
    disk
}

/// The disk after the lock and the cache were written.
fn kept(mut disk: MemoryDisk, found: &Resolved) -> MemoryDisk {
    for (hash, files) in &found.fetched {
        disk = put(disk, &format!("{CACHE}/{hash}"), files);
    }
    disk.file("/w/board/zap.lock/packages.toml", found.pins.to_toml())
}

fn link(disk: &MemoryDisk) -> Linked {
    let cache = PackageCache {
        disk,
        dir: Path::new(CACHE),
    };
    project(disk).link(disk, Some(cache)).unwrap()
}

fn problem(linked: &Linked, name: &str) -> LinkProblem {
    linked
        .links
        .dependency(&Root::Project, name)
        .cloned()
        .unwrap()
        .unwrap_err()
}

fn board(dependencies: &str) -> MemoryDisk {
    MemoryDisk::new().file("/w/board/zap.toml", format!("{LANGUAGE}{dependencies}"))
}

const RADIO: &str = "https://example.org/radio";

fn radio() -> Hosts {
    Hosts::default().with(
        RADIO,
        "tag v1",
        'a',
        &[
            ("zap.toml", ""),
            ("src/main.zap", "let one = 1\n"),
            ("gen/x.wasm", "w"),
        ],
    )
}

#[test]
fn a_pin_file_reads_back_as_it_was_written() {
    let disk = board(
        "radio = { git = \"https://example.org/radio\", tag = \"v1\" }\nshared = { path = \"../shared\" }\n",
    )
    .file("/w/shared/zap.toml", "");
    let pins = run(&disk, &radio(), UPDATE).pins;
    let text = pins.to_toml();
    assert_eq!(PackagePins::from_toml(&text).unwrap(), pins, "{text}");
    let radio = &pins.packages[RADIO];
    assert_eq!(radio.commit.as_ref().unwrap().as_str(), "a".repeat(40));
    assert_eq!(radio.modules.keys().collect::<Vec<_>>(), ["gen/x.wasm"]);
    assert!(pins.packages["../shared"].commit.is_none());
    assert_eq!(text.lines().filter(|l| l.contains("sha256")).count(), 3);
}

#[test]
fn a_name_that_leaves_vendor_is_no_pin() {
    let hash = "0".repeat(64);
    for name in ["../x", "a/b", "", "a b"] {
        let text = format!("version = 1\n[packages]\nk = {{ name = \"{name}\", sha256 = \"{hash}\" }}\n");
        assert_eq!(
            PackagePins::from_toml(&text).unwrap_err().code(),
            "deps.lock_entry"
        );
    }
    assert_eq!(
        PackagePins::from_toml("version = 2\n").unwrap_err().code(),
        "deps.lock_version"
    );
}

#[test]
fn only_locked_content_is_linked() {
    let disk = board("radio = { git = \"https://example.org/radio\", tag = \"v1\" }\n");
    assert_eq!(problem(&link(&disk), "radio"), LinkProblem::Unlocked);

    let found = run(&disk, &radio(), UPDATE);
    let locked = disk.file("/w/board/zap.lock/packages.toml", found.pins.to_toml());
    assert!(matches!(
        problem(&link(&locked), "radio"),
        LinkProblem::Missing { .. }
    ));

    let disk = kept(locked, &found);
    let linked = link(&disk);
    assert!(linked.problems().is_empty());
    let id = linked.packages.keys().next().unwrap().to_string();
    assert!(id.starts_with("radio@"), "{id}");

    // One byte, or one file more.
    let hash = found.pins.packages[RADIO].sha256;
    for file in ["src/main.zap", "src/more.zap", "build/x.zap"] {
        let bad = disk
            .clone()
            .file(format!("{CACHE}/{hash}/{file}"), "let one = 2\n");
        let linked = link(&bad);
        assert!(
            matches!(problem(&linked, "radio"), LinkProblem::Checksum { .. }),
            "{file}"
        );
        assert!(linked.packages.is_empty() && linked.dirs.is_empty());
    }

    let moved = disk.file(
        "/w/board/zap.toml",
        format!("{LANGUAGE}radio = {{ git = \"{RADIO}\", tag = \"v2\" }}\n"),
    );
    let stale = LinkProblem::Stale {
        locked: "tag v1".to_owned(),
    };
    assert_eq!(problem(&link(&moved), "radio"), stale);
}

#[test]
fn a_copy_in_vendor_is_the_same_project_as_the_original() {
    let disk = board(
        "radio = { git = \"https://example.org/radio\", tag = \"v1\" }\nshared = { path = \"../shared\" }\n",
    )
    .file(
        "/w/shared/zap.toml",
        "[dependencies]\nbase = { path = \"../base\" }\n",
    )
    .file("/w/shared/src/a.zap", "let a = 1\n")
    .file("/w/base/zap.toml", "");
    let found = run(&disk, &radio(), UPDATE);
    let original = link(&kept(disk, &found));

    // Only the project itself, on another machine.
    let mut alone = board(
        "radio = { git = \"https://example.org/radio\", tag = \"v1\" }\nshared = { path = \"../shared\" }\n",
    )
    .file("/w/board/zap.lock/packages.toml", found.pins.to_toml());
    for (key, files) in &found.contents {
        alone = put(
            alone,
            &format!("/w/board/vendor/{}", found.pins.packages[key].id()),
            files,
        );
    }
    let copy = link(&alone);
    assert!(copy.problems().is_empty(), "{:?}", copy.problems());
    assert_eq!(copy.links, original.links);
    let paths = |disk: &MemoryDisk, linked: &Linked| {
        let files = crate::project::dependency_files(disk, linked).unwrap();
        files
            .into_iter()
            .map(|(p, d)| (p.to_string(), d))
            .collect::<Vec<_>>()
    };
    let files = paths(&alone, &copy);
    assert_eq!(files.len(), 6);
    assert!(files.iter().any(|(path, _)| path.ends_with(".wasm")));
    let again = run(&alone, &Hosts::default(), UPDATE);
    assert!(!again.failures.is_empty(), "a tag is asked again");
    let fetched = run(&alone, &Hosts::default(), Mode::Fetch);
    assert!(fetched.failures.is_empty() && fetched.fetched.is_empty());
    assert_eq!(fetched.pins, found.pins);
}

#[test]
fn a_changed_project_on_disk_is_a_finding_and_still_used() {
    let disk = board("shared = { path = \"../shared\" }\n").file("/w/shared/zap.toml", "");
    assert!(link(&disk).links.changed.is_empty(), "never locked");
    let found = run(&disk, &Hosts::default(), UPDATE);
    let disk = kept(disk, &found);
    assert!(link(&disk).links.changed.is_empty());
    let disk = disk.file("/w/shared/src/a.zap", "let a = 1\n");
    let linked = link(&disk);
    assert_eq!(linked.links.changed.len(), 1);
    assert!(linked.problems().is_empty());
}

#[test]
fn one_repository_at_two_commits_is_a_conflict_that_names_both() {
    const LIB: &str = "https://example.org/lib";
    let needs = |tag: &str| format!("[dependencies]\nlib = {{ git = \"{LIB}.git\", tag = \"{tag}\" }}\n");
    let hosts = |second: char| {
        Hosts::default()
            .with(RADIO, "tag v1", 'a', &[("zap.toml", &needs("v2"))])
            .with(LIB, "tag v1", 'b', &[("zap.toml", "")])
            .with(&format!("{LIB}.git"), "tag v2", second, &[("zap.toml", "")])
    };
    let disk = board(&format!(
        "lib = {{ git = \"{LIB}\", tag = \"v1\" }}\nradio = {{ git = \"{RADIO}\", tag = \"v1\" }}\n"
    ));
    let found = run(&disk, &hosts('c'), UPDATE);
    let [failure] = &found.failures[..] else {
        panic!("{:?}", found.failures);
    };
    assert_eq!(failure.code, "deps.conflict");
    assert!(failure.message.starts_with("radio@"), "{}", failure.message);
    assert!(
        failure.message.contains("zap.toml (tag v1)"),
        "{}",
        failure.message
    );

    // Two tags of one commit are one package.
    let found = run(&disk, &hosts('b'), UPDATE);
    assert!(found.failures.is_empty(), "{:?}", found.failures);
    assert_eq!(found.pins.packages[LIB].requests.len(), 2);
    assert!(link(&kept(disk, &found)).problems().is_empty());
}

#[test]
fn a_package_does_not_reach_outside_itself() {
    let toml = "[dependencies]\nup = { path = \"../../secret\" }\nroot = { path = \"/w/secret\" }\nhost = { git = \"file:///w/secret\", tag = \"v1\" }\npart = { path = \"part\" }\n";
    let hosts = Hosts::default().with(
        RADIO,
        "tag v1",
        'a',
        &[("zap.toml", toml), ("part/zap.toml", ""), ("part/src/a.zap", "")],
    );
    let disk =
        board(&format!("radio = {{ git = \"{RADIO}\", tag = \"v1\" }}\n")).file("/w/secret/zap.toml", "");
    let found = run(&disk, &hosts, UPDATE);
    let problems: BTreeMap<String, LinkProblem> = found
        .linked
        .problems()
        .into_iter()
        .map(|(_, (name, _), problem)| (name, problem))
        .collect();
    assert_eq!(problems.len(), 3);
    assert_eq!(problems["up"], LinkProblem::Outside);
    assert_eq!(problems["root"], LinkProblem::Outside);
    assert_eq!(problems["host"], LinkProblem::Local);
    assert_eq!(hosts.asked.borrow().len(), 1);
    assert_eq!(found.linked.packages.len(), 2, "the package and its part");
}

#[test]
fn a_repository_that_gives_other_files_than_locked_is_refused() {
    let disk = board(&format!("radio = {{ git = \"{RADIO}\", tag = \"v1\" }}\n"));
    let found = run(&disk, &radio(), UPDATE);
    let disk = disk.file("/w/board/zap.lock/packages.toml", found.pins.to_toml());
    let other = Hosts::default().with(RADIO, "tag v1", 'a', &[("zap.toml", "# other\n")]);
    let found = run(&disk, &other, Mode::Fetch);
    assert_eq!(found.failures[0].code, "deps.checksum");
    assert!(found.fetched.is_empty());
}

#[test]
fn update_asks_only_what_can_have_moved() {
    let rev = "aaaaaaa";
    let text = format!(
        "radio = {{ git = \"{RADIO}\", rev = \"{rev}\" }}\nlib = {{ git = \"https://example.org/lib\", tag = \"v1\" }}\n"
    );
    let hosts = Hosts::default()
        .with(RADIO, &format!("rev {rev}"), 'a', &[("zap.toml", "")])
        .with(
            "https://example.org/lib",
            "tag v1",
            'b',
            &[("zap.toml", "# lib\n")],
        );
    let disk = board(&text);
    let found = run(&disk, &hosts, UPDATE);
    let disk = kept(disk, &found);
    hosts.asked.borrow_mut().clear();
    run(&disk, &hosts, UPDATE);
    assert_eq!(*hosts.asked.borrow(), ["https://example.org/lib tag v1"]);
    hosts.asked.borrow_mut().clear();
    let again = run(
        &disk,
        &hosts,
        Mode::Update {
            names: &["radio".to_owned()],
        },
    );
    assert!(hosts.asked.borrow().is_empty());
    assert_eq!(again.pins, found.pins);
}

#[test]
fn merging_keeps_both_branches_and_opens_what_they_disagree_on() {
    let pins = |entries: &[(&str, char)]| {
        let mut out = PackagePins::default();
        for (key, commit) in entries {
            let hosts = Hosts::default().with(RADIO, "tag v1", *commit, &[("zap.toml", &commit.to_string())]);
            let disk = board(&format!("radio = {{ git = \"{RADIO}\", tag = \"v1\" }}\n"));
            let pin = run(&disk, &hosts, UPDATE).pins.packages[RADIO].clone();
            out.packages.insert((*key).to_owned(), pin);
        }
        out
    };
    let base = pins(&[("a", 'a')]);
    let (merged, open) = PackagePins::merge(
        Some(&base),
        &pins(&[("a", 'a'), ("b", 'b')]),
        &pins(&[("a", 'c'), ("c", 'c')]),
    );
    assert!(open.is_empty());
    assert_eq!(merged, pins(&[("a", 'c'), ("b", 'b'), ("c", 'c')]));
    let (merged, open) = PackagePins::merge(Some(&base), &pins(&[("a", 'b')]), &pins(&[("a", 'c')]));
    assert_eq!((merged, open), (base, vec!["a".to_owned()]));
}

#[test]
fn a_project_is_read_without_what_is_not_its_own() {
    let disk = MemoryDisk::new()
        .file("/p/zap.toml", "")
        .file("/p/.git/HEAD", "")
        .file("/p/out/x.gbr", "")
        .file("/p/data/pins.csv", "")
        .file("/p/inner/zap.toml", "");
    let files = read_package(&disk, Path::new("/p")).unwrap();
    assert_eq!(
        files.iter().map(|(p, _)| p).collect::<Vec<_>>(),
        ["data/pins.csv", "zap.toml"]
    );
}
