//! `zap q` and `zap command`: the registries on the command line. Every entry is a subcommand with its arguments as
//! options, made from the registry (`crate::api::registry`).

use std::fmt::Write as _;
use std::io::Write;
use std::path::PathBuf;

use clap::{Arg, ArgAction, ArgMatches, Command, FromArgMatches, Subcommand};
use serde::Serialize;
use zap_base::world::{VPath, World};
use zap_client::drawing::copy_path;
use zap_protocol::command::Invoke;
use zap_protocol::registry::{ArgKind, ArgSpec, Args};
use zap_protocol::where_used::WhereUsed;
use zap_protocol::{Answer, CommandId, FileData, Query, QueryResult, Request, Revision, Role};
use zap_session::editor::{DocumentQuestion, ModelQuestion, codes};

use crate::api::registry::{self, Called, Entry};
use crate::cli::error::CliError;
use crate::cli::report::write_all;
use crate::cli::{Env, attach, commands, project, test};
use crate::doc::Desk;
use crate::server::documents;
use crate::sim::{Settings, Simulation};

/// The option that names the project; no argument of a registry entry has this name.
const PROJECT: &str = "project";
const JSON: &str = "json";
const CONTEXT: &str = "context";

/// An entry of a registry with its arguments, as text.
#[derive(Clone, Debug)]
pub struct Call {
    pub name: String,
    pub args: Args,
    pub project: Option<PathBuf>,
    pub json: bool,
    /// The context a query is about that has no such argument itself; `None` for the one of the session, or the project's
    /// default.
    pub context: Option<String>,
}

fn options(args: &[ArgSpec]) -> Vec<Arg> {
    let own = args.iter().map(|spec| {
        let arg = Arg::new(spec.name)
            .long(spec.name)
            .help(spec.doc.trim())
            .required(spec.required);
        match spec.kind {
            ArgKind::Flag => arg.action(ArgAction::SetTrue),
            _ => arg.value_name(match spec.kind {
                ArgKind::Text | ArgKind::Flag => "TEXT",
                ArgKind::OneOf(_) => "WORD",
                ArgKind::Length => "LENGTH",
                ArgKind::Path => "PATH",
                ArgKind::Paths => "PATH,..",
                ArgKind::Texts => "TEXT,..",
                ArgKind::Int => "NUMBER",
                ArgKind::End => "PIN|X,Y",
                ArgKind::Ends => "PIN|X,Y ..",
                ArgKind::Legs => "X,Y[>LAYER] ..",
            }),
        }
    });
    let project = Arg::new(PROJECT)
        .long(PROJECT)
        .value_name("DIR")
        .value_parser(clap::value_parser!(PathBuf))
        .help("A project directory or root file; the current directory by default");
    let json = Arg::new(JSON)
        .long(JSON)
        .action(ArgAction::SetTrue)
        .help("Print the whole answer as JSON");
    own.chain([project, json]).collect()
}

/// With `more` beside its own arguments, unless it has one of that name.
fn subcommand(entry: Entry, more: Option<Arg>) -> Command {
    let more = more.filter(|arg| entry.args.iter().all(|own| arg.get_id() != own.name));
    let options = options(&entry.args).into_iter().chain(more);
    Command::new(entry.name).about(entry.doc).args(options)
}

fn call(name: &str, specs: &[ArgSpec], matches: &ArgMatches) -> Call {
    let mut args = Args::new();
    for spec in specs {
        match spec.kind {
            ArgKind::Flag if matches.get_flag(spec.name) => {
                args.insert(spec.name.to_owned(), true.into());
            }
            ArgKind::Flag => {}
            _ => {
                if let Some(text) = matches.get_one::<String>(spec.name) {
                    args.insert(spec.name.to_owned(), text.as_str().into());
                }
            }
        }
    }
    Call {
        name: name.to_owned(),
        args,
        project: matches.get_one::<PathBuf>(PROJECT).cloned(),
        json: matches.get_flag(JSON),
        // Commands go to the running session and have no such option.
        context: match specs.iter().any(|spec| spec.name == CONTEXT) {
            true => None,
            false => matches.try_get_one::<String>(CONTEXT).ok().flatten().cloned(),
        },
    }
}

fn read(mut entries: impl Iterator<Item = Entry>, matches: &ArgMatches) -> Result<Call, clap::Error> {
    let missing = || clap::Error::new(clap::error::ErrorKind::MissingSubcommand);
    let (name, matches) = matches.subcommand().ok_or_else(missing)?;
    let entry = entries.find(|e| e.name == name).ok_or_else(missing)?;
    Ok(call(name, &entry.args, matches))
}

/// `zap import drawing`: the arguments of `design.import_drawing` with a file from anywhere instead of one of the project.
#[derive(Clone, Debug)]
pub struct DrawingCall {
    pub file: PathBuf,
    pub call: Call,
}

const FILE: &str = "file";

/// The arguments of the command without the file's path in the project.
fn drawing_args() -> Vec<ArgSpec> {
    let mut args = CommandId::ImportDrawing.spec().call_args();
    args.retain(|spec| spec.name != "path");
    args
}

