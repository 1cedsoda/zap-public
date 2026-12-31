use super::*;

fn map(entries: &[(&str, &str, &str)]) -> BTreeMap<Node, String> {
    entries
        .iter()
        .map(|(r, p, n)| ((r.to_string(), p.to_string()), n.to_string()))
        .collect()
}

#[test]
fn equal_partitions_with_other_names_agree() {
    let a = map(&[("R1", "1", "a"), ("R2", "1", "a"), ("R1", "2", "b")]);
    let b = map(&[("R1", "1", "X"), ("R2", "1", "X"), ("R1", "2", "Y")]);
    assert!(compare(&a, &b).is_empty());
}

#[test]
fn split_and_merged_nets_are_found() {
    let a = map(&[
        ("R1", "1", "a"),
        ("R2", "1", "a"),
        ("R3", "1", "a"),
        ("R1", "2", "b"),
    ]);
    let b = map(&[
        ("R1", "1", "X"),
        ("R2", "1", "X"),
        ("R3", "1", "Y"),
        ("R1", "2", "Y"),
    ]);
    let bad = compare(&a, &b);
    assert!(bad.contains(&("R3".to_owned(), "1".to_owned())));
    assert!(!bad.contains(&("R1".to_owned(), "1".to_owned())));
}

#[test]
fn reads_netlist_files() {
    let text = r#"(export (version "E") (nets (net (code "1") (name "GND") (node (ref "R1") (pin "2")) (node (ref "C1") (pin "1")))))"#;
    let nets = parse(text).unwrap();
    assert_eq!(nets[&("C1".to_owned(), "1".to_owned())], "GND");
    assert_eq!(nets.len(), 2);
}
