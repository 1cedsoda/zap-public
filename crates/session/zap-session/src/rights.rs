//! Who may do what in a session: the one place that decides (docs 12, "Security"). Front ends only say who somebody
//! is ([`Authority`]); [`judge`] is asked by the journal for every transaction, and only it makes the [`Permit`] a
//! commit needs, so no path into the state goes around it.
//!
//! *Threat model.* What is protected: the project's files in the main working tree, and the decisions only people take.
//!
//! - *Against whom.* An agent (or a program in its place, or whoever got hold of its token) that talks to the server in
//!   any way it likes and writes anything into its own working tree; a web page or another user of the machine without
//!   a token (the front ends refuse them, `zap::api::access`).
//! - *What they must not reach.* A commit without a person; a change outside the paths and groups of the token, also not
//!   inside a proposal; accepting a proposal; another participant's identity, undo history or proposals; anything after
//!   the token ended or was revoked, open connections included; the owner token or a new token; through links in their
//!   working tree, files outside of it.
//! - *Who is trusted.* The owner token, and whoever can write the main working tree or read the owner's files: that is
//!   the participant `disk`, with the owner's rights. A process of the same user is not confined by an agent's token;
//!   confining it is the sandbox's work (docs 19, "Hosting").
//! - *What a right does not limit.* Reading. A participant with any right sees the whole project.
//!
//! Tokens are 256 random bits. The server keeps their SHA-256 only ([`TokenHash`]) and compares it in constant time.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::world::{ContentHash, MANIFEST, VPath};
use zap_lang::project::discover;
use zap_protocol::{Level, OpGroup, ParticipantId, ParticipantKind, Rights, TransactionOp};

use crate::merge::Files;

#[cfg(test)]
mod tests;

pub mod codes {
    use super::Code;

    /// A change by someone who only views.
    pub const READ_ONLY: Code = Code("session.read_only");
    /// Only a person may do this: accept a proposal, reject someone else's, trust a module.
    pub const HUMAN_ONLY: Code = Code("session.human_only");
    /// A change of a file outside the paths of the participant's rights.
    pub const PATH: Code = Code("session.path_not_allowed");
    /// An operation of a group the participant's rights leave out.
    pub const GROUP: Code = Code("session.group_not_allowed");
    /// The token has ended, was revoked or is unknown.
    pub const NO_ACCESS: Code = Code("session.no_access");
    /// Rights that cannot be given: a bad name, one that is taken, an agent that writes.
    pub const BAD_GRANT: Code = Code("session.bad_grant");

    pub const ALL: &[Code] = &[READ_ONLY, HUMAN_ONLY, PATH, GROUP, NO_ACCESS, BAD_GRANT];
}

/// Somebody who does something, with the rights they have at this moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actor {
    pub id: ParticipantId,
    pub kind: ParticipantKind,
    pub rights: Rights,
}

impl Actor {
    /// A person with every right.
    pub fn person(name: impl Into<String>) -> Actor {
        Actor {
            id: ParticipantId::new(name),
            kind: ParticipantKind::Human,
            rights: Rights::of(Level::Write),
        }
    }

    /// An agent that proposes anything.
    pub fn agent(name: impl Into<String>) -> Actor {
        Actor {
            id: ParticipantId::new(name),
            kind: ParticipantKind::Agent,
            rights: Rights::of(Level::Propose),
        }
    }

    /// The file system of the main working tree: who can write it has the owner's rights, and has used them already.
    pub fn disk() -> Actor {
        Actor {
            id: ParticipantId::disk(),
            kind: ParticipantKind::Disk,
            rights: Rights::of(Level::Write),
        }
    }

    /// The solvers of the session. They have steps of their own, so that nobody undoes a pin instead of an edit.
    pub fn solver() -> Actor {
        Actor {
            id: ParticipantId::new(ParticipantId::SOLVER),
            kind: ParticipantKind::Disk,
            rights: Rights::of(Level::Write),
        }
    }

    pub fn git() -> Actor {
        Actor {
            id: ParticipantId::git(),
            kind: ParticipantKind::Git,
            rights: Rights::of(Level::Write),
        }
    }
}

/// Leave to change the state. Only [`judge`] gives one.
#[derive(Clone, Debug)]
pub struct Permit(());

/// What [`judge`] allows.
#[derive(Clone, Debug)]
pub enum Verdict {
    Commit(Permit),
    /// Only as a proposal.
    Propose,
}