impl FromArgMatches for DrawingCall {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let missing = || clap::Error::new(clap::error::ErrorKind::MissingRequiredArgument);
        Ok(DrawingCall {
            file: matches.get_one::<PathBuf>(FILE).cloned().ok_or_else(missing)?,
            call: call(CommandId::ImportDrawing.id(), &drawing_args(), matches),
        })
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        *self = DrawingCall::from_arg_matches(matches)?;
        Ok(())
    }
}

impl clap::Args for DrawingCall {
    fn augment_args(command: Command) -> Command {
        let file = Arg::new(FILE)
            .value_name("FILE")
            .value_parser(clap::value_parser!(PathBuf))
            .required(true)
            .help("The DXF or SVG file; one from outside the project is copied into its `assets/`");
        command.arg(file).args(options(&drawing_args()))
    }

    fn augment_args_for_update(command: Command) -> Command {
        DrawingCall::augment_args(command)
    }
}

fn context() -> Arg {
    Arg::new(CONTEXT).long(CONTEXT).value_name("NAME").help(
        "The context to build in; by default the one the running editor shows, else the project's default",
    )
}

/// Makes a clap subcommand of every entry of a registry.
macro_rules! registry_calls {
    ($($(#[doc = $doc:literal])+ $name:ident = $entries:path $(, $more:path)?;)+) => {$(
        $(#[doc = $doc])+
        #[derive(Clone, Debug)]
        pub struct $name(pub Call);

        impl FromArgMatches for $name {
            fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
                read($entries(), matches).map($name)
            }

            fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
                *self = $name::from_arg_matches(matches)?;
                Ok(())
            }
        }

        impl Subcommand for $name {
            fn augment_subcommands(command: Command) -> Command {
                command
                    .subcommand_required(true)
                    .arg_required_else_help(true)
                    .subcommands($entries().map(|entry| subcommand(entry, [$($more())?].into_iter().next())))
            }

            fn augment_subcommands_for_update(command: Command) -> Command {
                $name::augment_subcommands(command)
            }

            fn has_subcommand(name: &str) -> bool {
                $entries().any(|entry| entry.name == name)
            }
        }
    )+};
}

registry_calls! {
    /// A query of the registry.
    QueryCall = registry::queries, context;
    /// A command of the registry.
    CommandCall = registry::commands;
}

pub(super) fn json<T: Serialize>(value: &T) -> Result<String, CliError> {
    serde_json::to_string_pretty(value)
        .map(|text| format!("{text}\n"))
        .map_err(|e| CliError::json(e))
}

/// `zap q`: from the running session, else from a build of the files on disk.
pub fn query(call: &Call, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, call.project.as_deref())?;
    let context = call.context.as_deref();
    let answer = match attach::running(&project.dir, Role::Viewer, err)? {
        // The session answers about the context it shows.
        Some(seat) if context.is_none() => registry::query(&mut seat.agent(), &call.name, &call.args)?,
        seat => {
            let query = Query::read(&call.name, &call.args).map_err(crate::api::Failure::from)?;
            let settings = Settings::from_process().in_project(&project.dir);
            let engine = Simulation::new(&settings).engine_of_tests();
            let code = crate::code::for_build([]);
            let context = context.or(query.context());
            let run = commands::open_session(project, env, context, code, seat.as_ref())?;
            let result = match &query {
                Query::Model { path, on, shape } => {
                    model(&run, path, on.as_deref(), shape.unwrap_or_default())
                }
                query if query.is_of_document() => document(&run, query),
                Query::Ready { .. } => super::ready::of(&run),
                _ => zap_session::editor::query::answer(&run.build, &query, Some(&engine))
                    .map_err(|no| (no.code.to_owned(), no.message)),
            };
            let result = result.map_err(|(code, message)| CliError::agent(code, message))?;
            Answer {
                revision: Revision(0),
                current: true,
                result,
            }
        }
    };
    if call.json {
        write_all(out, &json(&answer)?)?;
    } else {
        write_all(out, &plain(&answer.result)?)?;
    }
    Ok(0)
}

/// The answer to a question about a Typst document, laid out as the editor does.
fn document<W: World>(run: &commands::Run<W>, query: &Query) -> Result<QueryResult, (String, String)> {
    let question = DocumentQuestion {
        query: query.clone(),
        build: Some(run.build.clone()),
        texts: Default::default(),
        date: run.build.date(),
    };
    Desk::new(Some(run.project.dir.clone())).answer(&question)
}

/// The answer to [`Query::Model`], which reads a file and runs the CAD kernel.
fn model<W: World>(
    run: &commands::Run<W>,
    path: &str,
    on: Option<&str>,
    shape: bool,
) -> Result<QueryResult, (String, String)> {
    let owned = |(code, message): (&str, String)| (code.to_owned(), message);
    let unreadable = |why| owned((codes::UNREADABLE, format!("`{path}`: {why}")));
    let source = run.build.options().models.clone();
    let source =
        source.ok_or_else(|| owned((codes::NO_MODELS, "nobody imports STEP files here".to_owned())))?;
    let file = VPath::new(path).map_err(|_| unreadable("it is not a file of the project".to_owned()))?;
    let step = documents::bytes(&run.project.dir, file.as_str(), documents::MAX_MODEL_BYTES);
    let step = step.map_err(unreadable)?;
    let question = ModelQuestion::new(&run.build, file.to_string(), on, shape, source).map_err(owned)?;
    let question = match on {
        Some(_) => question.on_board(&run.build.layout().board),
        None => question,
    };
    question.answer(&step).map(QueryResult::Model)
}

