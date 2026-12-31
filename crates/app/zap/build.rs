//! With the feature `embed-web`: copies the web client (`trunk build --release` in crates/app/zap-web) from its
//! `dist/` into OUT_DIR and writes the table `zap::api::web` includes. Without the feature nothing is read, so
//! an ordinary build needs neither trunk nor the WebAssembly target.
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// Relative to the package, so a build cache cloned into another worktree does not point back here.
const DIST: &str = "../zap-web/dist";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_EMBED_WEB").is_none() {
        return;
    }
    println!("cargo::rerun-if-changed={DIST}");
    if !Path::new(DIST).join("index.html").is_file() {
        println!(
            "cargo::error=the feature `embed-web` needs the built web client: run `trunk build --release` in \
             crates/app/zap-web first (crates/app/zap-web/dist/index.html is missing)"
        );
        return;
    }
    if let Err(error) = embed() {
        println!("cargo::error=embedding crates/app/zap-web/dist failed: {error}");
    }
}

fn embed() -> Result<(), Box<dyn Error>> {
    let out = std::env::var("OUT_DIR")?;
    let copies = Path::new(&out).join("web");
    if copies.exists() {
        fs::remove_dir_all(&copies)?;
    }
    fs::create_dir_all(&copies)?;
    let mut names = Vec::new();
    for entry in fs::read_dir(DIST)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| format!("{} is not UTF-8", name.display()))?;
        // trunk's lock and staging directory.
        if name.starts_with('.') {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Err(format!("{name} is not a file; the web client is a flat directory").into());
        }
        fs::copy(entry.path(), copies.join(&name))?;
        names.push(name);
    }
    names.sort();
    let mut table = String::from("static EMBEDDED: &[(&str, &[u8])] = &[\n");
    for name in &names {
        let path = format!("/web/{name}");
        writeln!(
            table,
            "    ({name:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), {path:?}))),"
        )?;
    }
    table.push_str("];\n");
    fs::write(Path::new(&out).join("web_client.rs"), table)?;
    Ok(())
}
