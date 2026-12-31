//! `zap new`: a project with a manifest and a root design to start from.

use std::fs;
use std::io::Write;

use crate::cli::Env;
use crate::cli::args::NewArgs;
use crate::cli::commands::write_file;
use crate::cli::error::CliError;
use crate::cli::report::write_all;

/// The root design of a new project: a voltage divider from the standard library.
pub const MAIN: &str = "\
// To start from: a voltage divider with half of the supply voltage at `half`. Delete what you do not need.
use std::units::*
use std::electrical::Net
use std::iface::Power
use std::package::*
use std::passive::Resistor

board Main() {
  port supply: Power { voltage: 5V ± 5% }
  port half: Net

  let r_top = Resistor(value: 10kΩ ± 1%, package: Chip(I0603)) { a: supply.vcc, b: half }
  let r_bottom = Resistor(value: 10kΩ ± 1%, package: Chip(I0603)) { a: half, b: supply.gnd }
}
";

/// Its layout.
pub const LAYOUT: &str = "\
// `zap solve` puts the parts and draws the copper; a `place` says where a part goes.
route(all)
";

/// What an agent that never saw a Zap project reads first. `CLAUDE.md` leads there, for the one agent that looks for that.
pub const GUIDE: &str = include_str!("new/AGENTS.md");
/// The manifest of a new project named `name`.
pub fn manifest(name: &str) -> String {
    format!("[package]\nname = \"{name}\"\n\n[style]\nspelling = \"keep\"\n")
}

/// Creates the directory `name` in the working directory with `zap.toml`, `src/main.zap`, its layout, the guide for agents and a
/// `.gitignore` for the build output and the editor's local state.
pub fn new(args: &NewArgs, env: &Env, err: &mut dyn Write) -> Result<u8, CliError> {
    let name = args.name.as_str();
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(CliError::name(name.to_owned()));
    }
    let dir = env.cwd.join(name);
    if dir.exists() {
        return Err(CliError::exists(dir.display().to_string()));
    }
    fs::create_dir_all(&dir).map_err(|e| CliError::at(&dir, e))?;
    write_file(&dir.join(zap_base::world::MANIFEST), &manifest(name))?;
    write_file(&dir.join("src").join("main.zap"), MAIN)?;
    write_file(&dir.join("src").join("main.pcb.zap"), LAYOUT)?;
    write_file(&dir.join("AGENTS.md"), GUIDE)?;
    write_file(&dir.join("CLAUDE.md"), "@AGENTS.md\n")?;
    write_file(&dir.join(".gitignore"), "/out\n/.zap\n")?;
    write_all(err, &format!("created project `{name}` in {}\n", dir.display()))?;
    Ok(0)
}
