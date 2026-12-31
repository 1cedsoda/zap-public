use inception::Inceptioned;
use zap_base::world::{WorldError, WorldErrorKind};

/// Why a command could not run. A broken design is never one of these: it is diagnostics and an exit code.
#[inception::error]
pub enum CliError {
    #[code("cli.io")]
    #[description("Reading or writing a file or directory failed.")]
    Io {
        path: String,
        #[caused_by(inception)]
        source: Inceptioned<std::io::Error>,
    },
    #[code("cli.project")]
    #[description("There is no project to work on.")]
    Project {
        #[caused_by(inception)]
        source: zap_build::project::ProjectError,
    },
    #[code("cli.date")]
    #[description("The date of the build is not known.")]
    Date {
        #[caused_by(inception)]
        source: crate::date::DateError,
    },
    #[code("cli.path")]
    #[description("The path cannot be addressed inside the project.")]
    Path { path: String },
    #[code("cli.world")]
    #[description("The project files could not be read into a world.")]
    World {
        #[caused_by(inception)]
        source: zap_base::world::WorldError,
    },
    #[code("cli.no_main")]
    #[description(
        "The project has no root file: create it, or name another with `main = \"src/NAME.zap\"` under `[package]` in `zap.toml`."
    )]
    NoMain { path: String },
    #[code("cli.exists")]
    #[description("The directory for the new project exists already.")]
    Exists { path: String },
    #[code("cli.name")]
    #[description("A project name is a non-empty name of ASCII letters, digits, `-` and `_`.")]
    Name { name: String },
    #[code("cli.server")]
    #[description("The editor server failed.")]
    Server {
        #[caused_by(inception)]
        source: crate::server::ServerError,
    },
    #[code("cli.token_input")]
    #[description("`--token-stdin` found no token on standard input.")]
    TokenInput { reason: String },
    #[code("cli.no_web_client")]
    #[description(
        "This zap was built without the web client: pass `--ui DIR` with the output of `trunk build` in crates/app/zap-web, or build zap with `--features embed-web`."
    )]
    NoWebClient,
    #[code("cli.ui_dir")]
    #[description(
        "The directory of `--ui` has no `index.html`; it is the output of `trunk build` in crates/app/zap-web."
    )]
    UiDir { path: String },
    #[code("cli.no_web_server")]
    #[description(
        "The project is being edited by a server that does not serve the web client; stop it, then run `zap edit --web`."
    )]
    NoWebServer { address: String },
    #[code("cli.api")]
    #[description("The agent endpoint failed.")]
    Api {
        #[caused_by(inception)]
        source: crate::api::ApiError,
    },
    #[code("cli.instance")]
    #[description("The path names no instance of the elaborated design.")]
    Instance { path: String },
    #[code("cli.supply")]
    #[description("A supply snapshot or the lock file could not be read or written.")]
    Supply {
        path: String,
        #[caused_by(inception)]
        source: zap_solvers::supply::SupplyError,
    },
    #[code("cli.supply_source")]
    #[description(
        "The supply source is not known; use `jlcpcb`, `jlcpcb-api`, `mouser`, `digikey`, `element14`, `nexar` or `snapshot:FILE`."
    )]
    SupplySource { spec: String },
    #[code("cli.supply_paused")]
    #[description(
        "The parts search of JLCPCB's website is not asked: its terms allow no commercial use and its robots.txt excludes it. Use `jlcpcb-api`, `mouser`, `digikey`, `element14` or `nexar` with a key of yours, or `snapshot:FILE`."
    )]
    SupplyPaused,
    #[code("cli.no_supply_source")]
    #[description(
        "No distributor can be asked: none has a key in the environment. `mouser` needs MOUSER_API_KEY, `digikey` \
         DIGIKEY_CLIENT_ID and DIGIKEY_CLIENT_SECRET, `element14` ELEMENT14_API_KEY, `nexar` NEXAR_CLIENT_ID and NEXAR_CLIENT_SECRET, `jlcpcb-api` \
         JLCPCB_APP_ID, JLCPCB_ACCESS_KEY and JLCPCB_SECRET_KEY; `--source snapshot:FILE` takes a recorded snapshot."
    )]
    NoSupplySource,
    #[code("cli.supply_key")]
    #[description(
        "The supply source needs a key of yours in the environment; a secret manager that runs a command with \
         a variable set puts it there without showing it."
    )]
    SupplyKey { source_name: String, missing: String },
    #[code("cli.supply_layer")]
    #[description(
        "A list of parts is imported into `shelf/NAME` or `jlcpcb_private/NAME`; the others are fetched."
    )]
    SupplyLayer { layer: String },
    #[code("cli.boards_in_context")]
    #[description("The context says how many boards parts are chosen for: `plan_quantity`.")]
    BoardsInContext { context: String },
    #[code("cli.dependency")]
    #[description("`zap.toml` names no such dependency.")]
    Dependency { name: String },
    #[code("cli.no_pins")]
    #[description("Only the board of a project, at its main file, has pinned results.")]
    NoPins { path: String },
    #[code("cli.solve_unknown")]
    #[description("The design has no part or net of this name.")]
    SolveUnknown { name: String },
    #[code("cli.no_cache")]
    #[description("There is no place for fetched packages: set `HOME`, or `ZAP_PACKAGES` to a directory.")]
    NoCache,
    #[code("cli.vendor")]
    #[description("`vendor` is a link or a file, not a directory of the project.")]
    Vendor { path: String },
    #[code("cli.no_lock")]
    #[description("The project has no `zap.lock`; run `zap lock` first.")]
    NoLock { path: String },
    #[code("cli.doc")]
    #[description("The data or the picture for a document could not be made.")]
    Doc {
        #[caused_by(inception)]
        source: crate::doc::DocError,
    },
    #[code("cli.fab")]
    #[description("The manufacturing data could not be packed.")]
    Fab {
        #[caused_by(inception)]
        source: zap_io::gerber::FabError,
    },
    #[code("cli.json")]
    #[description("A diagnostic could not be written as JSON.")]
    Json {
        #[caused_by]
        source: serde_json::Error,
    },
    #[code("cli.kicad")]
    #[description("A KiCad file could not be read.")]
    Kicad {
        path: String,
        #[caused_by(inception)]
        source: zap_io::kicad::KicadError,
    },
    #[code("cli.altium")]
    #[description("An Altium file could not be read.")]
    Altium {
        path: String,
        #[caused_by(inception)]
        source: zap_io::altium::AltiumError,
    },
    #[code("cli.altium_project")]
    #[description(
        "There is no Altium project (`.PrjPcb`), schematic (`.SchDoc`) or board (`.PcbDoc`) there."
    )]
    AltiumProject { path: String },
    #[code("cli.altium_board")]
    #[description("The project has no board of that name.")]
    AltiumBoard { name: String },
    #[code("cli.exchange")]
    #[description("An IDX file could not be read.")]
    Exchange { path: String, why: String },
    #[code("cli.no_repository")]
    #[description("The project is in no Git repository; run `git init` first.")]
    NoRepository { path: String },
    #[code("cli.git")]
    #[description("Git refused.")]
    Git { detail: String },
    #[code("cli.arguments")]
    #[description(
        "`zap diff` takes two files, with `--view` at most two revisions, `zap merge` three: the base, ours and theirs."
    )]
    Arguments { given: usize },
    #[code("cli.library")]
    #[description("The library has no answer.")]
    Library {
        #[caused_by(inception)]
        source: zap_solvers::library::LibraryError,
    },
    #[code("cli.remote")]
    #[description("A repository could not be fetched.")]
    Remote {
        #[caused_by(inception)]
        source: zap_base::world::RemoteError,
    },
    #[code("cli.library_url")]
    #[description("The address of a library leads nowhere.")]
    LibraryUrl { url: String, reason: String },
    #[code("cli.library_name")]
    #[description(
        "A source is called by small letters, digits and `_`, and not `std`, `project`, `kicad` or `zapsourcing`, which are taken."
    )]
    LibraryName { name: String },
    #[code("cli.library_unknown")]
    #[description("There is no such library. Without a folder only `kicad` and `zapsourcing` are known.")]
    LibraryUnknown { name: String },
    #[code("cli.library_taken")]
    #[description(
        "Another part has the name already. Nothing was written: rename the module that is there, then add this one."
    )]
    LibraryTaken { path: String, by: String, id: String },
    #[code("cli.library_manifest")]
    #[description("`zap.toml` cannot take the library as a dependency.")]
    LibraryManifest { reason: String },
    #[code("cli.library_date")]
    #[description("The clock of this machine does not say what day it is.")]
    LibraryDate,
    #[code("cli.import")]
    #[description("The path is no KiCad project, schematic, board, symbol library or footprint.")]
    Import { path: String },

    #[code("cli.no_server")]
    #[description("No editor server is running for the project; start `zap edit` first.")]
    NoServer { path: String },
    #[code("cli.lock_owner")]
    #[description(
        "Another process of this project writes `zap.lock`: a running editor this `zap` cannot talk to, or another command. Nothing was written."
    )]
    LockOwner { path: String },
    #[code("cli.agent")]
    #[description("The editor server refused.")]
    Agent { code: String, message: String },
    #[code("cli.agent_worktree")]
    #[description("This is the worktree of an agent; do it in the project itself.")]
    AgentWorktree { agent: String },
}

