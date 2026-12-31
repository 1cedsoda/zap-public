//! The arguments of `zap`.

use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand, ValueEnum};
use zap_base::world::ContentHash;
use zap_build::modules::Runtime;
use zap_solvers::supply::LayerName;

use crate::cli::report::MessageFormat;

#[derive(Debug, Parser)]
#[command(name = "zap", version, about = "ZapDesigner: electronics as a compiler")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Parse, type check, elaborate and lint a project; report its diagnostics. The board is checked with the pinned
    /// and the stated copper: nothing is routed for it, and where nothing is routed yet it says so.
    Check(CheckArgs),
    /// Check a project and write its netlist.
    Build(BuildArgs),
    /// Format Zap files in place.
    Fmt(FmtArgs),
    /// Lint a project, optionally applying the unambiguous fixes.
    Lint(LintArgs),
    /// Run the tests of a project: every `test Name for Module`, from operating points and simulations (ngspice).
    /// Exit code 1: a test did not pass; a test that needs a simulator and has none does not.
    Test(TestArgs),
    /// Draw the board or the schematic of a project as SVG.
    View(ViewArgs),
    /// Create a new project with a voltage divider as its root design.
    New(NewArgs),
    /// Set up Git for a project: diffs by object and merges by statement of Zap files and `zap.lock`. Writes
    /// `.gitattributes` and the configuration of this repository, never the global one; run it in every clone.
    Init(InitArgs),
    /// Show what changed between two versions of a Zap file or a `zap.lock`, by object and property. Git runs this
    /// for `git diff` after `zap init` (`git diff --no-ext-diff` shows lines).
    /// With `--view`, two states of the whole project as pictures.
    Diff(DiffArgs),
    /// Merge two versions of a Zap file or a `zap.lock` that come from one base, statement by statement. Git runs
    /// this for merges, rebases and cherry-picks after `zap init`. Exit code 1: conflicts, between markers.
    Merge(MergeArgs),
    /// Show the part an instance is: a curated part's number, datasheet and pin-to-pad map, or the family
    /// parts that satisfy its narrowed fields.
    Parts(PartsArgs),
    /// Supply data: fetch distributor offers into a dated snapshot (`supply/<date>.json`), price the lock.
    Supply(SupplyArgs),
    /// The projects and packages named under `[dependencies]` in `zap.toml`: pin them, fetch them, copy them.
    Deps(DepsCommands),
    /// Parts from outside: search KiCad's libraries or a folder with files of KiCad, Altium or EasyEDA, and take a part with its
    /// land pattern over into `lib/` of the project, as source that says where it comes from.
    Library(LibraryCommands),
    /// Parts from datasheets: read the pages of a PDF, check a component that was drafted from one against them, look at its
    /// facts beside their pages and confirm them.
    Datasheet(DatasheetCommands),
    /// Place and route what is open or no longer fits, changing as little as possible, and pin it in `zap.lock/`. The
    /// other commands read the pins and never write them.
    Solve(SolveArgs),
    /// Say what the boards of a context cost at its providers, for each of its quantities: as ranges, with the rule and the
    /// source of every price, and pin it in `zap.lock/quote`. Several contexts are compared.
    Quote(QuoteArgs),
    /// Say whether a context can be ordered: ready, or every reason why not with what to do about it, apart from what a
    /// person should have seen before. It routes and chooses nothing. Exit code 1: not ready.
    Ready(ReadyArgs),
    /// Make a release of a context that is ready: its files from the last commit, a manifest with the checksums of what they
    /// were made of and of what came out, and a tag. Nothing is pushed.
    Release(ReleaseArgs),
    /// Choose the part of every part instance and pin it in `zap.lock`, against the newest supply
    /// snapshot; locked parts that still fit are kept unless `--update` names them.
    Lock(LockArgs),
    /// Select the parts of the whole design as `zap lock` would, without writing: the assignment with its
    /// cost, or with `--explain` why one instance gets its part.
    Select(SelectArgs),
    /// Turn a design of another tool into a Zap project.
    Import(ImportArgs),
    /// Write manufacturing data: Gerber X2, Excellon drill, job file, placement and BOM, plus a zip.
    Export(ExportArgs),
    /// Write a document about the design as PDF: a Typst file made from a template, which is yours to change, with
    /// the schematics, the board, the parts and the nets of a context.
    Doc(DocArgs),
    /// Check the laid-out board against the design rules of its context's fab target: clearances, widths, drills,
    /// rings, edges, mask, silkscreen, courtyards, connectivity.
    Drc(DrcArgs),
    /// Run one simulation: a request as JSON (`zap_solvers::sim::Request`) in, the response as JSON on
    /// standard output. The engine is ngspice, a program of its own.
    Simulate(SimulateArgs),
    /// Import a STEP file as a part body: its size and colors, the plane it rests on and the placement that puts
    /// it onto the board or onto the pads of a part. The engine is Open CASCADE, a program of its own.
    Model(ModelArgs),
    /// Open a project in the editor server and serve it to editor clients, live views and agents.
    Edit(EditArgs),
    /// Make several file edits one change for the project's running editor server: `zap batch begin`, edit the
    /// files, `zap batch end`. It lasts ten minutes at most; `begin` again renews it.
    Batch(BatchArgs),

    /// Ask one query of the registry about the design: instances, nets, fields, findings, the BOM and more. The
    /// answer comes from the running editor when there is one.
    #[command(name = "q")]
    Query {
        #[command(subcommand)]
        call: crate::cli::registry::QueryCall,
    },
    /// Run one command of the editor by its id (`zap command board.flip --paths r1`): it changes the design, or what
    /// the person in the running editor sees.
    Command {
        #[command(subcommand)]
        call: crate::cli::registry::CommandCall,
    },
    /// Agents that edit the project's files in a Git worktree of their own, next to a running `zap edit`: what they
    /// change there becomes a proposal.
    Agent(AgentArgs),
    /// Serve MCP on standard input and output for an agent: attached to the project's running editor
    /// server (`zap edit`), or to one of its own.
    Mcp(McpArgs),
}

#[derive(Debug, Args)]
pub struct Common {
    /// A project directory (searched upward for `zap.toml`) or a root file; the current directory by default.
    pub path: Option<PathBuf>,
    /// The context to build in, by its name: the root, the patches and the production settings.
    /// Without it `default_context` of `zap.toml`, else `Default`. `zap export` and `zap check` also take the name of a campaign,
    /// for each of its contexts.
    #[arg(long, value_name = "NAME")]
    pub context: Option<String>,
    /// How diagnostics are written.
    #[arg(long, value_enum, default_value_t = MessageFormat::Human)]
    pub message_format: MessageFormat,
    /// Fail on warnings too.
    #[arg(long)]
    pub deny_warnings: bool,
    /// Runs the WebAssembly module with this SHA-256 as if `[trust]` in `zap.toml` had it; repeatable.
    #[arg(long, value_name = "SHA256", value_parser = parse_hash)]
    pub trust: Vec<ContentHash>,
}

