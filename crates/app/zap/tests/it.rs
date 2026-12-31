//! Every integration test of this crate in one program: linked one by one they took 25 GB per worktree. Run one file with
//! `cargo nextest run -p <crate> --test it <file>::`.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

/// As in the programs: `budgets` measures the memory of the server.
#[cfg(not(any(target_family = "wasm", target_env = "msvc")))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

mod common;

mod agent_rights;
mod agree;
mod altium_import;
mod api_access;
mod api_http;
mod api_mcp;
mod api_mcp_errors;
mod api_three_ways;
mod assembly;
mod attached;
mod bodies;
mod bought;
mod budgets;
mod cad;
mod channels;
mod cli;
mod collide;
mod contexts;
mod datasheet;
mod date;

mod deps;
mod device;
mod doc;
mod drag_perf;
mod exchange;
mod exports;
mod fab;
mod facts;
mod fixture;
mod focus;
mod git_drivers;
mod hosted;
mod kicad_import;
mod library;
mod modules;
mod panels;
mod pins;
mod provenance;
mod quote;
mod ready;
mod registry;
mod release;
mod revisions;
mod server_e2e;
mod server_files;
mod server_git;
mod server_robust;
mod sheets;
mod sim;
mod spans;
mod stages;
mod stated;
mod std_footprints;
mod step;
mod step_fold;
mod swaps;
mod testing;
mod three_ways;
mod web_access;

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
