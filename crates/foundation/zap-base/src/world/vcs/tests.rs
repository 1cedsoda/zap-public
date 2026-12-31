use std::collections::BTreeMap;

use super::*;

/// One commit in memory.
struct OneCommit(BTreeMap<&'static str, &'static str>);

impl Vcs for OneCommit {
    fn root(&self) -> &Path {
        Path::new("/repo")
    }

    fn head(&self) -> Result<Head, VcsError> {
        Ok(Head::default())
    }

    fn commit(&self, revision: &str) -> Result<Commit, VcsError> {
        Err(VcsError::unknown_revision(revision.to_owned()))
    }

    fn history(&self, _: &str, _: &VPath, _: usize) -> Result<Vec<Commit>, VcsError> {
        Ok(Vec::new())
    }
    fn status(&self, _: &VPath) -> Result<Vec<FileStatus>, VcsError> {
        Ok(Vec::new())
    }

    fn conflicts(&self, _: &VPath) -> Result<Vec<ConflictedFile>, VcsError> {
        Ok(Vec::new())
    }

    fn list(&self, _: &CommitId, dir: &VPath) -> Result<Vec<(String, EntryKind)>, VcsError> {
        let mut out = BTreeMap::new();
        for path in self.0.keys() {
            let path = VPath::new(path).unwrap();
            if !path.starts_with(dir) {
                continue;
            }
            let rest: Vec<&str> = path.components().skip(dir.components().count()).collect();
            let kind = if rest.len() > 1 {
                EntryKind::Directory
            } else {
                EntryKind::File
            };
            out.insert(rest[0].to_owned(), kind);
        }
        if out.is_empty() {
            return Err(VcsError::not_found(dir.to_string()));
        }
        Ok(out.into_iter().collect())
    }

    fn read(&self, _: &CommitId, path: &VPath) -> Result<Vec<u8>, VcsError> {
        let text = self.0.get(path.as_str());
        text.map(|t| t.as_bytes().to_vec())
            .ok_or_else(|| VcsError::not_found(path.to_string()))
    }

    fn stage(&self, _: &[VPath]) -> Result<(), VcsError> {
        Ok(())
    }
}

#[test]
fn a_commit_reads_like_a_directory() {
    let vcs = OneCommit(BTreeMap::from([
        ("board/zap.toml", "[package]"),
        ("board/src/main.zap", "module Main() {}"),
        ("shared/zap.toml", ""),
    ]));
    let disk = CommitDisk::new(&vcs, CommitId::new("abc"));
    assert_eq!(disk.kind(Path::new("/repo")), Some(EntryKind::Directory));
    assert_eq!(disk.kind(Path::new("/repo/.git")), Some(EntryKind::Directory));
    assert_eq!(
        disk.kind(Path::new("/repo/board/zap.toml")),
        Some(EntryKind::File)
    );
    assert_eq!(disk.kind(Path::new("/repo/board/gone")), None);
    assert_eq!(disk.kind(Path::new("/elsewhere")), None);
    assert_eq!(
        disk.canonical(Path::new("/repo/board/../shared")).unwrap(),
        Path::new("/repo/shared")
    );
    assert_eq!(
        disk.list(Path::new("/repo/board")).unwrap(),
        vec![
            ("src".to_owned(), EntryKind::Directory),
            ("zap.toml".to_owned(), EntryKind::File)
        ]
    );
    let read = |path: &str| disk.read(Path::new(path));
    assert_eq!(read("/repo/board/src/main.zap").unwrap(), b"module Main() {}");
    let gone = read("/repo/board/src/other.zap").unwrap_err();
    assert!(
        matches!(gone.kind(), crate::world::WorldErrorKind::NotFound { .. }),
        "{gone:?}"
    );
}
