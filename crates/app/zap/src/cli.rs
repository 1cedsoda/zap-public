//! The `zap` command line. Native only.
//!
//! Commands: `zap check` (parse, type check, elaborate, lint), `zap build` (check, then write the netlist
//! as reference text or as a KiCad `.net`), `zap fmt` (canonical formatting in place, `--check`,
//! `--spelling`), `zap lint` (`--fix`), `zap new` (scaffold a project), `zap parts` (the part
//! an instance is or the family parts that satisfy it), `zap supply fetch` (distributor offers into `supply/<date>.json`), `zap lock` (pin each part in `zap.lock`; `zap check` reports `lock.stale` and `lock.violated`), `zap supply price` (the lock priced for N boards), `zap view` (the board or the schematic as SVG,
//! `--board`/`--schematic`, `--svg FILE`), `zap export` (manufacturing data, `--fab [DIR]`; `zap_io::gerber`),
//! `zap doc` (a document about the design as PDF, from a Typst template; `zap::doc`),
//! `zap solve` (placement and routing with least change into `zap.lock/<solver>/<subject>.toml`),
//! `zap quote` (what the boards of a context cost at its providers, as ranges, into `zap.lock/quote`),
//! `zap deps` (the packages of `[dependencies]`: `update` pins them in `zap.lock/packages.toml`, `fetch` gets what is
//! pinned, `vendor` copies it into the project),
//! `zap import kicad` (a KiCad project, board, symbol library or footprints as a Zap project; `zap_io::kicad`),
//! `zap simulate` (one simulation request as JSON; `zap::sim`), `zap model` (a STEP file as a part body;
//! `zap::cad`), `zap edit` (the editor server on a project, `--listen ADDR`; `zap::server`), `zap init` (registers
//! zap as Git's diff and merge driver in the project's repository), `zap diff` and `zap merge` (those drivers, and
//! the same on given files).
//!
//! A project is the directory of the nearest `zap.toml` above the given path; its root file is
//! `[package] main` (`src/main.zap` by default). The standard library comes from `[std] path`, else from the
//! directory in `ZAP_STD`, else from the copy compiled in, and is mounted at `std/` of the project. The
//! project rules, the analysis and the diagnostic JSON ([`zap_base::diag::Report`]) are `zap_lang::project`'s and
//! `zap_base::diag`'s, shared with the language server; this crate parses arguments, walks the disk and writes.
//!
//! Everything runs through [`run`] with explicit streams and environment, so commands are tested in
//! process. Exit codes: 0 success, 1 the design has errors (or warnings with `--deny-warnings`) or files are
//! not formatted, 2 the command could not run (bad arguments, no project, I/O).
//!
//! Output goes to the given writers, never through `print!`. When a command writes its artifact to standard
//! output (`--netlist -`, `--svg -`), JSON diagnostics go to standard error.

pub mod agent;
pub mod args;
pub mod attach;
pub mod commands;
pub mod datasheet;
pub mod deps;
pub mod diff;
pub mod doc;
pub mod drc;
pub mod edit;
pub mod error;
pub mod exchange;
pub mod export;
pub mod fmt;
pub mod git;
pub mod import;
pub(crate) mod library;
pub mod model;
pub mod new;
pub mod parts;
pub mod project;
pub mod quote;
pub mod ready;
pub mod registry;
pub mod release;
pub mod report;
pub mod simulate;
pub mod solve;
pub mod supply;
pub mod test;
pub mod typst;
pub mod view;

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Parser;
use inception::Inceptioned;

pub use error::CliError;

use crate::cli::args::{Cli, Command};

/// What a run sees of its process: the working directory, `ZAP_STD` and `SOURCE_DATE_EPOCH`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Env {
    pub cwd: PathBuf,
    /// A directory of std files to use instead of the embedded ones.
    pub zap_std: Option<PathBuf>,
    /// The date of the build in seconds since 1970 ([`crate::date`]).
    pub source_date: Option<String>,
}

impl Env {
    /// The environment of this process.
    pub fn from_process() -> Result<Env, CliError> {
        let cwd = std::env::current_dir().map_err(|e| CliError::io(".".to_owned(), Inceptioned::new(e)))?;
        let zap_std = std::env::var_os("ZAP_STD")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        Ok(Env {
            cwd,
            zap_std,
            source_date: crate::date::from_process(),
        })
    }

