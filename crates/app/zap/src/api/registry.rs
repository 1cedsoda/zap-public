//! The two registries ([`zap_protocol::query::QUERIES`], [`zap_protocol::CommandId`]) for a participant of the session.
//! MCP runs every entry by its id ([`run`]), HTTP makes a route of it, the command line a subcommand, all from here: none
//! of them has a table of its own (docs 12, "Interfaces: API and MCP").

use serde::Serialize;
use serde_json::{Value, json};
use zap_protocol::command::{Invoke, text};
use zap_protocol::query::QUERIES;
use zap_protocol::registry::{ArgSpec, Args, RegistryError, input_schema};
use zap_protocol::{Answer, CommandId, Query, Request, Revision};

use crate::api::agent::{Agent, Failure, Outcome};
use crate::api::calls;

/// What a command gave back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Called {
    /// It asked a query.
    Answer(Box<Answer>),
    /// It changed the design, or proposed to.
    Changed(Outcome),
    /// Somebody's editor ran it.
    Shown { shown: bool, revision: Revision },
}

impl From<RegistryError> for Failure {
    fn from(error: RegistryError) -> Failure {
        Failure::new(error.code(), error.message())
    }
}

/// Asks the query `name`.
pub fn query(agent: &mut Agent, name: &str, args: &Args) -> Result<Answer, Failure> {
    calls::query(agent, Query::read(name, args)?)
}

/// Runs the command `id` as `agent`.
pub fn command(agent: &mut Agent, id: &str, args: &Args) -> Result<Called, Failure> {
    let (command, mut args) = CommandId::read(id, args)?;
    match command.spec().invoke {
        Invoke::Query(name) => query(agent, name, &args).map(|answer| Called::Answer(Box::new(answer))),
        Invoke::Edit => agent.perform(command, &args).map(Called::Changed),
        Invoke::Screen => {
            let to = text(&args, "to").map(str::to_owned);
            args.remove("to");
            let request = Request::Command {
                command: id.to_owned(),
                args,
                to,
            };
            agent.change(request).map(|outcome| Called::Shown {
                shown: true,
                revision: outcome.revision,
            })
        }
    }
}

/// One entry as the interfaces describe it.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Its name over all entries (`query.nets`, `command.edit.undo`), for [`run`].
    pub id: String,
    /// Its name in the registry.
    pub name: &'static str,
    pub doc: String,
    pub args: Vec<ArgSpec>,
}

impl Entry {
    pub fn input(&self) -> serde_json::Map<String, Value> {
        input_schema(&self.args)
    }
}

pub fn queries() -> impl Iterator<Item = Entry> {
    QUERIES.iter().map(|q| Entry {
        id: format!("query.{}", q.name),
        name: q.name,
        doc: q.doc.split_whitespace().collect::<Vec<_>>().join(" "),
        args: q.args.to_vec(),
    })
}

pub fn commands() -> impl Iterator<Item = Entry> {
    CommandId::ALL.into_iter().map(|command| {
        let spec = command.spec();
        let what = match spec.invoke {
            Invoke::Query(name) => format!("as `query.{name}`"),
            Invoke::Edit => "changes the design".to_owned(),
            Invoke::Screen => "in a person's editor".to_owned(),
        };
        Entry {
            id: format!("command.{}", spec.id),
            name: spec.id,
            doc: format!("{} ({what})", spec.label),
            args: spec.call_args(),
        }
    })
}

/// Runs the entry `id` ([`Entry::id`]).
pub fn run(agent: &mut Agent, id: &str, args: &Args) -> Result<Called, Failure> {
    match id.split_once('.') {
        Some(("query", name)) => query(agent, name, args).map(|answer| Called::Answer(Box::new(answer))),
        Some(("command", id)) => command(agent, id, args),
        _ => Err(Failure::new(
            "registry.unknown",
            format!("there is no `{id}`: `find_tool` names what there is"),
        )),
    }
}

/// How many entries [`find`] describes.
const FOUND: usize = 8;

/// The entry whose id is among `words`, then those that have the most of them in their name or description; without
/// words the ids of all.
pub fn find(words: &str) -> Value {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    let all = queries().chain(commands());
    if words.is_empty() {
        return json!({ "ids": all.map(|entry| entry.id).collect::<Vec<_>>() });
    }
    let mut found: Vec<((bool, usize, usize), Entry)> = all
        .filter_map(|entry| {
            let (id, doc) = (entry.id.to_lowercase(), entry.doc.to_lowercase());
            let named = words.iter().filter(|w| id.contains(*w)).count();
            let told = words
                .iter()
                .filter(|w| id.contains(*w) || doc.contains(*w))
                .count();
            (told > 0).then_some(((words.contains(&id), told, named), entry))
        })
        .collect();
    // Stable: in the order of the registries among equals.
    found.sort_by_key(|(fit, _)| std::cmp::Reverse(*fit));
    let count = found.len();
    let tools = found.into_iter().take(FOUND).map(|(_, entry)| {
        json!({ "id": entry.id, "description": entry.doc, "arguments": entry.input()["properties"] })
    });
    json!({ "tools": tools.collect::<Vec<_>>(), "found": count })
}
/// The queries with the schemas of their arguments and results, for `GET /q`.
pub fn query_list() -> Value {
    let entries = queries().zip(QUERIES).map(|(entry, spec)| {
        json!({
            "name": entry.name,
            "description": entry.doc,
            "arguments": entry.input(),
            "result": (spec.result)(),
        })
    });
    entries.collect()
}

/// The commands with the schemas of their arguments, for `GET /command`.
pub fn command_list() -> Value {
    let entries = commands()
        .map(|entry| json!({ "id": entry.name, "description": entry.doc, "arguments": entry.input() }));
    entries.collect()
}
