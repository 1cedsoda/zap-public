//! The working trees of agents (docs 12, "Agents in the session"): second peers beside the project's directory. What
//! an agent changes in its tree is one proposal that follows the tree; what is decided in the session goes back into
//! the files the agent has not touched.
//!
//! For every file the session remembers `base`, the text it last agreed on with the tree. A file whose text is
//! another one is the agent's change. When the proposal is gone, the tree's text becomes the base: the state has it
//! (accepted), or a person refused it. A refused text stays in the tree, where the agent may go on with it, and only
//! what it changes from there is proposed next.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::world::VPath;
use zap_lang::project::discover;
use zap_protocol::ProposalId;

use super::{Editor, FileWrite, Output};
use crate::merge::Files;
use crate::ops::ParticipantId;
use crate::rights::{Actor, Grant, TokenHash, codes, group_of_file};

/// A change in an agent's tree that is not part of its proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// Empty when it is about the proposal as a whole.
    pub path: String,
    pub code: String,
    pub message: String,
}

/// What the agent of a tree can know about its changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeerStatus {
    /// The proposal that holds them.
    pub proposal: Option<ProposalId>,
    pub refused: Vec<Refusal>,
}

/// What of an agent's tree has to be remembered over a restart of the server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeerBase {
    /// The texts last agreed on with the tree.
    pub files: BTreeMap<String, String>,
    /// Of those the ones a person refused: the session does not write over them.
    pub held: BTreeSet<String>,
}

/// A participant with a token, and its working tree if it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remembered {
    pub hash: TokenHash,
    pub grant: Grant,
    pub tree: Option<PeerBase>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Peer {
    base: PeerBase,
    /// The texts of the tree now.
    text: BTreeMap<String, String>,
    /// Files the adapter could not read, with the reason. Their text counts as unchanged.
    unread: BTreeMap<String, String>,
    status: PeerStatus,
    /// What the adapter was told last.
    told: Option<PeerStatus>,
}

/// Whether `path` is a file agents and the session exchange: what a session loads, outside of directories a walk over
/// the project leaves out.
fn is_shared(path: &str) -> bool {
    VPath::new(path).is_ok_and(|p| p.to_string() == path) && discover::is_loaded(path) && is_reachable(path)
}

/// Whether a walk over the project gets to the file `path`: no directory above it is hidden or holds output.
pub(super) fn is_reachable(path: &str) -> bool {
    path.rsplit_once('/')
        .is_none_or(|(dirs, _)| !dirs.split('/').any(discover::skips_dir))
}

fn files_of(texts: &BTreeMap<String, String>, paths: &BTreeSet<String>) -> Files {
    paths
        .iter()
        .filter_map(|p| Some((p.clone(), Arc::from(texts.get(p)?.as_str()))))
        .collect()
}

impl Peer {
    fn changed(&self) -> BTreeSet<String> {
        self.base
            .files
            .keys()
            .chain(self.text.keys())
            .filter(|p| self.base.files.get(*p) != self.text.get(*p))
            .cloned()
            .collect()
    }

    /// Makes the tree's text of `path` the one agreed on.
    fn agree(&mut self, path: &str) {
        match self.text.get(path) {
            Some(text) => self.base.files.insert(path.to_owned(), text.clone()),
            None => self.base.files.remove(path),
        };
    }
}

impl Editor {
    /// The files an agent's working tree starts with: as they are on disk now.
    pub fn shared_files(&self) -> BTreeMap<String, String> {
        self.agreed
            .iter()
            .map(|(path, (text, _))| (path.to_string(), text.clone()))
            .filter(|(path, _)| is_shared(path))
            .collect()
    }

    /// Follows the working tree of the participant `id` from now on; `base` is what is agreed on with it.
    pub fn add_peer(&mut self, id: ParticipantId, base: PeerBase) {
        let text = base.files.clone();
        self.peers.insert(
            id,
            Peer {
                base,
                text,
                ..Peer::default()
            },
        );
        self.remember = true;
    }

    /// Forgets the working tree of `id`; its open proposal stays for a person to decide on. Returns what is only in
    /// that tree: changes that were refused.
    pub fn remove_peer(&mut self, id: &ParticipantId) -> Vec<Refusal> {
        self.remember = true;
        self.peers
            .remove(id)
            .map(|p| p.status.refused)
            .unwrap_or_default()
    }

    /// The files agreed on with the tree of `id`.
    pub fn peer_paths(&self, id: &ParticipantId) -> Vec<String> {
        let base = self.peers.get(id).map(|p| p.base.files.keys().cloned().collect());
        base.unwrap_or_default()
    }

    pub fn peer_status(&self, id: &ParticipantId) -> Option<&PeerStatus> {
        self.peers.get(id).map(|p| &p.status)
    }

    /// The proposals that follow working trees.
    pub(super) fn standing(&self) -> BTreeSet<ProposalId> {
        self.peers.values().filter_map(|p| p.status.proposal).collect()
    }
    /// All participants with a token, for the adapter to keep over a restart.
    pub fn remembered(&self) -> Vec<Remembered> {
        self.registry
            .all()
            .map(|(hash, grant)| Remembered {
                hash: *hash,
                grant: grant.clone(),
                tree: self.peers.get(&grant.id).map(|p| p.base.clone()),
            })
            .collect()
    }

