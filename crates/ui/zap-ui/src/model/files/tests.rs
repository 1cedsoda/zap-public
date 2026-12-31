use super::*;
use zap_protocol::FileState;

const ROOT: &str = "src/main.zap";

/// A project with these files opened and those only listed.
fn project(opened: &[(&str, &str)], listed: &[&str]) -> Replica {
    let mut replica = Replica::default();
    for (path, text) in opened {
        replica.files.insert(
            (*path).to_owned(),
            FileState {
                path: (*path).to_owned(),
                text: (*text).to_owned(),
            },
        );
    }
    for path in listed {
        replica.documents.insert((*path).to_owned(), 1);
    }
    replica
}

#[test]
fn tab_ids_round_trip_for_every_renderer() {
    for renderer in Renderer::ALL {
        let id = tab_id("a/b:c.toml", renderer);
        assert_eq!(from_tab_id(&id), Some(("a/b:c.toml", renderer)), "{id}");
    }
    for other in ["view:board", "findings", "as:word:a.csv", "as:tree"] {
        assert_eq!(from_tab_id(other), None, "{other}");
    }
}

#[test]
fn every_kind_opens_in_its_renderer_and_others_as_text() {
    let replica = project(&[], &[]);
    let opens = |path: &str| preferred(&replica, ROOT, path);
    assert_eq!(opens("zap.toml"), Renderer::Form);
    assert_eq!(opens("zap.lock/parts.toml"), Renderer::Lock);
    assert_eq!(opens("supply/2026-12-16.json"), Renderer::Offers);
    assert_eq!(opens("parts.csv"), Renderer::Table);
    assert_eq!(opens("out/fab/board-F_Cu.gbr"), Renderer::Gerber);
    assert_eq!(opens("out/fab/board.drl"), Renderer::Gerber);
    assert_eq!(opens("ci.yaml"), Renderer::Tree);
    assert_eq!(opens("docs/review.typ"), Renderer::Document);
    assert_eq!(opens(ROOT), Renderer::Schematic);
    for text in ["README.md", "src/other.zap", "notes"] {
        assert_eq!(opens(text), Renderer::Code, "{text}");
    }
}

#[test]
fn only_the_root_module_s_views_have_a_canvas() {
    let replica = project(&[], &[]);
    let of = |path: &str| renderers(&replica, ROOT, path);
    assert_eq!(of("src/main.sch.zap"), [Renderer::Schematic, Renderer::Code]);
    assert_eq!(
        of("src/main.pcb.zap"),
        [Renderer::Board, Renderer::Board3d, Renderer::Code]
    );
    assert_eq!(of("src/psu.pcb.zap"), [Renderer::Code]);
}

#[test]
fn the_manifest_states_what_a_click_opens() {
    let open = |manifest: &str, path: &str| preferred(&project(&[("zap.toml", manifest)], &[]), ROOT, path);
    assert_eq!(open("[editor]\nopen = \"code\"\n", "a.csv"), Renderer::Code);
    let kinds = "[editor.open]\nzap = \"board\"\ntoml = \"code\"\ndefault = \"code\"\ncsv = \"preview\"\n";
    assert_eq!(open(kinds, ROOT), Renderer::Board);
    assert_eq!(open(kinds, "zap.toml"), Renderer::Code);
    assert_eq!(open(kinds, "a.csv"), Renderer::Table);
    assert_eq!(open(kinds, "a.yaml"), Renderer::Code);
    // Neither a wrong value nor a broken manifest keeps a file from opening.
    assert_eq!(
        open("[editor.open]\ncsv = \"gerber\"\n", "a.csv"),
        Renderer::Table
    );
    assert_eq!(open("[editor", "a.csv"), Renderer::Table);
}

#[test]
fn a_schema_is_named_by_the_file_or_lies_beside_it() {
    let source =
        |path: &str, text: &str, listed: &[&str]| schema_of(&project(&[(path, text)], listed), ROOT, path);
    let file = |path: &str| Some(SchemaSource::File(path.to_owned()));
    assert_eq!(source("zap.toml", "", &[]), Some(SchemaSource::Manifest));
    assert_eq!(
        source("c/a.json", "{}", &["c/a.schema.json"]),
        file("c/a.schema.json")
    );
    assert_eq!(source("c/a.json", "{}", &["a.schema.json"]), None);
    let named = "{\"$schema\": \"../s/b.json\"}";
    assert_eq!(
        source("c/a.json", named, &["s/b.json", "c/a.schema.json"]),
        file("s/b.json")
    );
    // One that is not there leaves the sibling.
    assert_eq!(
        source("c/a.json", named, &["c/a.schema.json"]),
        file("c/a.schema.json")
    );
    let comment = "# settings\n#:schema ./s.json\nx = 1\n";
    assert_eq!(source("c/a.toml", comment, &["c/s.json"]), file("c/s.json"));
    for outside in ["https://example.com/s.json", "/etc/s.json", "../../s.json"] {
        let text = format!("{{\"$schema\": \"{outside}\"}}");
        assert_eq!(source("c/a.json", &text, &["s.json"]), None, "{outside}");
    }
    let replica = project(&[("a.json", "{}")], &["a.schema.json"]);
    assert_eq!(
        renderers(&replica, ROOT, "a.json"),
        [Renderer::Form, Renderer::Tree, Renderer::Code]
    );
}

#[test]
fn data_becomes_a_tree_whose_ids_are_paths() {
    let data = read(Format::Json, "{\"a\": {\"b\": [1, \"x\"]}, \"c\": true}").unwrap();
    let roots = data_tree(&data);
    let labels: Vec<&str> = roots.iter().map(|n| n.label.as_ref()).collect();
    assert_eq!(labels, ["a", "c"]);
    assert_eq!(roots[0].detail.as_deref(), Some("1 key"));
    let list = &roots[0].children[0];
    assert_eq!(list.detail.as_deref(), Some("2 items"));
    assert_eq!(list.children[1].label.as_ref(), "[1]");
    let mut ids = std::collections::BTreeSet::new();
    let mut open: Vec<&TreeNode> = roots.iter().collect();
    while let Some(node) = open.pop() {
        assert!(ids.insert(node.id.clone()), "{} twice", node.id);
        open.extend(&node.children);
    }
    assert_eq!(ids.len(), 5);
}

#[test]
fn a_csv_file_is_a_table_as_wide_as_its_longest_row() {
    let grid = csv_grid("part,count\nR1,10\n\"C, 1\",9,extra\n");
    assert_eq!(grid.columns.len(), 3);
    assert_eq!(grid.columns[0].title.shown(), "part");
    assert_eq!(grid.rows[1][0], Cell::text("C, 1"));
    assert_eq!(grid.rows[0][1], Cell::number("10", 10.0));
    assert_eq!(grid.rows[0][2], Cell::text(""));
    assert!(csv_grid("").rows.is_empty());
}