    /// `path` relative to the working directory; the working directory itself for `None`.
    pub fn resolve(&self, path: Option<&Path>) -> PathBuf {
        match path {
            Some(path) => self.cwd.join(path),
            None => self.cwd.clone(),
        }
    }
}

/// Runs the command line `args` (the program name first) and returns the exit code.
pub fn run<I, T>(args: I, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) => {
            let text = error.render().to_string();
            // Help and version go to standard output with success; usage errors to standard error.
            if error.use_stderr() {
                let _ = err.write_all(text.as_bytes());
                return 2;
            }
            let _ = out.write_all(text.as_bytes());
            return 0;
        }
    };
    let result = match &cli.command {
        Command::Check(args) => commands::check(args, env, out, err),
        Command::Build(args) => commands::build(args, env, out, err),
        Command::Fmt(args) => fmt::fmt(args, env, out, err),
        Command::Lint(args) => commands::lint(args, env, out, err),
        Command::Test(args) => test::test(args, env, out, err),
        Command::View(args) => view::view(args, env, out, err),
        Command::Export(args) => export::export(args, env, out, err),
        Command::Doc(args) => doc::doc(args, env, out, err),
        Command::Drc(args) => drc::drc(args, env, out, err),
        Command::Import(args) => match &args.command {
            args::ImportCommand::Kicad(args) => import::kicad(args, env, err),
            args::ImportCommand::Altium(args) => import::altium(args, env, err),
            args::ImportCommand::Drawing(args) => registry::drawing(args, env, out, err),
            args::ImportCommand::Idx(args) => exchange::import(args, env, out, err),
        },
        Command::New(args) => new::new(args, env, err),
        Command::Init(args) => git::init(args, env, err),
        Command::Diff(args) => match args.view {
            Some(view) => diff::view(args, view, env, out, err),
            None => git::diff(args, env, out),
        },
        Command::Merge(args) => git::merge(args, env, out, err),
        Command::Parts(args) => parts::parts(args, env, out, err),
        Command::Supply(args) => match &args.command {
            args::SupplyCommand::Fetch(args) => supply::supply_fetch(args, env, out, err),
            args::SupplyCommand::Import(args) => supply::supply_import(args, env, err),
            args::SupplyCommand::Price(args) => supply::supply_price(args, env, out, err),
        },
        Command::Deps(args) => match &args.command {
            args::DepsCommand::Update(args) => deps::update(args, env, out, err),
            args::DepsCommand::Fetch(args) => deps::fetch(args, env, out, err),
            args::DepsCommand::Vendor(args) => deps::vendor(args, env, out, err),
        },
        Command::Datasheet(args) => match &args.command {
            args::DatasheetCommand::Add(args) => datasheet::add(args, env, out),
            args::DatasheetCommand::Text(args) => datasheet::text(args, env, out),
            args::DatasheetCommand::Check(args) => datasheet::check(args, env, out, err),
            args::DatasheetCommand::View(args) => datasheet::view(args, env, out, err),
            args::DatasheetCommand::Confirm(args) => {
                datasheet::confirm(args, env, &mut release::terminal, out, err)
            }
        },
        Command::Library(args) => match &args.command {
            args::LibraryCommand::Sources => library::sources(out),
            args::LibraryCommand::Fetch(args) => library::fetch(args, out, err),
            args::LibraryCommand::Search(args) => library::search(args, env, out, err),
            args::LibraryCommand::Add(args) => library::add(args, env, out, err),
        },
        Command::Solve(args) => solve::solve(args, env, out, err),
        Command::Quote(args) => quote::quote(args, env, out, err),
        Command::Ready(args) => ready::ready(args, env, out, err),
        Command::Release(args) => release::release(args, env, &mut release::terminal, out, err),
        Command::Lock(args) => supply::lock(args, env, out, err),
        Command::Select(args) => supply::select(args, env, out, err),
        Command::Simulate(args) => simulate::simulate(args, env, out, err),
        Command::Model(args) => model::model(args, env, out, err),
        Command::Edit(args) => edit::edit(args, env, err),
        Command::Mcp(args) => edit::mcp(args, env, err),
        Command::Batch(args) => edit::batch(args, env),
        Command::Agent(args) => agent::agent(&args.command, env, out),
        Command::Query { call } => registry::query(&call.0, env, out, err),
        Command::Command { call } => registry::command(&call.0, env, out, err),
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "{}", error.text());
            2
        }
    }
}