/// An answer for people: a text as it is, a list with one item in a line.
fn plain(result: &QueryResult) -> Result<String, CliError> {
    if let Some(text) = test::plain_result(result) {
        return Ok(text);
    }
    let text = match result {
        QueryResult::Ready(report) => super::ready::text(report),
        QueryResult::WhereUsed(found) => where_used(found),
        QueryResult::Netlist(text) | QueryResult::ManifestSchema(text) => text.clone(),
        other => {
            let value = serde_json::to_value(other).map_err(|e| CliError::json(e))?;
            match value.get("items") {
                Some(serde_json::Value::Array(items)) => {
                    items.iter().map(|item| format!("{item}\n")).collect::<String>()
                }
                Some(item) => return json(item),
                None => String::new(),
            }
        }
    };
    Ok(match text.ends_with('\n') || text.is_empty() {
        true => text,
        false => format!("{text}\n"),
    })
}

/// A line for each design, and one for each place in it.
fn where_used(found: &WhereUsed) -> String {
    let mut text = String::new();
    for design in &found.designs {
        let project = design.project.as_deref().unwrap_or("this project");
        let context = design
            .context
            .as_deref()
            .map_or_else(String::new, |c| format!(", context {c}"));
        let _ = writeln!(text, "{project}: {}{context}", design.root);
        for of in &design.uses {
            let part = of
                .part
                .as_deref()
                .map_or_else(String::new, |p| format!(", bought as {p}"));
            let fitted = if of.fitted { "" } else { ", not fitted" };
            let _ = writeln!(text, "  {}: {}{part}{fitted}", of.path, of.component);
        }
    }
    if found.designs.is_empty() {
        text.push_str("no design uses it\n");
    }
    for design in &found.unread {
        let _ = writeln!(text, "not looked into, it has errors: {design}");
    }
    text
}
/// `zap command`: in the running session, else on the files on disk.
pub fn command(call: &Call, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, call.project.as_deref())?;
    let edits = CommandId::from_id(&call.name).is_some_and(|c| c.spec().invoke == Invoke::Edit);
    if edits {
        crate::cli::edit::not_in_a_tree(&project.dir)?;
    }
    let seat = attach::session(&project, env, Role::Writer, err)?;
    let called = registry::command(&mut seat.agent(), &call.name, &call.args)?;
    print(&called, call.json, out)
}

/// `zap import drawing`: puts the file into the project unless it is there, then runs `design.import_drawing`.
pub fn drawing(
    drawing: &DrawingCall,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let DrawingCall { file, call } = drawing;
    let file = env.resolve(Some(file));
    let project = project::open(env, call.project.as_deref())?;
    crate::cli::edit::not_in_a_tree(&project.dir)?;
    let real = std::fs::canonicalize(&file).map_err(|e| CliError::at(&file, e))?;
    let dir = std::fs::canonicalize(&project.dir).map_err(|e| CliError::at(&project.dir, e))?;
    let seat = attach::session(&project, env, Role::Writer, err)?;
    let mut agent = seat.agent();
    let path = match real.strip_prefix(&dir) {
        Ok(inside) => {
            let parts = inside.iter().map(|part| part.to_string_lossy());
            parts.collect::<Vec<_>>().join("/")
        }
        Err(_) => {
            let path = copy_path(&real.file_name().unwrap_or_default().to_string_lossy());
            let data = std::fs::read(&real).map_err(|e| CliError::at(&file, e))?;
            // The same file again is the one that is there.
            if std::fs::read(dir.join(&path)).ok().as_ref() != Some(&data) {
                agent.change(Request::AddFile {
                    path: path.clone(),
                    data: FileData(data),
                })?;
                write_all(err, &format!("copied {} to {path}\n", file.display()))?;
            }
            path
        }
    };
    let mut args = call.args.clone();
    args.insert("path".to_owned(), path.into());
    let called = registry::command(&mut agent, &call.name, &args)?;
    print(&called, call.json, out)
}

fn print(called: &Called, as_json: bool, out: &mut dyn Write) -> Result<u8, CliError> {
    if as_json {
        write_all(out, &json(called)?)?;
        return Ok(0);
    }
    let text = match called {
        Called::Answer(answer) => plain(&answer.result)?,
        Called::Changed(outcome) => match outcome.proposal {
            Some(id) => format!("proposed as {}\n", id.0),
            None => outcome
                .changed_files
                .iter()
                .map(|file| format!("changed {file}\n"))
                .collect(),
        },
        Called::Shown { .. } => String::new(),
    };
    write_all(out, &text)?;
    Ok(0)
}
