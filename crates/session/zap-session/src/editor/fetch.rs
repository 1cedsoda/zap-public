//! Offers for the parts of the design ([`zap_protocol::Request::FetchOffers`]). Asking a distributor takes seconds and a
//! network, so the editor makes a [`FetchJob`] that the adapter runs elsewhere and hands back as
//! [`crate::editor::Input::Fetched`].

use std::sync::Arc;

use zap_base::diag::{Report, Severity};
use zap_build::Build;
use zap_build::pins::PinWrite;
use zap_protocol::RequestId;

use crate::editor::{ClientId, NotMade};
use crate::rights::Actor;

#[derive(Clone, Debug)]
pub struct FetchJob {
    client: ClientId,
    id: RequestId,
    by: Actor,
    /// The design as it is written.
    pub build: Arc<Build>,
}

/// What a distributor said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offers {
    /// The snapshot, project-relative.
    pub file: PinWrite,
    /// What it had no answer to.
    pub notes: Vec<String>,
}

/// What came of a [`FetchJob`].
#[derive(Clone, Debug, PartialEq)]
pub struct FetchDone {
    pub(super) client: ClientId,
    pub(super) id: RequestId,
    pub(super) by: Actor,
    pub(super) result: Result<Offers, NotMade>,
}

impl Eq for FetchDone {}

impl FetchJob {
    pub(super) fn new(client: ClientId, id: RequestId, by: &Actor, build: Arc<Build>) -> FetchJob {
        FetchJob {
            client,
            id,
            by: by.clone(),
            build,
        }
    }

    pub fn done(&self, result: Result<Offers, NotMade>) -> FetchDone {
        FetchDone {
            client: self.client,
            id: self.id,
            by: self.by.clone(),
            result,
        }
    }
}

impl Offers {
    /// The notes as findings of a reply.
    pub(super) fn reports(&self) -> Vec<Report> {
        let report = |note: &String| Report {
            severity: Severity::Info,
            code: "supply.no_answer".to_owned(),
            message: note.clone(),
            location: None,
            labels: Vec::new(),
            hints: Vec::new(),
            fixes: Vec::new(),
            path: None,
            trace: Vec::new(),
            args: Vec::new(),
        };
        self.notes.iter().map(report).collect()
    }
}

// A job is made for one request.
impl PartialEq for FetchJob {
    fn eq(&self, other: &FetchJob) -> bool {
        (self.client, self.id) == (other.client, other.id)
    }
}

impl Eq for FetchJob {}
