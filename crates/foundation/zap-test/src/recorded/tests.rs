use super::Recorded;
use crate::Mode;

fn scratch(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("zap-test-recorded-{}-{name}", std::process::id()))
}

#[test]
fn what_changes_is_new_or_missing_is_told() {
    let path = scratch("changes").join("in/a_dir.txt");
    let mut first = Recorded::new(&path);
    first.add("one", 1);
    first.add("one", 2);
    first.add_hash("two", "3 pads", "...");
    assert!(first.differences(Mode::Check).is_err(), "there is no file yet");
    assert_eq!(first.differences(Mode::Bless).unwrap(), Vec::<String>::new());
    assert_eq!(first.differences(Mode::Check).unwrap(), Vec::<String>::new());

    let mut later = Recorded::new(&path);
    later.add("one", 1);
    later.add("three", 3);
    later.add_hash("two", "3 pads", "....");
    let differ = later.differences(Mode::Check).unwrap();
    let names: Vec<&str> = differ.iter().filter_map(|l| l.split(": ").next()).collect();
    assert_eq!(names, ["- one #2", "- two", "+ three", "+ two"]);
    std::fs::remove_dir_all(scratch("changes")).unwrap();
}
