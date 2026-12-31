//! What agents can do, once for both front ends (HTTP in [`crate::api::http`], MCP in [`crate::api::mcp`]): read
//! the project, its files and findings, query the design, change text or apply operations (also as a dry
//! run or a proposal), undo, redo and draw the views. Every function works on one [`Agent`], so the person sees
//! who did what. What an agent changes becomes a proposal; once a person accepts it, it is on disk.

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use zap_base::files::LOCK;
use zap_protocol::query::FindingSummary;
use zap_protocol::rights::Level;
use zap_protocol::{
    Answer, Apply, Change, EditText, FileChange, ParticipantKind, Proposal, ProposalId, Query, Request,
    Revision, Role, TextRange,
};

use crate::api::agent::{Agent, Failure, Outcome};
use crate::api::ops::AgentOp;
use crate::api::render::{Format, Image, View};

/// The directory std is read from.
const STD: &str = "std/";
/// The largest document given whole. An offer file has hundreds of kilobytes, more than a model reads with any use.
const LARGEST: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectInfo {
    pub project: String,
    /// The root file (`src/main.zap`).
    pub root: String,
    /// The root component; operations may leave it out of instance paths.
    pub root_component: String,
    pub revision: Revision,
    /// The agent's own participant name.
    pub you: String,
    /// What the agent can do here. Its `role` is `viewer` even where it can propose, which reads like less.
    pub you_may: &'static str,
    pub participants: Vec<ParticipantInfo>,
    /// The sources and the manifest.
    pub files: Vec<FileSummary>,
    /// What else can be read: other texts of the project, and the sources of the projects it depends on.
    pub documents: Vec<FileSummary>,
    /// What can be built and ordered.
    pub contexts: Vec<String>,
    /// The one that the people in the session see. Queries are about it unless they name another.
    pub context: Option<String>,
    /// How many proposals wait for a decision ([`proposals`]).
    pub proposals: usize,
    pub findings: FindingSummary,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ParticipantInfo {
    pub name: String,
    pub role: Role,
    /// What it may do; what is over that becomes a proposal or is refused.
    #[serde(flatten)]
    pub rights: zap_protocol::Rights,
    pub kind: ParticipantKind,
    pub selection: Vec<String>,
    /// The view it looks at, or the file whose text it has in front.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<zap_protocol::ViewKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileSummary {
    pub path: String,
    pub bytes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileText {
    pub path: String,
    pub text: String,
    /// The revision the text is at; byte-range edits name it as their `base`.
    pub revision: Revision,
}

/// A text change of one file. Exactly one way: `old_text` and `new_text` (replace the one occurrence),
/// `text` (the whole new text; creates the file when it does not exist), `edits` (byte ranges against
/// `base`) or `delete`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EditRequest {
    /// The project file (`src/main.zap`).
    pub path: String,
    /// Text that occurs exactly once in the file, to be replaced by `new_text`.
    #[serde(default)]
    pub old_text: Option<String>,
    #[serde(default)]
    pub new_text: Option<String>,
    /// The complete new text of the file. What others changed since you read it is kept.
    #[serde(default)]
    pub text: Option<String>,
    /// Byte ranges (UTF-8, sorted, non-overlapping) against `base`.
    #[serde(default)]
    pub edits: Option<Vec<ByteEdit>>,
    /// The revision `edits` were made against (default: the current one). The server merges newer changes of
    /// others; where they changed the same property, your change becomes a proposal.
    #[serde(default)]
    pub base: Option<u64>,
    /// Removes the file.
    #[serde(default)]
    pub delete: bool,

    /// Do not change anything, only propose it to the people in the session.
    #[serde(default)]
    pub propose: bool,
    /// Only check: the reply has the findings the change would cause; nothing changes.
    #[serde(default)]
    pub dry_run: bool,
    /// What the change is for, in a few words (`add decoupling cap`); shown in the history.
    #[serde(default)]
    pub intent: Option<String>,
}

/// Text changes that count together or not at all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TextRequest {
    /// Any number, also several of one file.
    pub changes: Vec<TextChange>,
    /// Only check: the reply has the findings the changes would cause; nothing is proposed.
    #[serde(default)]
    pub dry_run: bool,
    /// What the change is for, in a few words (`add decoupling cap`); shown to the person who accepts it.
    #[serde(default)]
    pub intent: Option<String>,
}

