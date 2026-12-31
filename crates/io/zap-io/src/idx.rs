//! IDX, the exchange of boards between electrical and mechanical design: the EDMD schema of ProSTEP iViP, version 4.5
//! (PSI 5, 2020). Written after the schema and its implementation guidelines and checked against the schema; no
//! mechanical design tool has read our files yet.
//!
//! ```text
//! baseline(&Exchange, &Options) -> String               the whole board ("SendInformation")
//! changes(&before, &now, &Options) -> Option<String>    what differs ("SendChanges"); `None` if nothing does
//! read(&[u8]) -> Result<Message, IdxError>              either of them, of 3.x files too
//! drawing(&Message) -> Drawing                          its shapes as layers, for `import_shape`
//! ```
//!
//! What we write says each thing twice, in the way of every version (a `KeepOut` with a purpose) and in that of 4.0
//! (`GeometryType`), since readers of both kinds are about. The reader takes either, elements in any order and any
//! version of the name space, because the examples of the standard have them all.
//!
//! Frame: millimetres, the flat board seen from above, its lower face at `z = 0`. The standard does not say how the
//! shape of a part on the lower face lies. We mirror it across its own `y` axis before it is turned, as IDF does.

mod curves;
mod layers;
mod read;
#[cfg(test)]
mod tests;
mod write;

pub use layers::drawing;
pub use read::read;
pub use write::{Options, baseline, changes};

/// Why a file is no board. [`IdxError::message`] is what a user reads.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum IdxError {
    #[code("idx.unreadable")]
    #[description("the file is no IDX file that can be read")]
    Unreadable { what: String },
}

impl IdxError {
    pub fn message(&self) -> String {
        let IdxErrorKind::Unreadable { what } = self.kind();
        what.clone()
    }
}

/// Whether the file is of this format, by its first element.
pub fn is_idx(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    let text = String::from_utf8_lossy(head);
    let mut rest = text.as_ref();
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if !rest.starts_with(['?', '!']) {
            let name = rest.split(|c: char| c.is_whitespace() || c == '>').next();
            return name.is_some_and(|n| n.rsplit(':').next() == Some("EDMDDataSet"));
        }
    }
    false
}
