use super::*;

#[test]
fn a_directory_stays_in_the_repository() {
    for dir in ["", "examples/sensor-node", "a b/c.d"] {
        assert!(is_directory(dir), "{dir}");
    }
    for dir in [
        "/etc",
        "../x",
        "a/../../x",
        "a/./b/..",
        "-x",
        ".git",
        "a/.zap",
        "a\nb",
        "$(id)",
        "a'b",
    ] {
        assert!(!is_directory(dir), "{dir}");
    }
}

#[test]
fn an_intent_stays_one_line() {
    assert_eq!(
        shortened("fix\nCo-authored-by: Eve <eve@example.com>", 200),
        "fix Co-authored-by: Eve <eve@example.com>"
    );
    assert_eq!(shortened("äöü", 2), "äö");
}