/// What somebody wants to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act<'a> {
    /// Change the state, with operations of these groups (also an undo, with those of what it takes back).
    Change(&'a BTreeSet<OpGroup>),
    /// Make somebody's proposal with operations of these groups part of the state.
    Accept(&'a BTreeSet<OpGroup>),
    /// Settle the merge Git left open, which also stages the files.
    Settle,
    /// Let a WebAssembly module run.
    Trust,
    /// Put one's name under a release.
    Approve,
    /// Run a command in somebody's window ([`zap_protocol::command::Invoke::Screen`]).
    Show,
    /// Put a file that is no source into the project. There is no proposal of one: it takes effect at once.
    AddFile(&'a str),
    /// Choose the context the session builds, for everybody.
    Build,
    /// Make the fab folder, in spite of findings or not. It is made of the design and changes nothing of it.
    Export { with_errors: bool },
    /// Drop a proposal of their own, or someone else's.
    Reject { own: bool },
}

/// Whether `actor` may do `act` at all, before anybody looks at what it changes.
pub fn admit(actor: &Actor, act: Act<'_>) -> Result<(), Diagnostic> {
    let Actor { id, kind, rights } = actor;
    let groups = match act {
        Act::Accept(_) if !kind.is_human() => {
            return Err(refused(codes::HUMAN_ONLY, "only a person accepts a proposal"));
        }
        Act::Reject { own: false } if !kind.is_human() => {
            return Err(refused(
                codes::HUMAN_ONLY,
                "only a person rejects someone else's proposal",
            ));
        }
        Act::Settle if !kind.is_human() => {
            return Err(refused(codes::HUMAN_ONLY, "only a person settles a merge"));
        }
        Act::Export { with_errors: true } if *kind == ParticipantKind::Agent => {
            return Err(refused(
                codes::HUMAN_ONLY,
                "an agent has no board made in spite of its findings: a person decides that",
            ));
        }
        Act::Trust if !kind.is_human() => {
            return Err(refused(
                codes::HUMAN_ONLY,
                "only a person lets a WebAssembly module run",
            ));
        }
        Act::Approve if !kind.is_human() => {
            return Err(refused(codes::HUMAN_ONLY, "only a person approves a release"));
        }
        Act::Change(groups) | Act::Accept(groups) => Some(groups),
        Act::Reject { .. }
        | Act::Settle
        | Act::Trust
        | Act::Approve
        | Act::Show
        | Act::AddFile(_)
        | Act::Build
        | Act::Export { .. } => None,
    };
    let needed = match act {
        Act::Change(_) | Act::Reject { own: true } | Act::Show | Act::Export { with_errors: false } => {
            Level::Propose
        }
        Act::Accept(_)
        | Act::Reject { own: false }
        | Act::Settle
        | Act::Trust
        | Act::Approve
        | Act::AddFile(_)
        | Act::Build
        | Act::Export { with_errors: true } => Level::Write,
    };
    if rights.level < needed {
        let why = match rights.level {
            Level::Read => format!("`{id}` views this session and cannot change it"),
            _ => format!("`{id}` may only propose; who writes decides"),
        };
        return Err(refused(codes::READ_ONLY, why));
    }
    if let Act::AddFile(path) = act
        && !rights.covers(path)
    {
        return Err(refused(
            codes::PATH,
            format!("`{id}` has no right to change `{path}`"),
        ));
    }
    match groups.and_then(|g| g.iter().find(|g| !rights.allows(**g))) {
        Some(group) => Err(refused(
            codes::GROUP,
            format!(
                "`{id}` has no right to operations of the group `{}`",
                group.name()
            ),
        )),
        None => Ok(()),
    }
}

/// Whether `actor` may do `act`, which makes `after` of the files `before`, and whether that is a commit.
pub fn judge(actor: &Actor, act: Act<'_>, before: &Files, after: &Files) -> Result<Verdict, Diagnostic> {
    admit(actor, act)?;
    if let Some(path) = changed(before, after).find(|p| !actor.rights.covers(p)) {
        return Err(refused(
            codes::PATH,
            format!("`{}` has no right to change `{path}`", actor.id),
        )
        .with_path(path.clone()));
    }
    let commits = match actor.kind {
        ParticipantKind::Human => true,
        // No token makes an agent write; an agent that says it may does not either.
        ParticipantKind::Agent => false,
        // The change is made already, by somebody with the owner's rights.
        ParticipantKind::Disk | ParticipantKind::Git => true,
        ParticipantKind::Cli => !is_for_people(before, after),
    };
    Ok(if commits && actor.rights.level == Level::Write {
        Verdict::Commit(Permit(()))
    } else {
        Verdict::Propose
    })
}

fn refused(code: Code, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, Span::DETACHED, message.into())
}

fn changed<'a>(before: &'a Files, after: &'a Files) -> impl Iterator<Item = &'a String> {
    before
        .keys()
        .chain(after.keys().filter(|p| !before.contains_key(*p)))
        .filter(|p| before.get(*p) != after.get(*p))
}

/// The groups `ops` need. The manifest, the lock and the supply data are [`OpGroup::Project`] also as text.
pub fn groups_of(ops: &[TransactionOp]) -> BTreeSet<OpGroup> {
    ops.iter()
        .map(|op| match op {
            TransactionOp::Operation(op) => op.group(),
            TransactionOp::EditText(file) => group_of_file(&file.path),
            TransactionOp::AddPart(_) => OpGroup::Project,
        })
        .collect()
}

/// [`judge`] of files that only the adapter writes, by their names (project-relative).
pub fn judge_files<'a>(
    actor: &Actor,
    act: Act<'_>,
    files: impl IntoIterator<Item = &'a str>,
) -> Result<Verdict, Diagnostic> {
    let after = files.into_iter().map(|file| (file.to_owned(), Arc::from("")));
    judge(actor, act, &Files::new(), &after.collect())
}

