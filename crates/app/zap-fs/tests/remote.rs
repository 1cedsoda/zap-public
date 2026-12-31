// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The limits of a fetch, against a repository made by `git`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use zap_base::world::{GitRequest, GitUrl, MAX_FILE_BYTES, Remotes};
use zap_fs::{GitRemotes, keep_package};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// A repository with `data.bin` at the tag `v1`, and a scratch directory.
fn repository(name: &str, data: &[u8]) -> (GitUrl, PathBuf) {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("remote").join(name);
    let _ = fs::remove_dir_all(&base);
    let dir = base.join("repository");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("data.bin"), data).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "x"]);
    git(&dir, &["tag", "v1"]);
    let url = GitUrl::parse(&format!("file://{}", dir.canonicalize().unwrap().display())).unwrap();
    (url, base.join("scratch"))
}

fn v1() -> GitRequest {
    GitRequest::tag("v1").unwrap()
}

/// Bytes no compression makes smaller.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_u32;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()[0]
    };
    (0..len).map(next).collect()
}

#[test]
fn a_repository_beyond_the_limit_is_refused_and_leaves_nothing() {
    let (url, scratch) = repository("limit", &noise(300_000));
    let remotes = GitRemotes::new(&scratch).with_limit(100_000);
    let error = remotes.fetch(&url, &v1(), None).unwrap_err();
    assert_eq!(error.code(), "deps.download_too_large");
    assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);

    let found = GitRemotes::new(&scratch).fetch(&url, &v1(), None).unwrap();
    assert_eq!(found.files.len(), 1);
    let dir = keep_package(&scratch, &found.files).unwrap();
    assert_eq!(fs::read(dir.join("data.bin")).unwrap().len(), 300_000);
    assert_eq!(fs::read_dir(&scratch).unwrap().count(), 1);
}

#[test]
fn a_file_that_is_small_only_in_the_pack_is_refused() {
    let zeros = vec![0; usize::try_from(MAX_FILE_BYTES).unwrap() + 1];
    let (url, scratch) = repository("bomb", &zeros);
    let error = GitRemotes::new(&scratch).fetch(&url, &v1(), None).unwrap_err();
    assert_eq!(error.code(), "deps.package");
    assert!(
        std::error::Error::source(&error)
            .unwrap()
            .to_string()
            .contains("larger")
    );
}
