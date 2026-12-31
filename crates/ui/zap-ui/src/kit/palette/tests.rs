use super::filter::{Command, filter_commands};

fn commands() -> Vec<Command> {
    [
        "File: Open Project",
        "View: Zoom In",
        "View: Zoom Out",
        "View: Zoom to Fit",
        "Board: Route Net",
        "Schematic: Add Resistor",
        "Toggle Dark Mode",
    ]
    .iter()
    .enumerate()
    .map(|(i, t)| Command::new(format!("c{i}"), *t))
    .collect()
}

fn titles(query: &str) -> Vec<String> {
    let cmds = commands();
    filter_commands(&cmds, query)
        .iter()
        .map(|m| cmds[m.index].title.to_string())
        .collect()
}

#[test]
fn empty_query_lists_everything_in_order() {
    assert_eq!(titles("").len(), 7);
    assert_eq!(titles("  ")[0], "File: Open Project");
}

#[test]
fn subsequence_case_insensitive() {
    assert_eq!(
        titles("zoom"),
        vec!["View: Zoom In", "View: Zoom Out", "View: Zoom to Fit"]
    );
    assert_eq!(titles("ZOOMOUT"), vec!["View: Zoom Out"]);
    assert!(titles("xyz").is_empty());
}

#[test]
fn word_starts_rank_first() {
    assert_eq!(titles("zf")[0], "View: Zoom to Fit");
    assert_eq!(titles("dm")[0], "Toggle Dark Mode");
    assert_eq!(titles("rn")[0], "Board: Route Net");
}

#[test]
fn positions_mark_the_matched_characters() {
    let cmds = commands();
    let m = &filter_commands(&cmds, "zf")[0];
    let title: Vec<char> = cmds[m.index].title.chars().collect();
    let marked: String = m.positions.iter().map(|&p| title[p]).collect();
    assert_eq!(marked, "ZF");
    assert_eq!(m.positions, vec![6, 14]);
}

#[test]
fn spaces_in_the_query_are_ignored() {
    assert_eq!(titles("zoom in"), titles("zoomin"));
    assert_eq!(titles("zoom in")[0], "View: Zoom In");
}