/// The group a change of the text of `path` belongs to.
pub fn group_of_file(path: &str) -> OpGroup {
    if path == MANIFEST || discover::is_project_data(path) {
        OpGroup::Project
    } else {
        OpGroup::Text
    }
}

/// Whether the change touches what only people decide: the `[trust]` of the manifest, and waivers. No rule tells its
/// class yet, so every new or changed waiver counts as one of class "safety".
fn is_for_people(before: &Files, after: &Files) -> bool {
    changed(before, after).any(|path| {
        let text = |files: &Files| files.get(path).map(|t| t.to_string()).unwrap_or_default();
        let (old, new) = (text(before), text(after));
        if path == MANIFEST {
            return !zap_lang::project::same_entry(&old, &new, "trust");
        }
        let mut known = waivers(&old);
        waivers(&new).into_iter().any(|waiver| {
            let at = known.iter().position(|k| *k == waiver);
            at.map(|at| known.remove(at)).is_none()
        })
    })
}

/// The waivers of a source: from each word `waive` to the end of its arguments, or of the line when it has none (an
/// import).
fn waivers(text: &str) -> Vec<&str> {
    const WORD: &str = "waive";
    let is_name = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(WORD)
        .filter_map(|(at, _)| {
            let rest = text.get(at..)?;
            let tail = rest.get(WORD.len()..)?;
            if text.get(..at)?.ends_with(is_name) || tail.starts_with(is_name) {
                return None;
            }
            let mut end = rest.find('\n').unwrap_or(rest.len());
            if tail.trim_start().starts_with('(') {
                let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
                end = rest
                    .char_indices()
                    .find(|(_, c)| {
                        match c {
                            _ if escaped => escaped = false,
                            '\\' if quoted => escaped = true,
                            '"' => quoted = !quoted,
                            '(' if !quoted => depth += 1,
                            ')' if !quoted => {
                                depth = depth.saturating_sub(1);
                                return depth == 0;
                            }
                            _ => {}
                        }
                        false
                    })
                    .map_or(rest.len(), |(i, _)| i + 1)
                    .max(end);
            }
            rest.get(..end)
        })
        .collect()
}

/// The SHA-256 of a token: what the server keeps of it.
#[derive(Clone, Copy, Debug)]
pub struct TokenHash(ContentHash);

impl TokenHash {
    pub fn of(token: &str) -> TokenHash {
        TokenHash(ContentHash::of(token.as_bytes()))
    }

    /// Reads what `Display` wrote.
    pub fn parse(text: &str) -> Option<TokenHash> {
        ContentHash::parse_hex(text).ok().map(TokenHash)
    }

    /// Compares every byte whatever the first ones are: the time tells nothing about how much of a guess is right.
    pub fn matches(&self, other: &TokenHash) -> bool {
        let differing = self
            .0
            .as_bytes()
            .iter()
            .zip(other.0.as_bytes())
            .fold(0u8, |acc, (a, b)| std::hint::black_box(acc | (a ^ b)));
        differing == 0
    }
}

impl PartialEq for TokenHash {
    fn eq(&self, other: &TokenHash) -> bool {
        self.matches(other)
    }
}