impl Common {
    /// What runs WebAssembly modules for a command whose result others get too.
    pub fn code(&self) -> Runtime {
        crate::code::for_build(self.trust.iter().copied())
    }

    /// What runs them for a command that shows the project in `dir` to the person at this machine.
    pub fn preview(&self, dir: &Path) -> Runtime {
        Runtime {
            personal: crate::code::personal(dir),
            ..self.code()
        }
    }
}

fn parse_hash(text: &str) -> Result<ContentHash, String> {
    ContentHash::parse_hex(text).map_err(|_| format!("`{text}` is no SHA-256 (64 hexadecimal digits)"))
}
#[derive(Debug, Args)]
pub struct CheckArgs {
    #[command(flatten)]
    pub common: Common,
    /// Checks the design in every context of the project. A finding that not all of them have names those that do.
    #[arg(long, conflicts_with = "context")]
    pub all_contexts: bool,
}

#[derive(Debug, Args)]
pub struct TestArgs {
    /// JSON is the whole report in one object.
    #[command(flatten)]
    pub common: Common,
    /// Only the tests whose name contains this.
    #[arg(long, value_name = "TEXT")]
    pub name: Option<String>,
    /// Also the voltage of this net over time, as the module under test names it; repeatable. JSON has its points.
    #[arg(long, value_name = "NET")]
    pub probe: Vec<String>,
}

#[derive(Debug, Args)]
pub struct BuildArgs {
    #[command(flatten)]
    pub common: Common,
    /// Where the netlist goes (`-` for standard output); `out/<name>.netlist` or `out/<name>.net` in the
    /// project by default.
    #[arg(long, value_name = "FILE")]
    pub netlist: Option<PathBuf>,
    /// The netlist format.
    #[arg(long, value_enum, default_value_t = NetlistFormat::Zap)]
    pub format: NetlistFormat,
}

/// Netlist formats of `zap build`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum NetlistFormat {
    /// The netlist reference text of spec section 16 (`name: pin, pin`).
    Zap,
    /// A KiCad netlist (`.net`, S-expression format version "E").
    Kicad,
}

#[derive(Debug, Args)]
pub struct FmtArgs {
    /// Files or directories to format; the current project by default.
    pub paths: Vec<PathBuf>,
    /// Change nothing; fail if a file is not formatted.
    #[arg(long)]
    pub check: bool,
    /// The spelling of sugar tokens and unit suffixes; the project's `[style] spelling` by default.
    #[arg(long, value_enum)]
    pub spelling: Option<SpellingArg>,
}

/// `--spelling`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SpellingArg {
    Keep,
    Ascii,
    Unicode,
}

impl From<SpellingArg> for zap_syntax::spelling::Spelling {
    fn from(arg: SpellingArg) -> Self {
        match arg {
            SpellingArg::Keep => zap_syntax::spelling::Spelling::Keep,
            SpellingArg::Ascii => zap_syntax::spelling::Spelling::Ascii,
            SpellingArg::Unicode => zap_syntax::spelling::Spelling::Unicode,
        }
    }
}

#[derive(Debug, Args)]
pub struct LintArgs {
    #[command(flatten)]
    pub common: Common,
    /// Apply the fix of every finding that has exactly one (whole or not at all), then report what is left.
    #[arg(long)]
    pub fix: bool,
}

#[derive(Debug, Args)]
pub struct PartsArgs {
    /// The instance (`ldo`, `bar.r[2]`).
    pub instance: String,
    #[command(flatten)]
    pub common: Common,
    /// The most candidates to list.
    #[arg(long, default_value_t = 10)]
    pub limit: usize,
}

#[derive(Debug, Args)]
pub struct SupplyArgs {
    #[command(subcommand)]
    pub command: SupplyCommand,
}

#[derive(Debug, Subcommand)]
pub enum SupplyCommand {
    /// Ask the supply sources for the parts that the contexts of the project have chosen or name, and for candidates of
    /// each passive, and write the offers as a snapshot. Tells which chosen parts lost their offer, and what would
    /// replace them.
    Fetch(SupplyFetchArgs),
    /// Read a list of parts somebody has into a supply layer of a context: what lies on a shelf
    /// (`mpn,quantity[,manufacturer]`), or the parts list of a JLCPCB account as its website exports it. Nothing is
    /// asked of JLCPCB.
    Import(SupplyImportArgs),
    /// Price the lock for a number of boards: part, offer, quantity, unit and extended price.
    Price(SupplyPriceArgs),
}

#[derive(Debug, Args)]
pub struct DepsCommands {
    #[command(subcommand)]
    pub command: DepsCommand,
}

#[derive(Debug, Subcommand)]
pub enum DepsCommand {
    /// Pin every dependency, direct or not, in `zap.lock/packages.toml`: the commit of its `rev` or `tag` and the
    /// hash of its files. Asks tags again; fetches what is not in the cache.
    Update(DepsUpdateArgs),
    /// Fetch the pinned packages that are neither in the cache nor in `vendor/`, and verify all. The lock stays as it
    /// is; afterwards every build works without a network.
    Fetch(DepsArgs),
    /// Copy the pinned packages into `vendor/`, for a project that builds without Git, network and cache.
    Vendor(DepsArgs),
}

