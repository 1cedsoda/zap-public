//! The fab folder of the design ([`zap_protocol::Request::Export`]). Making it takes seconds and writes files, so the editor
//! makes an [`ExportJob`] that the adapter runs elsewhere and hands back as [`crate::editor::Input::Exported`].

use std::sync::Arc;

use zap_base::diag::Report;
use zap_build::Build;
use zap_protocol::RequestId;

use crate::editor::ClientId;

#[derive(Clone, Debug)]
pub struct ExportJob {
    pub(super) client: ClientId,
    pub(super) id: RequestId,
    /// The design as it is written.
    pub build: Arc<Build>,
    /// Whether somebody takes the findings against the board.
    pub with_errors: bool,
}

/// A fab folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    /// What is written, project-relative.
    pub written: Vec<String>,
    /// The findings it is made in spite of, and the warnings about what is made.
    pub findings: Vec<Report>,
}
/// Why there is no fab folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotMade {
    pub code: String,
    /// For people.
    pub message: String,
    pub findings: Vec<Report>,
}

impl NotMade {
    pub fn new(code: &str, message: impl Into<String>) -> NotMade {
        NotMade {
            code: code.to_owned(),
            message: message.into(),
            findings: Vec::new(),
        }
    }
}

/// What came of an [`ExportJob`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportDone {
    pub(super) client: ClientId,
    pub(super) id: RequestId,
    pub(super) result: Result<Made, NotMade>,
}

impl ExportJob {
    pub fn done(&self, result: Result<Made, NotMade>) -> ExportDone {
        ExportDone {
            client: self.client,
            id: self.id,
            result,
        }
    }
}

// A job is made for one request.
impl PartialEq for ExportJob {
    fn eq(&self, other: &ExportJob) -> bool {
        (self.client, self.id) == (other.client, other.id)
    }
}

impl Eq for ExportJob {}
