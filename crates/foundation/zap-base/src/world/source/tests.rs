use super::*;
use crate::world::{Root, VPath};

fn rooted(text: &str) -> RootedPath {
    RootedPath::project(VPath::new(text).unwrap())
}

#[test]
fn table_from_paths_is_sorted_and_order_independent() {
    let forward = FileTable::from_paths(["src/b.zap", "a.zap", "src/a.zap"].map(rooted)).unwrap();
    let backward = FileTable::from_paths(["src/a.zap", "src/b.zap", "a.zap", "a.zap"].map(rooted)).unwrap();
    assert_eq!(forward, backward);
    assert_eq!(forward.len(), 3);
    assert_eq!(forward.get(&rooted("a.zap")), Some(FileId(0)));
    assert_eq!(forward.get(&rooted("src/a.zap")), Some(FileId(1)));
    assert_eq!(forward.get(&rooted("src/b.zap")), Some(FileId(2)));
    assert_eq!(forward.path(FileId(1)), Some(&rooted("src/a.zap")));
    assert_eq!(forward.path(FileId(3)), None);
}

#[test]
fn interning_keeps_existing_ids() {
    let mut table = FileTable::from_paths(["b.zap", "c.zap"].map(rooted)).unwrap();
    assert_eq!(table.intern(rooted("a.zap")).unwrap(), FileId(2));
    assert_eq!(table.intern(rooted("b.zap")).unwrap(), FileId(0));
    assert_eq!(table.intern(rooted("a.zap")).unwrap(), FileId(2));
    let in_order: Vec<FileId> = table.iter().map(|(_, id)| id).collect();
    assert_eq!(in_order, [FileId(2), FileId(0), FileId(1)]);
    assert!(matches!(
        table.path(FileId(0)),
        Some(RootedPath {
            root: Root::Project,
            ..
        })
    ));
}

#[test]
fn cache_decodes_once_and_reports_invalid_utf8() {
    let mut cache = SourceCache::new();
    cache.insert(Bytes::new(FileId(0), b"let a = 1".to_vec()));
    cache.insert(Bytes::new(FileId(1), vec![b'o', b'k', 0xff]));
    let source = cache.source(FileId(0), || "a.zap".to_owned()).unwrap().unwrap();
    assert_eq!(source.text(), "let a = 1");
    assert_eq!(source.hash(), cache.bytes(FileId(0)).unwrap().hash());
    let error = cache
        .source(FileId(1), || "b.zap".to_owned())
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), "world.not_utf8");
    assert!(matches!(
        error.kind(),
        crate::world::WorldErrorKind::NotUtf8 { valid_up_to: 2, .. }
    ));
    assert!(cache.source(FileId(2), String::new).is_none());
    cache.invalidate(FileId(0));
    assert!(cache.bytes(FileId(0)).is_none());
}
