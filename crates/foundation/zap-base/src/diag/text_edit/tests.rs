use super::TextEdit;

fn edit(start: u32, end: u32, insert: &str) -> TextEdit {
    TextEdit {
        start,
        end,
        insert: insert.to_owned(),
    }
}

#[test]
fn replaces_inserts_and_deletes() {
    assert_eq!(edit(1, 2, "XY").apply("abc").as_deref(), Some("aXYc"));
    assert_eq!(edit(0, 0, ">").apply("abc").as_deref(), Some(">abc"));
    assert_eq!(edit(3, 3, "<").apply("abc").as_deref(), Some("abc<"));
    assert_eq!(edit(0, 3, "").apply("abc").as_deref(), Some(""));
    assert_eq!(edit(0, 0, "").apply("").as_deref(), Some(""));
}

#[test]
fn refuses_ranges_that_do_not_fit() {
    assert_eq!(edit(2, 1, "x").apply("abc"), None);
    assert_eq!(edit(4, 4, "x").apply("abc"), None);
    assert_eq!(edit(0, 4, "x").apply("abc"), None);
    // `Ω` is two bytes: offset 1 is inside it.
    assert_eq!(edit(1, 1, "x").apply("Ωb"), None);
    assert_eq!(edit(0, 1, "x").apply("Ωb"), None);
    assert_eq!(edit(2, 2, "x").apply("Ωb").as_deref(), Some("Ωxb"));
}
