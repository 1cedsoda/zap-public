//! The outputs of a project that must be bit-identical on every platform (AGENTS.md "Determinism"), each as
//! bytes: the netlist, the diagnostics, the schematic and board scenes as the editor protocol sends them, the
//! DRC findings and every manufacturing file. The `golden` test lists their hashes; `tools/wasm_determinism.sh`
//! runs it natively and under wasmtime (`wasm32-wasip1`) and compares.
//!
//! Everything here is pure: the project comes in as files, the std library is the embedded one, so the
//! only thing that differs between two runs is the target the code was compiled for.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::world::{FileId, MANIFEST, MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions, Checks, Layout};
use zap_io::gerber::{FabInput, Options};
use zap_lang::project::{Manifest, ProjectWorld};
use zap_protocol::ViewKey;

/// One output: a name unique within the project (`netlist`, `fab/<file>`) and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl Output {
    fn new(name: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Output {
        Output {
            name: name.into(),
            bytes: bytes.into(),
        }
    }
}

/// Why a project gave no outputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// A file path the world rejects.
    Path(String),
    /// The root file named by the manifest is missing.
    NoRoot(String),
}

/// Every output of the project made of `files` (path relative to the project directory with `/`, bytes),
/// in a fixed order. The project is analyzed with the design checks, laid out on its fab target and
/// exported with JLCPCB's assembly files.
pub fn outputs(files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<Output>, Problem> {
    let mut builder = MemoryWorld::builder();
    for (path, bytes) in files {
        builder = builder.file(path.clone(), bytes.clone());
    }
    let base = builder.build().map_err(|e| Problem::Path(format!("{e:?}")))?;
    let world = ProjectWorld::new(base, zap_lang::project::stdlib::embedded());
    let manifest = files
        .get(MANIFEST)
        .map(|bytes| Manifest::parse(FileId(0), &String::from_utf8_lossy(bytes)).0)
        .unwrap_or_default();
    let main = zap_lang::project::discover::root_file(&manifest, None);
    let root = VPath::new(&main)
        .ok()
        .and_then(|path| world.resolve(&Root::Project, &path).ok())
        .ok_or_else(|| Problem::NoRoot(main.clone()))?;
    Ok(built(&Build::new(Arc::new(world), root, BuildOptions::default())))
}

fn built(build: &Build) -> Vec<Output> {
    let analysis = build.analysis(Checks::All);
    let mut out = vec![Output::new(
        "diagnostics",
        lines(analysis.diagnostics.iter().map(|d| format!("{d:?}"))),
    )];
    let e = &analysis.elaborated;
    if !e.elaborated {
        return out;
    }
    out.push(Output::new("netlist", e.netlist_text.to_string()));
    let footprints = &build.setup().footprints;
    for (name, view) in [
        ("scene/schematic", ViewKey::Schematic { sheet: String::new() }),
        ("scene/board", ViewKey::Board),
    ] {
        if let Some(snapshot) = zap_session::editor::views::scene_of(&view, Some(build)) {
            out.push(Output::new(name, json(&snapshot)));
        }
    }
    let Layout { board, solution, .. } = &**build.layout();
    out.push(Output::new(
        "layout/diagnostics",
        lines(solution.diagnostics.iter().map(|d| format!("{d:?}"))),
    ));
    out.push(Output::new(
        "board/svg",
        zap_scene::to_svg(&zap_scene::board::build_scene_with(&e.design, board, footprints).scene),
    ));
    if let Some(drc) = build.drc() {
        let found = lines(drc.diagnostics().iter().map(|d| format!("{d:?}")));
        out.push(Output::new("drc", found));
    }
    let name = analysis.manifest.name_or("project").to_owned();
    let input = FabInput {
        designators: build.setup().designators.as_ref(),
        ..FabInput::new(&name, &e.design, board, footprints)
    };
    let fab = zap_io::gerber::export(
        &input,
        &Options {
            assembler: Some(zap_io::gerber::Assembler::Jlcpcb),
            ..Options::default()
        },
    );
    out.push(Output::new(
        "fab/diagnostics",
        lines(fab.diagnostics.iter().map(|d| format!("{d:?}"))),
    ));
    for file in &fab.files {
        out.push(Output::new(format!("fab/{}", file.name), file.bytes.clone()));
    }
    if let Ok(zip) = fab.zip() {
        out.push(Output::new("fab.zip", zip));
    }
    out
}

fn json(value: &impl serde::Serialize) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

fn lines(items: impl Iterator<Item = String>) -> String {
    items.map(|line| line + "\n").collect()
}

/// `name hash:<fnv1a64> len:<bytes>` per output, the format `tools/wasm_determinism.sh` compares.
pub fn hash_lines(project: &str, outputs: &[Output]) -> String {
    outputs
        .iter()
        .map(|o| {
            format!(
                "{project}/{} hash:{:016x} len:{}\n",
                o.name,
                zap_base::num::hash::fnv1a64(&o.bytes),
                o.bytes.len()
            )
        })
        .collect()
}
