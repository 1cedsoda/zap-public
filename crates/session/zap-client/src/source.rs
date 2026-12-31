//! Between a view and the code. An item only carries the id of what made it ([`source_at`]); which statement that is
//! the server says when asked ([`Client::ask_source`]). What the statement at the code's cursor made is asked for
//! every view that is subscribed, and again after an edit ([`Client::refresh_stated`]).
//!
//! The two directions cannot chase each other: a cursor only lights items, a click only moves the cursor.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_protocol::scene::SceneSnapshot;
use zap_protocol::{Query, QueryResult, RequestId, Revision, ViewKey};
use zap_scene::{PickId, SourceId};

use crate::view::{Shown, item_at};
use crate::{Client, Connection, ConnectionError};

/// Where the cursor of a code view is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeCursor {
    /// The path of the project file.
    pub file: String,
    pub byte: u32,
}

/// What is asked about: an item, or an object, net or track by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    Item(SourceId),
    Named(String),
}

/// What made the topmost item at `point`, as [`crate::view::pick_at`] finds it.
pub fn source_at(scene: &SceneSnapshot, point: Point2, tolerance: Nm, shown: Shown<'_>) -> Option<SourceId> {
    item_at(scene, point, tolerance, shown)?.source
}

/// What made a body, by what the renderer says of a pixel; for something flat, that only has a pick, what
/// made the first item picked so.
pub fn source_of_hit(scene: &SceneSnapshot, pick: PickId, source: Option<SourceId>) -> Option<SourceId> {
    source.or_else(|| {
        let items = scene
            .layers
            .iter()
            .flat_map(|l| &l.groups)
            .flat_map(|g| g.items.iter());
        let mut items = items.filter(|item| item.pick == Some(pick));
        items.find_map(|item| item.source)
    })
}

/// What the client knows of the statement at the code's cursor.
#[derive(Debug, Default)]
pub(crate) struct Stated {
    /// The question that is out: one at a time, however fast the cursor moves.
    asked: Option<(RequestId, ViewKey)>,
    /// What each view was last asked about.
    about: BTreeMap<ViewKey, (CodeCursor, Revision)>,
}

impl Stated {
    /// The items of these views are others now.
    pub(crate) fn redrawn<'a>(&mut self, views: impl Iterator<Item = &'a ViewKey>) {
        for view in views {
            self.about.remove(view);
        }
    }
}

impl<C: Connection> Client<C> {
    /// Asks what made something in `view`: the answer is [`QueryResult::Provenance`], empty for nothing. `None` for a
    /// view that no statement drew.
    pub fn ask_source(&mut self, view: &ViewKey, made: Made) -> Result<Option<RequestId>, ConnectionError> {
        let Some(sheet) = view.sheet() else {
            return Ok(None);
        };
        let (item, name) = match made {
            Made::Item(id) => (Some(id.0.to_string()), None),
            Made::Named(name) => (None, Some(name)),
        };
        self.query(Query::Provenance { sheet, item, name }).map(Some)
    }

    /// Asks what the statement at [`crate::ViewState::code`] made in the views where that is not known.
    pub fn refresh_stated(&mut self) -> Result<(), ConnectionError> {
        let Some(cursor) = self.view.code.clone() else {
            self.stated.about.clear();
            return Ok(());
        };
        if self.stated.asked.is_some() {
            return Ok(());
        }
        let now = (cursor, self.replica.revision);
        let open = |view: &&ViewKey| {
            view.sheet().is_some()
                && (self.stated.about.get(*view) != Some(&now) || !self.view.stated.contains_key(*view))
        };
        let Some(view) = self.replica.scenes.keys().find(open).cloned() else {
            return Ok(());
        };
        let id = self.query(Query::MadeBy {
            sheet: view.sheet().flatten(),
            file: now.0.file.clone(),
            byte: now.0.byte,
        })?;
        self.stated.about.insert(view.clone(), now);
        self.stated.asked = Some((id, view));
        Ok(())
    }

    /// Takes the answer to a question of [`Client::refresh_stated`], `None` when it failed. Returns whether other
    /// items are lit now; `None` when it is not one of these.
    pub(crate) fn stated_answer(&mut self, id: RequestId, result: Option<&QueryResult>) -> Option<bool> {
        let (_, view) = self.stated.asked.take_if(|(asked, _)| *asked == id)?;
        let made: BTreeSet<SourceId> = match result {
            Some(QueryResult::MadeBy(made)) => made.iter().map(|id| SourceId(*id)).collect(),
            _ => BTreeSet::new(),
        };
        // The cursor went away while the question was out.
        let lit = self.view.code.is_some() && {
            let before = self.view.stated.insert(view, made.clone());
            before.unwrap_or_default() != made
        };
        // A failed send shows up as the connection's own error.
        let _ = self.refresh_stated();
        Some(lit)
    }
}

#[cfg(test)]
mod tests;
