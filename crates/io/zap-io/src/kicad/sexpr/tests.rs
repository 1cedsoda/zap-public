use super::*;

#[test]
fn parses_atoms_strings_and_lists() {
    let tree = parse("(pad \"1\" smd (at 1.27 -0.5 90) (layers \"F.Cu\" \"F.Mask\"))").unwrap();
    assert_eq!(tree.head(), Some("pad"));
    assert_eq!(tree.arg(0), Some("1"));
    assert_eq!(tree.point("at"), Some((Nm(1_270_000), Nm(-500_000))));
    assert_eq!(tree.child("at").and_then(|a| a.angle(2)), Some(Angle(90_000_000)));
    assert_eq!(tree.value("layers"), Some("F.Cu"));
}

#[test]
fn escapes_round_trip() {
    let tree = parse(r#"(property "Value" "a \"b\" \\ c\nd")"#).unwrap();
    assert_eq!(tree.arg(1), Some("a \"b\" \\ c\nd"));
    assert_eq!(parse(&tree.write()).unwrap(), tree);
}

#[test]
fn flags_old_and_new_spelling() {
    assert!(parse("(pin input line hide (at 0 0 0))").unwrap().flag("hide"));
    assert!(parse("(pin input line (hide yes))").unwrap().flag("hide"));
    assert!(!parse("(pin input line (hide no))").unwrap().flag("hide"));
    assert!(parse("(symbol \"x\" (power))").unwrap().flag("power"));
}

#[test]
fn rejects_unbalanced_input() {
    assert!(parse("(a (b)").is_err());
    assert!(parse("(a) b").is_err());
    assert!(parse("\"open").is_err());
}

#[test]
fn written_trees_read_back_equal() {
    let text = "(kicad_pcb (version 20240108) (footprint \"R\" (at 1 2) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\"))) (gr_poly (pts (xy 0 0) (xy 1 0) (xy 1 1) (xy 0 1) (xy 0 2) (xy 3 4))))";
    let tree = parse(text).unwrap();
    let written = tree.write();
    assert_eq!(parse(&written).unwrap(), tree);
    assert!(written.contains("\n\t(footprint"));
}
