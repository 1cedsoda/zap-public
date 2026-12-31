//! Taking a part of a library into the project ([`zap_protocol::Request::AddPart`]). It reads a library and writes files, so
//! the editor makes an [`AddingJob`] that the adapter runs elsewhere and hands back as [`crate::editor::Input::Added`].
//! Who may only propose gets a proposal of what the job says it would write; accepting that runs the job once more.

use zap_protocol::RequestId;

use crate::editor::{ClientId, Dependencies, NotMade};
use crate::rights::Actor;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddingJob {
    pub(super) client: ClientId,
    pub(super) id: RequestId,
    /// Who asked for it.
    pub(super) by: Actor,
    /// The library (`kicad`).
    pub source: String,
    /// The part in it (`Regulator_Linear:AP2112K-3.3`).
    pub part: String,
    /// Whether to write it, or only to say what would be written.
    pub writes: bool,
}

/// A part that the project has now, or would have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// What was or would be written, project-relative, without the manifest. Empty where it was there already.
    pub files: Vec<String>,
    /// The entry of the library in the manifest, where that had none.
    pub dependency: Option<String>,
    /// What the project depends on now, so that the next request can already import the part; none where nothing was
    /// written.
    pub dependencies: Option<Dependencies>,
}

/// What came of an [`AddingJob`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddingDone {
    pub(super) job: AddingJob,
    pub(super) result: Result<Taken, NotMade>,
}

impl AddingJob {
    pub fn done(&self, result: Result<Taken, NotMade>) -> AddingDone {
        AddingDone {
            job: self.clone(),
            result,
        }
    }
}
