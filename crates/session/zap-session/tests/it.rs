//! Every integration test of this crate in one program: linked one by one they took 25 GB per worktree. Run one file with
//! `cargo nextest run -p <crate> --test it <file>::`.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

#[path = "common/designs.rs"]
mod designs;

mod board_view;
mod buses;
mod editor_assets;
mod editor_board_cache;
mod editor_board_drags;
mod editor_board_perf;
mod editor_collisions;
mod editor_compare;
mod editor_contexts;
mod editor_currents;
mod editor_date;
mod editor_documents;
mod editor_drag_preview;
mod editor_dry_run;
mod editor_edit_perf;
mod editor_exchange;
mod editor_inspect;
mod editor_layout_tools;
mod editor_models;
mod editor_parts;
mod editor_pins;
mod editor_quote;
mod editor_rules;
mod editor_session;
mod editor_similar;
mod editor_solve;
mod editor_tokens;
mod editor_vcs;
mod editor_views_kept;
mod expanded;
mod journal;
mod modules;
mod nets_on_sheets;
mod ops;
mod ops_again;
mod ops_bodies;
mod ops_bulk;
mod ops_layout;
mod ops_module_layout;
mod ops_patched;
mod ops_read_only;
mod ops_schedit;
mod ops_statements;
mod ops_swap;
mod ops_writeback;
mod rights;
mod routing;
mod schematic;
mod schematic_scale;
mod schematic_symbols;
mod sheet_symbols;
mod std_symbols;
mod texts_on_sheets;

/// Without automatic discovery a file that nobody names here would never run.
#[test]
fn every_file_of_tests_is_part_of_a_program() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let named = include_str!("it.rs").to_owned() + &std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let mut lost = Vec::new();
    for entry in std::fs::read_dir(dir.join("tests")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let Some(stem) = name.strip_suffix(".rs") else {
            continue;
        };
        if !named.contains(&format!("mod {stem};")) && !named.contains(&format!("name = \"{stem}\"")) {
            lost.push(name);
        }
    }
    assert!(lost.is_empty(), "not in tests/it.rs: {lost:?}");
}
