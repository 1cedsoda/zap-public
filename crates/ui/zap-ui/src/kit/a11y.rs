//! What the components share for screen readers: text that is announced when it changes.

use gpui::accesskit::Live;
use gpui::{ElementId, InteractiveElement, SharedString, Stateful, StatefulInteractiveElement, div};

/// When a screen reader says a changed text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Announce {
    /// After what it is saying now.
    Politely,
    /// At once (errors).
    AtOnce,
}

/// An element whose `text` is announced when it appears and whenever it changes, without the keyboard focus
/// moving there. Give it the visible content as children, or none when the text shows elsewhere.
pub fn announced(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    how: Announce,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .role(gpui::Role::Status)
        .aria_label(text)
        .a11y_synthetic_children(move |builder| {
            builder.parent_node().set_live(match how {
                Announce::Politely => Live::Polite,
                Announce::AtOnce => Live::Assertive,
            });
        })
}