impl Eq for TokenHash {}

impl std::fmt::Display for TokenHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// How a connection was let in, as the front end found out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Authority {
    /// The owner of the server: says itself who it is, a person, a command or an agent.
    Owner,
    /// Whoever the token with this hash was made for.
    Token(TokenHash),
}

/// A participant with a token of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub id: ParticipantId,
    pub kind: ParticipantKind,
    pub rights: Rights,
}

/// The participants with tokens of their own.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    grants: BTreeMap<ParticipantId, (TokenHash, Grant)>,
    /// Seconds since 1970, as the adapter told last. Never goes back: a clock set back must not revive a token.
    now: u64,
}

/// The longest name of a participant with a token.
const MAX_NAME: usize = 32;

impl Registry {
    pub fn set_time(&mut self, now: u64) {
        self.now = self.now.max(now);
    }

    /// Lets the holder of the token with `hash` in as `grant`.
    pub fn issue(&mut self, grant: Grant, hash: TokenHash) -> Result<(), Diagnostic> {
        let bad = |why: String| Err(refused(codes::BAD_GRANT, why));
        let Grant { id, kind, rights } = &grant;
        if !is_name(&id.0) {
            return bad(format!(
                "`{id}` is no name for a participant: 1 to {MAX_NAME} of a-z, 0-9, `-` and `_`, a letter or digit first"
            ));
        }
        if ParticipantId::is_reserved(&id.0) {
            return bad(format!("the name `{id}` is reserved"));
        }
        // The name of one that ended is free again; its token stays worthless.
        let taken = self
            .grants
            .get(id)
            .is_some_and(|(_, old)| !old.rights.is_expired(self.now));
        if taken {
            return bad(format!("there is a participant `{id}` already"));
        }
        match kind {
            ParticipantKind::Human => {}
            ParticipantKind::Agent if rights.level <= Level::Propose => {}
            ParticipantKind::Agent => return bad("an agent may at most propose".to_owned()),
            _ => return bad("only people and agents have tokens".to_owned()),
        }
        for path in rights.paths.iter().flatten() {
            if VPath::new(path).is_ok_and(|p| p.to_string() == *path && !path.is_empty()) {
                continue;
            }
            return bad(format!("`{path}` is no path in the project"));
        }
        if rights.paths.as_ref().is_some_and(BTreeSet::is_empty)
            || rights.groups.as_ref().is_some_and(BTreeSet::is_empty)
        {
            return bad("rights limited to no path or no group are none: give `read`".to_owned());
        }
        if rights.is_expired(self.now) {
            return bad("the rights have ended already".to_owned());
        }
        self.grants.insert(id.clone(), (hash, grant));
        Ok(())
    }

    /// Takes the rights away. `false` when there were none.
    pub fn revoke(&mut self, id: &ParticipantId) -> bool {
        self.grants.remove(id).is_some()
    }

    /// Whom the token with `hash` was made for, unless its rights ended.
    pub fn find(&self, hash: &TokenHash) -> Option<&Grant> {
        // Every entry is compared, so the time does not tell which one was close.
        self.grants
            .values()
            .fold(
                None,
                |found, (known, grant)| {
                    if known.matches(hash) { Some(grant) } else { found }
                },
            )
            .filter(|grant| !grant.rights.is_expired(self.now))
    }

    /// The rights of a participant, unless they ended.
    pub fn get(&self, id: &ParticipantId) -> Option<&Grant> {
        let (_, grant) = self.grants.get(id)?;
        (!grant.rights.is_expired(self.now)).then_some(grant)
    }

    /// When the next rights end, in seconds since 1970.
    pub fn next_end(&self) -> Option<u64> {
        let ends = self.grants.values().filter_map(|(_, grant)| grant.rights.expires);
        ends.filter(|end| *end > self.now).min()
    }
    /// Whether the name belongs to the holder of a token, also of one that ended.
    pub fn owns(&self, name: &str) -> bool {
        self.grants.contains_key(&ParticipantId::new(name))
    }

    /// Everybody with a token, in name order.
    pub fn all(&self) -> impl Iterator<Item = (&TokenHash, &Grant)> {
        self.grants.values().map(|(hash, grant)| (hash, grant))
    }
}

/// Names become directories (`.zap/agents/<name>`) and must not pass for another one, so few characters are allowed.
pub fn is_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    name.len() <= MAX_NAME
        && name.starts_with(plain)
        && name.chars().all(|c| plain(c) || c == '-' || c == '_')
}