impl CliError {
    /// An I/O failure at `path`.
    #[track_caller]
    pub(crate) fn at(path: &std::path::Path, error: std::io::Error) -> CliError {
        CliError::io(path.display().to_string(), Inceptioned::new(error))
    }

    /// What failed, with the file it failed at, and below it why.
    pub(crate) fn text(&self) -> String {
        let mut text = match self.kind() {
            // What the server said; that it refused is no help.
            CliErrorKind::Agent { code, message } => format!("zap: {message} [{code}]"),
            CliErrorKind::SupplyKey { source_name, missing } => {
                format!("zap: {self} `{source_name}` misses {missing}.")
            }
            CliErrorKind::LibraryUnknown { name } => format!("zap: `{name}`: {self}"),
            CliErrorKind::LibraryTaken { path, by, id } => {
                format!("zap: `{path}` is the part `{by}` already, not `{id}`. {self}")
            }
            CliErrorKind::Io { path, .. } | CliErrorKind::NoMain { path } | CliErrorKind::Exists { path } => {
                format!("zap: `{path}`: {self}")
            }
            _ => format!("zap: {self}"),
        };
        let mut cause = std::error::Error::source(self);
        while let Some(error) = cause {
            let at = error.downcast_ref::<WorldError>().and_then(|e| match e.kind() {
                WorldErrorKind::NotFound { path }
                | WorldErrorKind::CaseMismatch { path }
                | WorldErrorKind::OutsideRoot { path }
                | WorldErrorKind::IsDirectory { path }
                | WorldErrorKind::NotUtf8 { path, .. }
                | WorldErrorKind::DuplicatePath { path }
                | WorldErrorKind::Io { path, .. } => Some(path),
                _ => None,
            });
            text.push_str("\n  because: ");
            if let Some(path) = at {
                text.push_str(&format!("`{path}`: "));
            }
            text.push_str(&error.to_string());
            cause = error.source();
        }
        text
    }
}
