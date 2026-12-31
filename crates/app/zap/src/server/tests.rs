use std::path::{Path, PathBuf};

use super::*;

fn sensor_node() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node")
}

#[test]
fn load_dir_reads_the_sources_the_manifest_and_the_supply_data() {
    let files = load_dir(&sensor_node()).unwrap();
    let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "src/bench.mech.zap",
            "src/bench.zap",
            "src/contexts.zap",
            "src/led_bar.pcb.zap",
            "src/led_bar.zap",
            "src/main.pcb.zap",
            "src/main.sch.zap",
            "src/main.zap",
            "supply/jlcpcb/2026-12-16.json",
            "supply/jlcpcb_private/account-main/2026-12-18.json",
            "supply/shelf/lab-berlin/2026-12-18.json",
            "zap.lock/arrange/Fixture.toml",
            "zap.lock/arrange/LedBar.toml",
            "zap.lock/arrange/Main.toml",
            "zap.lock/arrange/NodeOnFixture.toml",
            "zap.lock/designators/Fixture.print.toml",
            "zap.lock/designators/Main.print.toml",
            "zap.lock/parts.toml",
            "zap.lock/place/Main.toml",
            "zap.lock/quote/Main.toml",
            "zap.lock/route/Fixture.toml",
            "zap.lock/route/Main.toml",
            "zap.lock/select/Main.toml",
            "zap.toml"
        ]
    );
}

#[test]
fn watched_paths_map_to_project_files() {
    let root = Path::new("/p");
    let changes = watch::changes(
        root,
        &[
            PathBuf::from("/p/out/board.zap"),
            PathBuf::from("/p/.git/x.zap"),
            PathBuf::from("/q/main.zap"),
            PathBuf::from("/p/README.md"),
            PathBuf::from("/p/src/gone.zap"),
        ],
    );
    // Only the source survives; it does not exist, so it is reported as removed.
    assert_eq!(
        changes,
        vec![zap_session::editor::DiskChange {
            path: "src/gone.zap".to_owned(),
            text: None,
        }]
    );
}

#[test]
fn documents_are_listed_with_exports_but_without_sources_and_tool_directories() {
    let dir = std::env::temp_dir().join(format!("zap-exports-{}", std::process::id()));
    let files = [
        "zap.toml",
        "src/main.zap",
        "zap.lock/select/Main.toml",
        "supply/jlcpcb/2026-12-16.json",
        "out/fab/p-F_Cu.gbr",
        ".zap/journal/a",
    ];
    for path in files.map(|p| dir.join(p)) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let paths: Vec<String> = documents::list(&dir).into_iter().map(|d| d.path).collect();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        paths,
        [
            "out/fab/p-F_Cu.gbr",
            "supply/jlcpcb/2026-12-16.json",
            "zap.lock/select/Main.toml"
        ]
    );
}

#[test]
fn a_server_is_announced_once_it_writes_the_lock() {
    let dir = std::env::temp_dir().join(format!("zap-publish-{}", std::process::id()));
    fs::create_dir_all(dir.join(".zap")).unwrap();
    // A command that writes the lock right now, with a file of its own as in another process.
    let command = fs::File::create(dir.join(".zap/lock")).unwrap();
    command.lock().unwrap();
    let server = std::thread::spawn({
        let dir = dir.clone();
        move || publish(&dir, ([127, 0, 0, 1], 1).into(), None).unwrap()
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(info(&dir).is_none());
    drop(command);
    let published = server.join().unwrap();
    assert!(info(&dir).is_some());
    assert!(published._owner.is_some());
    drop(published);
    assert!(info(&dir).is_none());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_document_that_is_no_text_says_why() {
    let dir = std::env::temp_dir().join(format!("zap-documents-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.png"), [0x89, b'P', 0xff, 0xfe]).unwrap();
    fs::write(dir.join("a.txt"), "hello").unwrap();
    let read = |p: &str| documents::read(&dir, p);
    assert_eq!(read("a.txt").as_deref(), Ok("hello"));
    assert_eq!(read("a.png"), Err("it is not a text file".to_owned()));
    assert!(read("gone.txt").is_err());
    let changes = watch::documents(
        &dir,
        &[dir.join("a.txt"), dir.join("gone.txt"), dir.join("x.zap")],
    );
    let seen: Vec<(&str, Option<u64>)> = changes.iter().map(|c| (c.path.as_str(), c.bytes)).collect();
    assert_eq!(seen, vec![("a.txt", Some(5)), ("gone.txt", None)]);
    fs::remove_dir_all(&dir).unwrap();
}