#[derive(Debug, Args)]
pub struct DepsUpdateArgs {
    /// Ask only the tags of these dependencies again; all by default.
    pub names: Vec<String>,
    /// A project directory; the current directory by default.
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct DepsArgs {
    /// A project directory; the current directory by default.
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct LibraryCommands {
    #[command(subcommand)]
    pub command: LibraryCommand,
}

#[derive(Debug, Subcommand)]
pub enum LibraryCommand {
    /// The sources of parts we know, with their licence and whether their terms let a program fetch.
    Sources,
    /// Fetch KiCad's official libraries at the release this `zap` reads into the user's cache: symbols and footprints, 30
    /// MB. The other commands do it when they need it.
    Fetch(LibraryFetchArgs),
    /// The parts and land patterns that have every word in their name, keywords or description. Exit code 1: none.
    Search(LibrarySearchArgs),
    /// Write parts or land patterns as modules into `lib/<source>/`, make that a dependency of the project and lock it. A
    /// file somebody changed since stays as it is.
    Add(LibraryAddArgs),
}

/// Which library.
#[derive(Debug, Args)]
pub struct LibraryFrom {
    /// A folder, a `.zip` as a website hands it out, or one file, instead of KiCad's official libraries: files in KiCad's
    /// format (`.kicad_sym`, `.kicad_mod`) with a `.step`, Altium's (`.SchLib`, `.PcbLib`), or EasyEDA's (`.json`, saved as
    /// "EasyEDA Source").
    #[arg(long, value_name = "DIR")]
    pub from: Option<PathBuf>,
    /// Where the files of `--from` come from, in small letters (`snapmagic`). Without it what the files say, else `local`.
    /// Without `--from` the library to ask: `kicad`, or `zapsourcing`, which `zs library` writes on this machine.
    #[arg(long)]
    pub source: Option<String>,
    /// The licence of the files of `--from`; by default that of the source, where it is known.
    #[arg(long, requires = "from")]
    pub licence: Option<String>,
}

#[derive(Debug, Args)]
pub struct LibraryFetchArgs {
    /// Also the 3D models: 500 MB.
    #[arg(long)]
    pub models: bool,
}

#[derive(Debug, Args)]
pub struct LibrarySearchArgs {
    /// Words, in any case of letters.
    #[arg(required = true)]
    pub words: Vec<String>,
    #[command(flatten)]
    pub from: LibraryFrom,
    /// The most results to list.
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
}

#[derive(Debug, Args)]
pub struct LibraryAddArgs {
    /// `Regulator_Linear:AP2112K-3.3`, or the name alone where only one library has it. Not needed for `--from` with one part.
    #[arg(required_unless_present = "from")]
    pub ids: Vec<String>,
    #[command(flatten)]
    pub from: LibraryFrom,
    /// Take the 3D model too, and fetch KiCad's library of them (500 MB) where it is not here. Without it a model comes
    /// along only from a library that is here.
    #[arg(long)]
    pub models: bool,
    /// Take what the library has now for modules that are in the project already. What changed shows in the version
    /// control; without it they stay as they are.
    #[arg(long)]
    pub update: bool,
    /// A project directory; the current directory by default.
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct DatasheetCommands {
    #[command(subcommand)]
    pub command: DatasheetCommand,
}

#[derive(Debug, Subcommand)]
pub enum DatasheetCommand {
    /// Keep a PDF in the user's cache, never in the project, and print its SHA-256, which is what a draft names it by.
    Add(DatasheetAddArgs),
    /// Print the text of pages, line by line, or write one as a picture.
    Text(DatasheetTextArgs),
    /// Compare a component that states `provenance(source: "datasheet", ..)` with the pages it names. Exit code 1: they
    /// contradict it. No answer here says that a fact is right.
    Check(DatasheetOf),
    /// Write every fact beside its page, with its place marked, as one HTML file.
    View(DatasheetViewArgs),
    /// Ask about every fact that nobody confirmed yet and write the answers to `datasheets/` of the project. Only a person at
    /// a terminal can do that. Exit code 1: some are left.
    Confirm(DatasheetConfirmArgs),
}

#[derive(Debug, Args)]
pub struct DatasheetAddArgs {
    /// The PDF, or its address (`https://..`).
    pub file: String,
}

#[derive(Debug, Args)]
pub struct DatasheetTextArgs {
    /// The SHA-256 that `zap datasheet add` printed.
    pub hash: String,
    /// Pages as the PDF counts them, `3` or `3-5`; repeatable.
    #[arg(long = "page", value_name = "PAGES", required = true, value_parser = parse_pages)]
    pub pages: Vec<std::ops::RangeInclusive<u32>>,
    /// Write the page as a picture to this file instead; of several pages the last.
    #[arg(long, value_name = "FILE")]
    pub png: Option<PathBuf>,
    /// The width of the picture in pixels.
    #[arg(long, default_value_t = 1400, value_parser = clap::value_parser!(u32).range(100..=4000))]
    pub width: u32,
}

/// Which draft.
#[derive(Debug, Args)]
pub struct DatasheetOf {
    /// The component.
    pub component: String,
    /// The project directory; searched upward from the current one by default.
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
    /// The PDF, where it was not added.
    #[arg(long, value_name = "FILE")]
    pub pdf: Option<PathBuf>,
    /// Do not compare the pins with KiCad's symbol.
    #[arg(long)]
    pub no_library: bool,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct DatasheetViewArgs {
    #[command(flatten)]
    pub of: DatasheetOf,
    /// Where the file goes; `out/datasheet/<Component>.html` in the project by default.
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct DatasheetConfirmArgs {
    #[command(flatten)]
    pub of: DatasheetOf,
    /// Your name; the one Git knows by default.
    #[arg(long, value_name = "NAME")]
    pub by: Option<String>,
}

/// `3` or `3-5`.
fn parse_pages(text: &str) -> Result<std::ops::RangeInclusive<u32>, String> {
    let bad = || format!("`{text}` is no page and no range like 3-5");
    let (from, to) = text.split_once('-').unwrap_or((text, text));
    let (from, to): (u32, u32) = (from.parse().map_err(|_| bad())?, to.parse().map_err(|_| bad())?);
    if from == 0 || to < from {
        return Err(bad());
    }
    Ok(from..=to)
}

#[derive(Debug, Args)]
pub struct SupplyFetchArgs {
    #[command(flatten)]
    pub common: Common,
    /// A source; repeatable, by default all that have their key in the environment. Without a key: `snapshot:FILE` (a
    /// recorded snapshot). With a key of yours in the environment: `jlcpcb-api` (`JLCPCB_APP_ID`,
    /// `JLCPCB_ACCESS_KEY`, `JLCPCB_SECRET_KEY`; only parts that an earlier snapshot has), `mouser` (`MOUSER_API_KEY`),
    /// `digikey` (`DIGIKEY_CLIENT_ID`, `DIGIKEY_CLIENT_SECRET`), `element14` (Farnell and Newark: `ELEMENT14_API_KEY`, the
    /// store in `ELEMENT14_STORE`) and `nexar` (`NEXAR_CLIENT_ID`, `NEXAR_CLIENT_SECRET`).
    #[arg(long, value_name = "SOURCE")]
    pub source: Vec<String>,
    /// The snapshot's date (`YYYY-MM-DD`); today (UTC) by default.
    #[arg(long, value_parser = parse_date)]
    pub date: Option<String>,
    /// The most family candidates to ask for per passive.
    #[arg(long, default_value_t = zap_solvers::supply::wanted::CANDIDATES)]
    pub candidates: usize,
    /// The supply layer the snapshot is for (`jlcpcb`, `distributors`); by default `jlcpcb` where the context has it in
    /// its `supply`.
    #[arg(long, value_name = "LAYER", value_parser = parse_layer)]
    pub layer: Option<LayerName>,
    /// Where the snapshot goes; `supply/<layer>/<date>.json` in the project by default, `supply/<date>.json` without a
    /// layer.
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct SupplyImportArgs {
    /// The CSV file.
    pub file: PathBuf,
    /// The layer, as the context names it: `shelf/lab-berlin` for `shelf("lab-berlin")`, `jlcpcb_private/main` for
    /// `jlcpcb_private("main")`.
    #[arg(long, value_name = "LAYER", value_parser = parse_layer)]
    pub layer: LayerName,
    /// The date of the list (`YYYY-MM-DD`); today (UTC) by default.
    #[arg(long, value_parser = parse_date)]
    pub date: Option<String>,
    /// A project directory; the current directory by default.
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct SupplyPriceArgs {
    /// A project directory (searched upward for `zap.toml`); the current directory by default.
    pub path: Option<PathBuf>,
    /// The number of boards; the lock's by default.
    #[arg(long)]
    pub boards: Option<u64>,
    /// The context whose parts are priced, by its name.
    #[arg(long, value_name = "NAME")]
    pub context: Option<String>,
    /// Write the lines as CSV to this file (`-` for standard output).
    #[arg(long, value_name = "FILE")]
    pub csv: Option<PathBuf>,
}

/// A solver with pinned results.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SolverName {
    /// The parts without a stated position.
    Place,
    /// The connections nobody drew.
    Route,
    /// The symbols on the sheets of the schematic that have no stated position.
    Arrange,
    /// The parts that are bought, as `zap lock` chooses them. Only when it is named.
    Select,
    /// The boards on a production panel and the tabs between them.
    Panel,
    /// The numbers of the parts (`R1`). Edits keep them; with `--fresh` the parts are numbered anew.
    Designators,
}

#[derive(Debug, Args)]
pub struct SolveArgs {
    /// The solver to run; all but `select` by default, and `--fresh` then leaves the designators as they are.
    #[arg(value_enum)]
    pub solver: Option<SolverName>,
    /// Solve only these: parts by their path, for `route` nets by name. Every other one stays exactly as it
    /// is.
    pub only: Vec<String>,
    /// Solve as if nothing had been pinned, rather than with least change.
    #[arg(long)]
    pub fresh: bool,
    /// Also solve from nothing beside it and tell what least change costs.
    #[arg(long)]
    pub gap: bool,
    /// A project directory; the current directory by default.
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
    /// The context to build in, by its name.
    #[arg(long, value_name = "NAME")]
    pub context: Option<String>,
    /// Runs the WebAssembly module with this SHA-256 as if `[trust]` in `zap.toml` had it; repeatable.
    #[arg(long, value_name = "SHA256", value_parser = parse_hash)]
    pub trust: Vec<ContentHash>,
}

#[derive(Debug, Args)]
pub struct ReadyArgs {
    #[command(flatten)]
    pub common: Common,
}

#[derive(Debug, Args)]
pub struct ReleaseArgs {
    /// The tag (`v2.3`).
    pub name: String,
    /// The project; that of the current directory by default.
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
    /// The context to release; without it the one the project builds by default.
    #[arg(long, value_name = "NAME", conflicts_with_all = ["approve", "verify"])]
    pub context: Option<String>,
    /// Put your signature under the release, in this role of `[approvers]` in `zap.toml`. Only a person does that, at a
    /// terminal. The last approval makes the tag.
    #[arg(long, value_name = "ROLE", conflicts_with = "verify")]
    pub approve: Option<String>,
    /// The SSH key to sign with; without it `user.signingkey` of Git.
    #[arg(long, value_name = "FILE", requires = "approve")]
    pub key: Option<PathBuf>,
    /// Build the release again from its tag and compare every checksum with its manifest. Exit code 1: something is another,
    /// or an approval is missing.
    #[arg(long)]
    pub verify: bool,
}

#[derive(Debug, Args)]
pub struct QuoteArgs {
    /// A project directory (searched upward for `zap.toml`); the current directory by default.
    pub path: Option<PathBuf>,
    /// The context to quote, by its name; repeatable, to compare several. The default context without it.
    #[arg(long, value_name = "NAME")]
    pub context: Vec<String>,
    /// Quote these numbers of boards instead of those of the context, and pin nothing; repeatable, or with commas.
    #[arg(long, value_name = "N", value_delimiter = ',')]
    pub quantity: Vec<u64>,
    /// Ask as if nothing had been pinned, also where the pinned quotes cannot be read.
    #[arg(long)]
    pub fresh: bool,
    /// Runs the WebAssembly module with this SHA-256 as if `[trust]` in `zap.toml` had it; repeatable.
    #[arg(long, value_name = "SHA256", value_parser = parse_hash)]
    pub trust: Vec<ContentHash>,
}

#[derive(Debug, Args)]
pub struct LockArgs {
    #[command(flatten)]
    pub common: Common,
    /// The number of boards offers are chosen for; the context's `plan_quantity`, else that of the pinned parts, else 1.
    #[arg(long)]
    pub boards: Option<u64>,
    /// Resolve against this one snapshot; by default the newest of each layer in the context's `supply`, or the newest
    /// in `supply/` where it states none.
    #[arg(long, value_name = "FILE")]
    pub snapshot: Option<PathBuf>,
    /// Choose again even where the locked part still fits: the instances at or under the given paths,
    /// all instances without a path.
    #[arg(long, num_args = 0.., value_name = "PATH")]
    pub update: Option<Vec<String>>,
    /// The most change a part may undergo against the previous lock (`sourcing`, `drop-in`, `compatible`,
    /// `breaking`); a greater change fails and nothing is written.
    #[arg(long, value_name = "CLASS", value_parser = parse_change_class)]
    pub allow: Option<zap_solvers::supply::ChangeClass>,
}

/// A change class by name.
fn parse_change_class(text: &str) -> Result<zap_solvers::supply::ChangeClass, String> {
    zap_solvers::supply::ChangeClass::parse(text)
        .ok_or_else(|| format!("`{text}` is not a change class (sourcing, drop-in, compatible, breaking)"))
}

#[derive(Debug, Args)]
pub struct SelectArgs {
    #[command(flatten)]
    pub common: Common,
    /// Explain the choice of one instance: its candidates, what ruled the others out, the cost of the
    /// chosen part against the others, its verified and rejected alternates.
    #[arg(long, value_name = "INSTANCE")]
    pub explain: Option<String>,
    /// The number of boards; the context's `plan_quantity`, else that of the pinned parts, else 1.
    #[arg(long)]
    pub boards: Option<u64>,
    /// Select from this one snapshot; by default from what `zap lock` would.
    #[arg(long, value_name = "FILE")]
    pub snapshot: Option<PathBuf>,
    /// Choose again even where the locked part still fits (as `zap lock --update`).
    #[arg(long, num_args = 0.., value_name = "PATH")]
    pub update: Option<Vec<String>>,
}

fn parse_layer(text: &str) -> Result<LayerName, String> {
    LayerName::parse(text).ok_or_else(|| {
        format!(
            "`{text}` is no supply layer: `shelf/NAME`, `jlcpcb_private/NAME`, `jlcpcb` or `distributors`"
        )
    })
}

/// `YYYY-MM-DD`.
fn parse_date(text: &str) -> Result<String, String> {
    let b = text.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    if b.len() == 10 && digits(0..4) && b[4] == b'-' && digits(5..7) && b[7] == b'-' && digits(8..10) {
        Ok(text.to_owned())
    } else {
        Err(format!("`{text}` is not a date like 2026-12-16"))
    }
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    #[command(flatten)]
    pub common: Common,
    /// Write the fab folder (always written; `--kicad` and `--step` add files): into DIR, `out/fab` in the project
    /// by default; the zip of it goes next to the folder as `<name>-fab.zip`.
    #[arg(long, value_name = "DIR", num_args = 0..=1)]
    pub fab: Option<Option<PathBuf>>,
    /// Make the fab folder in spite of errors and of nets that are not connected. The job file names them.
    #[arg(long)]
    pub with_errors: bool,
    /// Also write the board as a KiCad 8 `.kicad_pcb` (footprints, pads with nets, tracks, vias, outline).
    #[arg(long, value_name = "FILE")]
    pub kicad: Option<PathBuf>,
    /// Also write an assembly house's BOM and placement files into the fab folder, and the zip of only
    /// the Gerbers and drill files it takes for the bare board as `<name>-<house>-gerbers.zip`.
    #[arg(long, value_name = "HOUSE")]
    pub assembly: Option<AssemblyHouse>,
    /// Also write the product as one file of IPC-2581 revision C (stackup, copper, drills, parts, netlist, parts list), into
    /// FILE, `out/<name>-ipc2581.xml` in the project by default.
    #[arg(long, value_name = "FILE", num_args = 0..=1)]
    pub ipc2581: Option<Option<PathBuf>>,
    /// The other contexts whose parts lists the IPC-2581 file has, too: variants on the same board. Repeatable, or separated
    /// by commas.
    #[arg(long, value_name = "CONTEXT", requires = "ipc2581", value_delimiter = ',')]
    pub variant: Vec<String>,
    /// Also write the populated board as STEP (exact solids of the board and the part bodies, one product
    /// per part, coloured): into FILE, `out/<name>.step` in the project by default.
    #[arg(long, value_name = "FILE", num_args = 0..=1)]
    pub step: Option<Option<PathBuf>>,
    /// The application protocol the STEP file declares.
    #[arg(long, value_enum, default_value_t = StepSchema::Ap214, requires = "step")]
    pub step_schema: StepSchema,
    /// How a flexible board is folded in the STEP file: `bent` (every bend at its angle), `flat`, or a `fold_state` of
    /// the board by its name.
    #[arg(long, value_name = "STATE", requires = "step", default_value = "bent")]
    pub fold: String,
    /// Also write the board for mechanical design as IDX 4.5 (ProSTEP EDMD): outline, holes, keep-outs and parts as boxes,
    /// into FILE, `out/<name>.idx` in the project by default.
    #[arg(long, value_name = "FILE", num_args = 0..=1)]
    pub idx: Option<Option<PathBuf>>,
    /// Only what changed since the board in this IDX file.
    #[arg(long, value_name = "FILE", requires = "idx")]
    pub since: Option<PathBuf>,
    /// Also write the board for older mechanical tools as IDF 3.0: FILE (`.emn`) and the library of the parts beside it
    /// (`.emp`), `out/<name>.emn` in the project by default.
    #[arg(long, value_name = "FILE", num_args = 0..=1)]
    pub idf: Option<Option<PathBuf>>,
    /// Also write where needles can touch the nets, for each test stage of the context, or for the finished board without
    /// one: `coverage.csv` (every net, from which side) and `fixture.csv` (a place for each net: position, side, pad size),
    /// into a directory `test` in DIR, by default in `out`. An export for a fab writes them for the test stages without being
    /// asked.
    #[arg(long, value_name = "DIR", num_args = 0..=1)]
    pub fixture: Option<Option<PathBuf>>,
    /// Also write the data for Typst documents, with `zap.json` that names the files: drawings, pictures and tables, into
    /// DIR, `out/typst/<context>` in the project by default.
    #[arg(long, value_name = "DIR", num_args = 0..=1)]
    pub typst: Option<Option<PathBuf>>,
}

impl ExportArgs {
    /// Whether a file about one board is asked for, and not the documents alone.
    pub fn is_of_a_board(&self) -> bool {
        self.typst.is_none()
            || self.fab.is_some()
            || self.kicad.is_some()
            || self.assembly.is_some()
            || self.ipc2581.is_some()
            || self.step.is_some()
            || self.idx.is_some()
            || self.idf.is_some()
            || self.fixture.is_some()
    }
    /// Whether the fab folder is what was asked for. Next to it stand what people exchange about a board that is not
    /// finished; asked for alone, those are written of any board.
    pub fn is_for_a_fab(&self) -> bool {
        let others = self.kicad.is_some()
            || self.step.is_some()
            || self.idx.is_some()
            || self.idf.is_some()
            || self.fixture.is_some()
            || self.typst.is_some();
        self.fab.is_some() || self.assembly.is_some() || self.ipc2581.is_some() || !others
    }
}

#[derive(Debug, Args)]
pub struct DocArgs {
    #[command(flatten)]
    pub common: Common,
    /// What a new document is made from: `review` (design review), `fab` (fabrication notes) or `assembly` (assembly
    /// guide), also written `zap-doc:review`.
    #[arg(long, value_name = "TEMPLATE", default_value = "review", value_parser = parse_template)]
    pub template: &'static zap_typst::Template,
    /// The Typst file, by its path in the project; `docs/<template>-<context>.typ` by default. One that is there is
    /// compiled as it is, else it is made from the template.
    #[arg(long, value_name = "FILE")]
    pub file: Option<String>,
    /// Where the PDF goes; `out/docs/<name>.pdf` in the project by default.
    #[arg(long, value_name = "FILE")]
    pub pdf: Option<PathBuf>,
}

fn parse_template(text: &str) -> Result<&'static zap_typst::Template, String> {
    zap_typst::Template::find(text).ok_or_else(|| {
        let names: Vec<&str> = zap_typst::TEMPLATES.iter().map(|t| t.name).collect();
        format!("there is no template `{text}`; there are {}", names.join(", "))
    })
}

/// The STEP application protocol of `zap export --step`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum StepSchema {
    /// AP214 (automotive design), read by every MCAD tool.
    Ap214,
    /// AP242 (managed model based 3D engineering).
    Ap242,
}

/// An assembly house `zap export --assembly` writes files for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum AssemblyHouse {
    /// JLCPCB: BOM (`Comment, Designator, Footprint, LCSC Part #`) and CPL with its rotation offsets.
    Jlcpcb,
    /// PCBWay: BOM with manufacturer and number, and the centroid file of its sample.
    Pcbway,
}

#[derive(Debug, Args)]
pub struct ImportArgs {
    #[command(subcommand)]
    pub command: ImportCommand,
}

#[derive(Debug, Subcommand)]
pub enum ImportCommand {
    /// A KiCad 6 to 9 project (a directory, `.kicad_pro`, `.kicad_sch` or `.kicad_pcb`: schematic and board
    /// of that name), a symbol library (`.kicad_sym`: its symbols as components) or footprints
    /// (`.kicad_mod`, a `.pretty` directory: into `footprints/`).
    Kicad(KicadImportArgs),
    /// An Altium project (a directory, `.PrjPcb`: its schematics, board and variants), a schematic (`.SchDoc`) or a board
    /// (`.PcbDoc`).
    Altium(AltiumImportArgs),
    /// A DXF or SVG file as the board's outline, a shape on the silkscreen or on copper, or a line of a symbol: copied
    /// into `assets/` of the project, with the statement that imports it.
    Drawing(crate::cli::registry::DrawingCall),
    /// A file from mechanical design, an IDX file with the whole board or its changes or the board file (`.emn`) of IDF:
    /// what differs in the outline, the holes, the keep-outs and the places of parts becomes a proposal, to accept in the
    /// editor.
    Idx(IdxImportArgs),
}

#[derive(Debug, Args)]
pub struct IdxImportArgs {
    /// The IDX (`.idx`) or IDF (`.emn`) file.
    pub file: PathBuf,
    /// The project; that around the working directory by default.
    #[arg(long, value_name = "PATH")]
    pub project: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct AltiumImportArgs {
    /// What to import.
    pub path: PathBuf,
    /// The board of a project that has several, by its file name.
    #[arg(long, value_name = "FILE")]
    pub board: Option<String>,
    /// The project directory to write; `./<name>` by default.
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct KicadImportArgs {
    /// What to import.
    pub path: PathBuf,
    /// The project directory to write; `./<name>` by default. A library or footprints go into an
    /// existing project there.
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct DrcArgs {
    #[command(flatten)]
    pub common: Common,
    /// The fab target to check against instead of the project's (`JlcpcbStandard2L`, `JlcpcbStandard4L`,
    /// `OshparkStandard`, `PcbwayStandard`).
    #[arg(long, value_name = "NAME")]
    pub target: Option<String>,
    /// Also write the board with every violation marked as SVG.
    #[arg(long, value_name = "FILE")]
    pub svg: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct ViewArgs {
    #[command(flatten)]
    pub common: Common,
    /// Where the SVG goes (`-` for standard output); `out/<name>.board.svg` or `out/<name>.schematic.svg`
    /// in the project by default.
    #[arg(long, value_name = "FILE")]
    pub svg: Option<std::path::PathBuf>,
    /// Render with the GPU renderer into a PNG file instead of writing SVG (`zap view --board --3d --png
    /// out.png`); a software adapter is enough.
    #[arg(long, value_name = "FILE", conflicts_with = "svg")]
    pub png: Option<std::path::PathBuf>,
    /// Look at the board in 3D (bodies, the board slab) from an orbit camera; needs `--png`.
    #[arg(long = "3d", conflicts_with = "schematic")]
    pub three_d: bool,
    /// How a flexible board is folded in 3D: `flat`, `bent` (every bend at its angle), or a `fold_state` of the
    /// board by its name.
    #[arg(long, value_name = "STATE", requires = "three_d", default_value = "bent")]
    pub fold: String,
    /// The size of the PNG in pixels, `WIDTHxHEIGHT`.
    #[arg(long, value_name = "WxH", default_value = "1600x1000", value_parser = parse_size)]
    pub size: (u32, u32),
    /// Draw the board (the default).
    #[arg(long, conflicts_with = "schematic")]
    pub board: bool,
    /// Draw the schematic sheet of the root component.
    #[arg(long)]
    pub schematic: bool,
    /// The instance whose sheet to draw (`bar`, `mcu.core`); the root component's by default.
    #[arg(long, value_name = "PATH", requires = "schematic")]
    pub sheet: Option<String>,
    /// Draw the schematic on a dark background.
    #[arg(long)]
    pub dark: bool,
    /// The schematic's background as `#rrggbb`; the sheet's colors are matched to it.
    #[arg(long, value_name = "COLOR", value_parser = parse_color)]
    pub background: Option<zap_base::color::Rgba>,
    /// Whose designators to show: those printed on the board, or those the assembler of the context gets
    /// (`--context SeriesPanel --designators assembly`).
    #[arg(long, value_enum, default_value_t = DesignatorRole::Print)]
    pub designators: DesignatorRole,
    /// The context whose designators to show instead of those of the one drawn, on the boards both have: a board with the
    /// numbers of a production run (`--context Main --designators assembly --designators-of Series`). `Series:board[(0, 1)]`
    /// is one copy where there are several.
    #[arg(long, value_name = "CONTEXT[:PATH]")]
    pub designators_of: Option<String>,
}

/// `1600x1000` as a pixel size.
fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let bad = || format!("`{text}` is not a size like 1600x1000");
    let (w, h) = text.split_once('x').ok_or_else(bad)?;
    let (w, h) = (
        w.parse::<u32>().map_err(|_| bad())?,
        h.parse::<u32>().map_err(|_| bad())?,
    );
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err(bad());
    }
    Ok((w, h))
}
/// `#rrggbb` (the `#` optional) as a color.
fn parse_color(text: &str) -> Result<zap_base::color::Rgba, String> {
    let hex = text.trim_start_matches('#');
    let byte = |k: usize| {
        hex.get(k..k + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .ok_or_else(|| format!("`{text}` is not a color like #1e2024"))
    };
    if hex.len() != 6 {
        return Err(format!("`{text}` is not a color like #1e2024"));
    }
    Ok(zap_base::color::Rgba::opaque(byte(0)?, byte(2)?, byte(4)?))
}

impl ViewArgs {
    /// The schematic's theme.
    pub fn theme(&self) -> zap_model::schematic::Theme {
        zap_model::schematic::Theme {
            mode: if self.dark {
                zap_model::schematic::Mode::Dark
            } else {
                zap_model::schematic::Mode::Light
            },
            background: self.background,
        }
    }
    pub fn kind(&self) -> ViewKind {
        if self.schematic {
            ViewKind::Schematic
        } else {
            ViewKind::Board
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum DesignatorRole {
    #[default]
    Print,
    Assembly,
}
/// What `zap view` draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKind {
    Board,
    Schematic,
}

impl ViewKind {
    /// `board` or `schematic`, as in the default file name.
    pub fn name(self) -> &'static str {
        match self {
            ViewKind::Board => "board",
            ViewKind::Schematic => "schematic",
        }
    }
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// The project name; the project is created in a directory of that name.
    pub name: String,
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// A project directory (searched upward for `zap.toml`); the current directory by default.
    pub path: Option<PathBuf>,
}

/// What `zap diff --view` draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum DiffView {
    All,
    Schematic,
    Board,
    Bom,
    Nets,
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    /// The two versions: files, or with `--view` revisions (`v1.2`, `main~2`). With `--view` the older one is `HEAD` by
    /// default and the newer one the working tree.
    #[arg(required_unless_present = "view", value_name = "OLD NEW")]
    pub files: Vec<String>,
    /// Draw what is different between two states of the project, and list it: every sheet that changed, the board, the
    /// bill of materials and the nets, or one of these (`--view=board`).
    #[arg(long, value_enum, value_name = "VIEW", num_args = 0..=1, require_equals = true, default_missing_value = "all")]
    pub view: Option<DiffView>,
    /// The project; that of the current directory by default.
    #[arg(long, value_name = "DIR", requires = "view")]
    pub project: Option<PathBuf>,
    /// The context to build both in.
    #[arg(long, value_name = "NAME", requires = "view")]
    pub context: Option<String>,
    /// The context to build the older state in. Two contexts and no revision compare the working tree with itself.
    #[arg(long, value_name = "NAME", requires = "view")]
    pub from_context: Option<String>,
    /// The context to build the newer state in.
    #[arg(long, value_name = "NAME", requires = "view")]
    pub to_context: Option<String>,
    /// Only the sheet of this instance (`bar`).
    #[arg(long, value_name = "PATH", requires = "view")]
    pub sheet: Option<String>,
    /// Draw the two states next to each other instead of one over the other.
    #[arg(long, requires = "view")]
    pub side_by_side: bool,
    /// Where the pictures go: a directory (`out/diff` in the project by default), or a file for a single one.
    #[arg(long, value_name = "PATH", requires = "view")]
    pub out: Option<PathBuf>,
    /// Write PNG instead of SVG.
    #[arg(long, requires = "view")]
    pub png: bool,
    /// The width of a PNG in pixels.
    #[arg(long, value_name = "PIXELS", requires = "view", default_value_t = 2000)]
    pub width: u32,
    /// The arguments are those of Git's `diff.<driver>.command`.
    #[arg(long, hide = true)]
    pub git: bool,
}

#[derive(Debug, Args)]
pub struct MergeArgs {
    /// The common base, our version and their version.
    #[arg(required = true, value_name = "FILE")]
    pub files: Vec<String>,
    /// Where the result goes; standard output by default.
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    /// The arguments are those of Git's `merge.<driver>.driver` as `zap init` writes it.
    #[arg(long, hide = true)]
    pub git: bool,
    /// The result is the base of another merge: conflicts keep the text of this base.
    #[arg(long, hide = true)]
    pub base: bool,
}

#[derive(Debug, Args)]
pub struct SimulateArgs {
    /// The request; `-` for standard input.
    #[arg(default_value = "-")]
    pub request: PathBuf,
    /// The ngspice program; `ZAP_NGSPICE`, else `ngspice` on `PATH`, by default.
    #[arg(long, value_name = "PROGRAM")]
    pub ngspice: Option<PathBuf>,
    /// Seconds after which the engine is stopped.
    #[arg(long, value_name = "SECONDS", default_value_t = crate::sim::TIMEOUT.as_secs())]
    pub timeout: u64,
    /// Keep results in this directory and reuse those of equal requests.
    #[arg(long, value_name = "DIR")]
    pub cache: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct ModelArgs {
    /// The STEP file.
    pub file: PathBuf,
    /// The direction of the file's coordinates that points away from the board: `+z`, `-y`, ..
    #[arg(long, value_name = "AXIS", default_value = "+z", allow_hyphen_values = true, value_parser = parse_up,
          conflicts_with = "on")]
    pub up: zap_geom::cad::align::Up,
    /// Lay the model onto the pads of this part of a project (`j_usb`, `mcu.xtal`), which finds the direction,
    /// the turn and the position; with `--png` the board is drawn with it.
    #[arg(long, value_name = "INSTANCE")]
    pub on: Option<String>,
    /// The project of `--on`: a directory (searched upward for `zap.toml`) or a root file; the current
    /// directory by default.
    #[arg(long, value_name = "PATH", requires = "on")]
    pub project: Option<PathBuf>,
    /// Print the result as JSON.
    #[arg(long)]
    pub json: bool,
    /// Write the model itself (`zap_geom::cad::Model`: triangles, colors, planar faces) as JSON.
    #[arg(long, value_name = "FILE")]
    pub mesh: Option<PathBuf>,
    /// Render it into a PNG file; a software adapter is enough.
    #[arg(long, value_name = "FILE")]
    pub png: Option<PathBuf>,
    /// The size of the PNG in pixels, `WIDTHxHEIGHT`.
    #[arg(long, value_name = "WxH", default_value = "1600x1000", value_parser = parse_size)]
    pub size: (u32, u32),
    /// The Open CASCADE program; `ZAP_OCCT`, else `zap-occt` on `PATH`, by default.
    #[arg(long, value_name = "PROGRAM")]
    pub occt: Option<PathBuf>,
    /// Seconds after which the engine is stopped.
    #[arg(long, value_name = "SECONDS", default_value_t = crate::cad::TIMEOUT.as_secs())]
    pub timeout: u64,
    /// Keep models in this directory and reuse those of equal files; with `--on` by default where `zap`
    /// keeps what it remembers about the project.
    #[arg(long, value_name = "DIR")]
    pub cache: Option<PathBuf>,
}

/// `+z` as a direction.
fn parse_up(text: &str) -> Result<zap_geom::cad::align::Up, String> {
    zap_geom::cad::align::Up::parse(text)
        .ok_or_else(|| format!("`{text}` is not one of +x, -x, +y, -y, +z, -z"))
}

#[derive(Debug, Args)]
pub struct EditArgs {
    /// A project directory (searched upward for `zap.toml`) or a root file; the current directory by default.
    pub path: Option<PathBuf>,
    /// The address the editor protocol is served at (WebSocket at `/session`).
    #[arg(long, default_value = "127.0.0.1:7461")]
    pub listen: std::net::SocketAddr,
    /// Do not take in changes other tools make to the project files.
    #[arg(long)]
    pub no_watch: bool,
    /// The owner token (`Authorization: Bearer <token>`, or `?token=` on the WebSocket URL) instead of a random one,
    /// which is left for this user's tools in `~/.local/state/zap` (`ZAP_STATE_DIR`). With a token given here any host name is accepted unless `--allow-host`
    /// names some. For an agent make one with `zap agent start`.
    #[arg(long)]
    pub token: Option<String>,
    /// Read the owner token from the first line of standard input and write it nowhere: a command line is visible to
    /// every user of the machine, and that file to every program of this one. For programs that start the
    /// editor (`zap-control`).
    #[arg(long, conflicts_with = "token")]
    pub token_stdin: bool,
    /// A host name (or `host:port`) clients may use besides localhost, e.g. this machine's Tailscale name;
    /// repeatable.
    #[arg(long = "allow-host")]
    pub allow_hosts: Vec<String>,
    /// Serve the editor as a web app at the same address and open it in the browser. The printed links work
    /// once each.
    #[arg(long)]
    pub web: bool,
    /// Serve the web client from this directory (`trunk build` in crates/app/zap-web) instead of the
    /// built-in one.
    #[arg(long, value_name = "DIR", requires = "web")]
    pub ui: Option<PathBuf>,
    /// Only print the links, do not open a browser.
    #[arg(long, requires = "web")]
    pub no_open: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum BatchStep {
    Begin,
    End,
}

#[derive(Debug, Args)]
pub struct BatchArgs {
    #[arg(value_enum)]
    pub step: BatchStep,
    /// A project directory (searched upward for `zap.toml`) or a root file; the current directory by default.
    pub path: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct AgentArgs {
    #[command(subcommand)]
    pub command: AgentCommand,
}

#[derive(Debug, Subcommand)]
pub enum AgentCommand {
    /// Make a worktree in `.zap/agents/<name>` with the session's files, and a token for the agent; prints both.
    /// `zap mcp` run in the worktree uses the token by itself.
    Start(AgentStartArgs),
    /// Take the token back and remove the worktree. Open proposals stay.
    Stop(AgentStopArgs),
    /// Who has a token, with their rights.
    List(AgentListArgs),
}

#[derive(Debug, Args)]
pub struct AgentStartArgs {
    /// A project directory (searched upward for `zap.toml`) or a root file; the current directory by default.
    pub path: Option<PathBuf>,
    /// The agent's name in the session: a-z, 0-9, `-`, `_`.
    #[arg(long)]
    pub name: String,
    /// A file or directory of the project the agent may change (`src/power`); repeatable. All by default.
    #[arg(long = "only", value_name = "PATH")]
    pub paths: Vec<String>,
    /// The kinds of changes the agent may propose, separated by commas; all by default. Files it edits in the
    /// worktree are `text`, and `project` for `zap.toml`, `zap.lock` and `supply/`.
    #[arg(long, value_enum, value_delimiter = ',')]
    pub groups: Vec<GroupArg>,
    /// When the token ends: `30m`, `8h`, `7d`. Never by default.
    #[arg(long, value_name = "TIME", value_parser = parse_duration)]
    pub expires: Option<u64>,
    /// The agent only reads.
    #[arg(long)]
    pub read_only: bool,
}

#[derive(Debug, Args)]
pub struct AgentStopArgs {
    /// A project directory (searched upward for `zap.toml`) or a root file; the current directory by default.
    pub path: Option<PathBuf>,
    #[arg(long)]
    pub name: String,
    /// Also when the worktree has changes that are in no proposal and no branch: they are lost.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct AgentListArgs {
    /// A project directory (searched upward for `zap.toml`) or a root file; the current directory by default.
    pub path: Option<PathBuf>,
}

/// [`zap_protocol::OpGroup`] on the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum GroupArg {
    Circuit,
    Facts,
    Project,
    Annotation,
    Text,
}

impl GroupArg {
    pub fn group(self) -> zap_protocol::OpGroup {
        use zap_protocol::OpGroup;
        match self {
            GroupArg::Circuit => OpGroup::Circuit,
            GroupArg::Facts => OpGroup::Facts,
            GroupArg::Project => OpGroup::Project,
            GroupArg::Annotation => OpGroup::Annotation,
            GroupArg::Text => OpGroup::Text,
        }
    }
}

/// `30m`, `8h`, `7d` in seconds.
fn parse_duration(text: &str) -> Result<u64, String> {
    let bad = || format!("`{text}` is not a time like 30m, 8h or 7d");
    let (number, unit) = text
        .split_at_checked(text.len().saturating_sub(1))
        .ok_or_else(bad)?;
    let unit = match unit {
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return Err(bad()),
    };
    let number: u64 = number.parse().map_err(|_| bad())?;
    number.checked_mul(unit).filter(|s| *s > 0).ok_or_else(bad)
}

#[derive(Debug, Args)]
pub struct McpArgs {
    /// A project directory (searched upward for `zap.toml`) or a root file; the current directory by default.
    pub path: Option<PathBuf>,
    /// The address of a running editor server to attach to; by default the one `zap edit` runs for the
    /// project, else a server of its own is started.
    #[arg(long)]
    pub attach: Option<std::net::SocketAddr>,
    /// With a server of its own, also serve the live view, the HTTP API and MCP at this address.
    #[arg(long)]
    pub listen: Option<std::net::SocketAddr>,
    /// With a server of its own, do not take in changes other tools make to the project files.
    #[arg(long)]
    pub no_watch: bool,
    /// The token of the editor server attached to (`zap edit --token`).
    #[arg(long)]
    pub token: Option<String>,
}