/// Exactly one way: `old_text` with `new_text`, `text`, or `delete`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TextChange {
    /// The project file (`src/main.zap`).
    pub path: String,
    /// Text that occurs exactly once in the file, to be replaced by `new_text`.
    #[serde(default)]
    pub old_text: Option<String>,
    #[serde(default)]
    pub new_text: Option<String>,
    /// The whole new text; makes the file where there is none.
    #[serde(default)]
    pub text: Option<String>,
    /// Removes the file.
    #[serde(default)]
    pub delete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ByteEdit {
    pub start: u32,
    pub end: u32,
    pub insert: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ApplyRequest {
    /// One transaction (one undo step), applied in this order.
    pub operations: Vec<AgentOp>,
    /// Only check: the reply carries the findings the operations would cause; nothing changes.
    #[serde(default)]
    pub dry_run: bool,
    /// The revision you saw (default: the current one). An operation on a property someone else changed since
    /// becomes a proposal.
    #[serde(default)]
    pub base: Option<u64>,
    /// Do not change anything, only propose it to the people in the session.
    #[serde(default)]
    pub propose: bool,
    /// What the change is for, in a few words (`add decoupling cap`); shown in the history.
    #[serde(default)]
    pub intent: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RenderRequest {
    #[serde(default)]
    pub view: View,
    /// For a schematic: the instance whose sheet to draw (default: the root's).
    #[serde(default)]
    pub sheet: Option<String>,
    /// `png` over MCP and `svg` over HTTP, unless said.
    #[serde(default)]
    pub format: Option<Format>,
    /// The PNG's width in pixels (default 1600).
    #[serde(default)]
    pub width: Option<u32>,
}

pub fn project(agent: &mut Agent) -> ProjectInfo {
    agent.sync();
    let info = agent.info().cloned();
    let files = files(agent);
    let documents = documents(agent);
    let replica = agent.replica();
    let (project, root, root_component, you) = info
        .map(|i| (i.project, i.root, i.root_component, i.you.name))
        .unwrap_or_default();
    let own = replica.participants.iter().find(|p| p.name == you);
    let you_may = match own.map(|p| p.rights.level) {
        Some(Level::Read) | None => "read",
        Some(Level::Propose) => "change the design: `edit_text` sends each change as a proposal",
        Some(Level::Write) => "change the design: `edit_text` commits it",
    };
    ProjectInfo {
        project,
        root,
        root_component,
        revision: replica.revision,
        you,
        you_may,
        participants: replica
            .participants
            .iter()
            .map(|p| ParticipantInfo {
                name: p.name.clone(),
                role: p.role,
                rights: p.rights.clone(),
                kind: p.kind,
                selection: p.presence.selection.clone(),
                view: p.presence.view.clone(),
                file: p.presence.file.clone(),
            })
            .collect(),
        files,
        documents,
        contexts: replica.contexts.contexts.clone(),
        context: replica.contexts.context.clone(),
        proposals: replica.proposals.len(),
        findings: FindingSummary::of(&replica.findings),
    }
}

/// The sources and the manifest.
pub fn files(agent: &mut Agent) -> Vec<FileSummary> {
    agent.sync();
    let replica = agent.replica();
    // A document the agent has read is among the files of its replica.
    let is_source = |path: &str| !replica.documents.contains_key(path) && !path.starts_with(STD);
    replica
        .files
        .values()
        .filter(|f| is_source(&f.path))
        .map(|f| FileSummary {
            path: f.path.clone(),
            bytes: f.text.len(),
        })
        .collect()
}

/// The other texts of the project's directory and of the projects it depends on, without what tools pin in the lock.
pub fn documents(agent: &mut Agent) -> Vec<FileSummary> {
    agent.sync();
    let documents = agent.replica().documents.iter();
    documents
        .filter(|(path, _)| !path.starts_with(LOCK))
        .map(|(path, bytes)| FileSummary {
            path: path.clone(),
            bytes: usize::try_from(*bytes).unwrap_or(usize::MAX),
        })
        .collect()
}

/// The text of a source, of a document of the project, of a file of a project it depends on, or of std.
pub fn read_file(agent: &mut Agent, path: &str) -> Result<FileText, Failure> {
    agent.sync();
    if agent.replica().text(path).is_none() {
        let bytes = agent.replica().documents.get(path).copied();
        if bytes.is_some_and(|bytes| bytes > LARGEST) {
            return Err(Failure::new(
                "api.too_large",
                format!(
                    "`{path}` is data of more than {} kB; instead `query.bom` has the chosen part of each instance and `query.ready` those without one",
                    LARGEST / 1024
                ),
            ));
        }
        agent.open(path)?;
    }
    agent.has_read(path);
    let replica = agent.replica();
    let file = replica
        .files
        .get(path)
        .ok_or_else(|| Failure::new("api.unknown_file", format!("`{path}` is not a project file")))?;
    Ok(FileText {
        path: file.path.clone(),
        text: file.text.clone(),
        revision: replica.revision,
    })
}

/// Changes texts of one or more files as one proposal.
pub fn edit_text(agent: &mut Agent, request: &TextRequest) -> Result<Outcome, Failure> {
    let mut files: Vec<FileChange> = Vec::new();
    let mut bases: Vec<Revision> = Vec::new();
    for change in &request.changes {
        let (base, file) = file_change(
            agent,
            &EditRequest {
                path: change.path.clone(),
                old_text: change.old_text.clone(),
                new_text: change.new_text.clone(),
                text: change.text.clone(),
                delete: change.delete,
                ..EditRequest::default()
            },
        )?;
        bases.push(base);
        match files.iter_mut().find(|f| f.path == file.path) {
            None => files.push(file),
            Some(FileChange {
                change: Change::Edit { edits },
                ..
            }) if let Change::Edit { edits: more } = file.change => {
                edits.extend(more);
                edits.sort_by_key(|e| (e.start, e.end));
                if edits
                    .iter()
                    .zip(edits.iter().skip(1))
                    .any(|(a, b)| a.end > b.start)
                {
                    return Err(Failure::bad_request(format!(
                        "two changes of `{}` overlap; make them one",
                        file.path
                    )));
                }
            }
            Some(_) => {
                let message = format!("`{}` is made or deleted and changed in one call", file.path);
                return Err(Failure::bad_request(message));
            }
        }
    }
    let Some(base) = bases.first().copied() else {
        return Err(Failure::bad_request("no changes"));
    };
    if bases.iter().any(|b| *b != base) {
        return Err(Failure::new(
            "api.stale",
            "somebody changed one of the files since you read it: read them again, or change them one by one",
        ));
    }
    agent.look_in(files.first().map(|f| f.path.as_str()));
    agent.change(Request::EditText(EditText {
        dry_run: request.dry_run,
        intent: request.intent.clone(),
        ..EditText::new(base, files)
    }))
}
pub fn edit(agent: &mut Agent, request: &EditRequest) -> Result<Outcome, Failure> {
    let (base, file) = file_change(agent, request)?;
    agent.look_in(Some(&file.path));
    agent.change(Request::EditText(EditText {
        propose: request.propose,
        dry_run: request.dry_run,
        intent: request.intent.clone(),
        ..EditText::new(base, vec![file])
    }))
}

/// The change `request` states, and the revision it is made against.
fn file_change(agent: &mut Agent, request: &EditRequest) -> Result<(Revision, FileChange), Failure> {
    agent.sync();
    let current = agent.replica().revision;
    let text = agent.replica().text(&request.path).map(str::to_owned);
    let ways = usize::from(request.old_text.is_some())
        + usize::from(request.text.is_some())
        + usize::from(request.edits.is_some())
        + usize::from(request.delete);
    if ways != 1 || request.old_text.is_some() != request.new_text.is_some() {
        return Err(Failure::bad_request(
            "give exactly one of `old_text` with `new_text`, `text`, `edits` or `delete`",
        ));
    }
    let missing = || {
        Failure::new(
            "api.unknown_file",
            format!("`{}` is not a project file", request.path),
        )
    };
    let mut base = current;
    let change = if let (Some(old), Some(new)) = (&request.old_text, &request.new_text) {
        let text = text.ok_or_else(missing)?;
        let mut found = text.match_indices(old.as_str());
        let (start, _) = found.next().ok_or_else(|| {
            Failure::bad_request(format!("`old_text` does not occur in `{}`", request.path))
        })?;
        if old.is_empty() || found.next().is_some() {
            return Err(Failure::bad_request(format!(
                "`old_text` occurs more than once in `{}`; include more context",
                request.path
            )));
        }
        Change::Edit {
            edits: vec![range(start, start + old.len(), new)?],
        }
    } else if let Some(new) = &request.text {
        match text {
            Some(old) => {
                let (seen, length) = agent.last_read(&request.path).unwrap_or((current, old.len()));
                base = seen;
                Change::Edit {
                    edits: vec![range(0, length, new)?],
                }
            }
            None => Change::Create { text: new.clone() },
        }
    } else if let Some(edits) = &request.edits {
        base = request.base.map_or(current, Revision);
        Change::Edit {
            edits: edits
                .iter()
                .map(|e| TextRange {
                    start: e.start,
                    end: e.end,
                    insert: e.insert.clone(),
                })
                .collect(),
        }
    } else {
        text.ok_or_else(missing)?;
        Change::Delete
    };
    let file = FileChange {
        path: request.path.clone(),
        change,
    };
    Ok((base, file))
}

fn range(start: usize, end: usize, insert: &str) -> Result<TextRange, Failure> {
    let too_big = || Failure::bad_request("the file is larger than 4 GiB");
    Ok(TextRange {
        start: u32::try_from(start).map_err(|_| too_big())?,
        end: u32::try_from(end).map_err(|_| too_big())?,
        insert: insert.to_owned(),
    })
}

pub fn apply(agent: &mut Agent, request: &ApplyRequest) -> Result<Outcome, Failure> {
    if request.operations.is_empty() {
        return Err(Failure::bad_request("no operations"));
    }
    let root = agent
        .info()
        .map(|i| i.root_component.clone())
        .unwrap_or_else(|| "Main".to_owned());
    let ops = request
        .operations
        .iter()
        .map(|op| op.to_operation(&root))
        .collect::<Result<Vec<_>, _>>()?;
    let subjects = request.operations.iter().flat_map(AgentOp::subjects).collect();
    agent.look(subjects, None);
    let request = Request::Apply(Apply {
        dry_run: request.dry_run,
        base: request.base.map(Revision),
        propose: request.propose,
        intent: request.intent.clone(),
        ..Apply::new(ops)
    });
    agent.change(request)
}

/// The open proposals: changes that wait for a person to accept or reject them.
pub fn proposals(agent: &mut Agent) -> Vec<Proposal> {
    agent.sync();
    agent.replica().proposals.clone()
}

/// Takes back a proposal of the agent's own.
pub fn reject(agent: &mut Agent, proposal: ProposalId) -> Result<Outcome, Failure> {
    agent.change(Request::Reject { proposal })
}

/// Asks about the project; a question about a path shows the agent looking at it.
pub fn query(agent: &mut Agent, query: Query) -> Result<Answer, Failure> {
    let subject = match &query {
        Query::Explain { path } | Query::Inspect { path, .. } => Some(path.clone()),
        Query::Instances { prefix } | Query::Nets { prefix } | Query::Fields { prefix } => prefix.clone(),
        _ => None,
    };
    if let Some(subject) = subject.filter(|s| !s.is_empty()) {
        agent.look(vec![subject], None);
    }
    agent.query(query)
}

pub fn render(agent: &mut Agent, request: &RenderRequest, usual: Format) -> Result<Image, Failure> {
    let format = request.format.unwrap_or(usual);
    let key = request.view.key(request.sheet.as_deref());
    agent.watch(&key)?;
    agent.sync();
    agent.look(Vec::new(), Some(key.clone()));
    // Only an SVG says where its items come from.
    let sources = match (format, key.sheet()) {
        (Format::Svg, Some(sheet)) => match agent.query(Query::Sources { sheet })?.result {
            zap_protocol::QueryResult::Sources(sources) => sources,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let scene = agent
        .replica()
        .scenes
        .get(&key)
        .ok_or_else(|| Failure::new("session.unknown_view", "the view has no scene"))?;
    crate::api::render::render(scene, sources, format, request.width)
}
