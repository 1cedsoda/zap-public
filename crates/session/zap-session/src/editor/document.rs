//! Typst documents of the project ([`Query::is_of_document`]). Laying one out takes Typst, the project's directory and
//! seconds, so the editor makes a [`DocumentJob`] that the adapter runs elsewhere and hands back as
//! [`crate::editor::Input::Documented`].

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::world::Date;
use zap_build::Build;
use zap_protocol::{Query, QueryResult, RequestId};

use crate::editor::ClientId;

/// A question about a document with what the session knows for it.
#[derive(Clone, Debug)]
pub struct DocumentJob {
    pub(super) client: ClientId,
    pub(super) id: RequestId,
    pub question: DocumentQuestion,
}

#[derive(Clone, Debug)]
pub struct DocumentQuestion {
    pub query: Query,
    /// The design the document shows; the last one that elaborated.
    pub build: Option<Arc<Build>>,
    /// The texts of the opened documents, which may be ahead of the files.
    pub texts: BTreeMap<String, String>,
    /// The date somebody stated for the session. Else a document is of the date a `zap doc` would give it, not of today.
    pub date: Option<Date>,
}

/// The answer of a [`DocumentJob`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentDone {
    pub(super) client: ClientId,
    pub(super) id: RequestId,
    /// Else a code and a message for people.
    pub(super) result: Result<QueryResult, (String, String)>,
}

impl DocumentJob {
    pub fn done(&self, result: Result<QueryResult, (String, String)>) -> DocumentDone {
        DocumentDone {
            client: self.client,
            id: self.id,
            result,
        }
    }
}

// A job is made for one request.
impl PartialEq for DocumentJob {
    fn eq(&self, other: &DocumentJob) -> bool {
        (self.client, self.id) == (other.client, other.id)
    }
}

impl Eq for DocumentJob {}