    /// Takes in the whole tree of `id`: every shared file with its text, or why it could not be read.
    pub(super) fn peer_read(
        &mut self,
        id: &ParticipantId,
        files: Vec<(String, Result<String, String>)>,
    ) -> Vec<Output> {
        let Some(peer) = self.peers.get_mut(id) else {
            return Vec::new();
        };
        let (mut text, mut unread) = (BTreeMap::new(), BTreeMap::new());
        for (path, read) in files.into_iter().filter(|(path, _)| is_shared(path)) {
            match read {
                Ok(new) => {
                    text.insert(path, new);
                }
                Err(why) => {
                    if let Some(old) = peer.text.get(&path) {
                        text.insert(path.clone(), old.clone());
                    }
                    unread.insert(path, why);
                }
            }
        }
        if (&peer.text, &peer.unread) == (&text, &unread) {
            return Vec::new();
        }
        (peer.text, peer.unread) = (text, unread);
        self.propose_peer(id);
        self.publish()
    }

    /// Brings the proposal of `id` to what its tree has now.
    fn propose_peer(&mut self, id: &ParticipantId) {
        let (Some(peer), Some(grant)) = (self.peers.get_mut(id), self.registry.get(id)) else {
            return;
        };
        let actor = Actor {
            id: grant.id.clone(),
            kind: grant.kind,
            rights: grant.rights.clone(),
        };
        let mut refused: Vec<Refusal> = peer
            .unread
            .iter()
            .map(|(path, why)| Refusal {
                path: path.clone(),
                code: "server.unreadable".to_owned(),
                message: why.clone(),
            })
            .collect();
        // One file outside the rights must not keep the others from being proposed.
        let mut wanted = BTreeSet::new();
        for path in peer.changed() {
            let group = group_of_file(&path);
            let (code, message) = if !actor.rights.covers(&path) {
                (codes::PATH, format!("`{id}` has no right to change `{path}`"))
            } else if !actor.rights.allows(group) {
                let group = group.name();
                (
                    codes::GROUP,
                    format!("changing `{path}` needs a right to the group `{group}`"),
                )
            } else {
                wanted.insert(path);
                continue;
            };
            refused.push(Refusal {
                path,
                code: code.as_str().to_owned(),
                message,
            });
        }
        let standing = peer.status.proposal;
        let (base, target) = (files_of(&peer.base.files, &wanted), files_of(&peer.text, &wanted));
        let proposal = if wanted.is_empty() {
            if let Some(standing) = standing {
                self.session.withdraw(standing);
            }
            None
        } else {
            match self.session.stand(&actor, standing, base, target) {
                Ok(Some(proposal)) => Some(proposal),
                Ok(None) => {
                    for path in &wanted {
                        peer.agree(path);
                    }
                    self.remember = true;
                    None
                }
                Err(d) => {
                    refused.push(Refusal {
                        path: String::new(),
                        code: d.code.as_str().to_owned(),
                        message: d.message,
                    });
                    // The old one is not what the tree has any more.
                    if let Some(standing) = standing {
                        self.session.withdraw(standing);
                    }
                    None
                }
            }
        };
        peer.status = PeerStatus { proposal, refused };
    }

    /// After every input: what was decided about the trees' proposals, and what the session has that they do not.
    pub(super) fn tend_peers(&mut self) -> Vec<Output> {
        if self.peers.is_empty() {
            return Vec::new();
        }
        let shared = self.shared_files();
        let mut out = Vec::new();
        for (id, peer) in &mut self.peers {
            // Whose rights ended reads nothing new either.
            if self.registry.get(id).is_none() {
                continue;
            }
            if let Some(proposal) = peer.status.proposal
                && self.session.proposed_by(proposal).is_none()
            {
                let refused: BTreeSet<&String> = peer.status.refused.iter().map(|r| &r.path).collect();
                let decided: BTreeSet<String> = peer
                    .changed()
                    .into_iter()
                    .filter(|p| !refused.contains(p))
                    .collect();
                let (base, target) = (
                    files_of(&peer.base.files, &decided),
                    files_of(&peer.text, &decided),
                );
                let has = self.session.has(&base, &target);
                for path in decided {
                    peer.agree(&path);
                    if has {
                        peer.base.held.remove(&path);
                    } else {
                        peer.base.held.insert(path);
                    }
                }
                peer.status.proposal = None;
                self.remember = true;
            }
            let mut writes = Vec::new();
            let paths: BTreeSet<String> = shared.keys().chain(peer.text.keys()).cloned().collect();
            for path in paths {
                let (ours, theirs) = (shared.get(&path), peer.text.get(&path));
                let agreed = peer.base.files.get(&path);
                if ours == theirs {
                    if agreed != ours {
                        peer.agree(&path);
                        self.remember = true;
                    }
                    self.remember |= peer.base.held.remove(&path);
                    continue;
                }
                if agreed != theirs || peer.base.held.contains(&path) || peer.unread.contains_key(&path) {
                    continue;
                }
                writes.push(FileWrite {
                    path: path.clone(),
                    text: ours.cloned(),
                    was: theirs.cloned(),
                    since: self.revision,
                });
                match ours {
                    Some(text) => peer.text.insert(path.clone(), text.clone()),
                    None => peer.text.remove(&path),
                };
                peer.agree(&path);
                self.remember = true;
            }
            if !writes.is_empty() {
                out.push(Output::WritePeer(id.clone(), writes));
            }
            if peer.told.as_ref() != Some(&peer.status) {
                peer.told = Some(peer.status.clone());
                out.push(Output::TellPeer(id.clone(), peer.status.clone()));
            }
        }
        out
    }

    /// Files the adapter did not write into the tree of `id`, because the agent changed them meanwhile. The next
    /// reading of the tree tells what they are.
    pub(super) fn peer_not_written(&mut self, id: &ParticipantId, writes: Vec<FileWrite>) {
        let Some(peer) = self.peers.get_mut(id) else {
            return;
        };
        for write in writes {
            match write.was {
                Some(was) => peer.text.insert(write.path.clone(), was),
                None => peer.text.remove(&write.path),
            };
            peer.agree(&write.path);
        }
        self.remember = true;
    }
}
