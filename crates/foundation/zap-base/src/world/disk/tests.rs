use std::path::{Path, PathBuf};

use super::{Disk, EntryKind, MemoryDisk};

#[test]
fn directories_exist_by_their_files() {
    let disk = MemoryDisk::new()
        .file("/repo/board/zap.toml", "a")
        .file("/repo/board/src/main.zap", "b")
        .file("/repo/shared/zap.toml", "c");
    assert_eq!(
        disk.kind(Path::new("/repo/board/src")),
        Some(EntryKind::Directory)
    );
    assert_eq!(
        disk.kind(Path::new("/repo/board/zap.toml")),
        Some(EntryKind::File)
    );
    assert_eq!(disk.kind(Path::new("/repo/boa")), None);
    assert_eq!(
        disk.canonical(Path::new("/repo/board/../shared/.")).unwrap(),
        PathBuf::from("/repo/shared")
    );
    assert_eq!(
        disk.canonical(Path::new("/repo/none")).unwrap_err().code(),
        "world.not_found"
    );
    assert_eq!(
        disk.list(Path::new("/repo/board")).unwrap(),
        [
            ("src".to_owned(), EntryKind::Directory),
            ("zap.toml".to_owned(), EntryKind::File)
        ]
    );
    assert_eq!(
        disk.read(Path::new("/repo/board/../shared/zap.toml")).unwrap(),
        b"c"
    );
}
