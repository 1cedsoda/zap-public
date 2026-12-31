//! The keyboard in a panel that draws its own rows (inspector, findings, layers): the panel has the focus and
//! Up, Down, Home, End and the page keys move over the rows, Enter and space act on the row. The kit's lists
//! and trees do this themselves.

use gpui::{
    App, Context, Div, Focusable, InteractiveElement, KeyBinding, ScrollHandle, Stateful, Styled, Window,
};

use crate::kit::actions::{
    Cancel, Collapse, Confirm, Expand, PageNext, PagePrev, SelectFirst, SelectLast, SelectNext, SelectPrev,
};
use crate::kit::{color, theme};

/// The key context while the panel itself has the focus: a field or button inside keeps its own keys.
const CONTEXT: &str = "ZapRows";
/// Around the whole panel, whatever has the focus in it.
const PANEL: &str = "ZapRowsPanel";
const PAGE: isize = 10;

/// Bound after the kit's keys: escape in a field of a panel goes back to its rows.
pub(crate) fn bind_keys(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", SelectPrev, c),
        KeyBinding::new("down", SelectNext, c),
        KeyBinding::new("home", SelectFirst, c),
        KeyBinding::new("end", SelectLast, c),
        KeyBinding::new("pageup", PagePrev, c),
        KeyBinding::new("pagedown", PageNext, c),
        KeyBinding::new("left", Collapse, c),
        KeyBinding::new("right", Expand, c),
        KeyBinding::new("enter", Confirm, c),
        KeyBinding::new("space", Confirm, c),
        KeyBinding::new("escape", Cancel, Some(PANEL)),
        KeyBinding::new("escape", Cancel, Some("ZapRowsPanel > ZapQuantity > Input")),
        KeyBinding::new("escape", Cancel, Some("ZapRowsPanel > ZapMergeText > Input")),
    ]);
}

/// The row the keyboard is on, and the panel's scroll position.
#[derive(Default)]
pub(super) struct RowCursor {
    row: usize,
    /// It moved since the last frame, which has to bring it into view.
    moved: bool,
    pub scroll: ScrollHandle,
}

impl RowCursor {
    /// Moves by `delta` rows of `count`, stopping at the ends.
    fn step(&mut self, delta: isize, count: usize) {
        let last = count.saturating_sub(1);
        self.row = self.row.min(last).saturating_add_signed(delta).min(last);
        self.moved = true;
    }

    /// Takes it to `row`, which a click acted on.
    pub fn take(&mut self, row: usize) {
        self.row = row;
    }

    /// Takes it to `row` and scrolls there.
    pub fn reveal(&mut self, row: usize) {
        self.row = row;
        self.moved = true;
    }

    /// The row among `count`, and whether this frame has to scroll to it.
    pub fn shown(&mut self, count: usize) -> (Option<usize>, bool) {
        let moved = std::mem::take(&mut self.moved);
        (count.checked_sub(1).map(|last| self.row.min(last)), moved)
    }
}

/// A panel whose rows the keyboard moves over.
pub(super) trait RowPanel: Focusable + Sized + 'static {
    fn cursor(&mut self) -> &mut RowCursor;
    fn count(&self, cx: &App) -> usize;
    /// Enter or space on `row`.
    fn act(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>);
    /// Right (`true`) opens `row` or steps into it, left closes it or goes to the row above it.
    fn open(&mut self, _row: usize, _open: bool, _: &mut Window, _: &mut Context<Self>) {}
    /// Escape in a field inside, before the panel takes the focus back.
    fn leave(&mut self, _: &mut Window, _: &mut Context<Self>) {}
}

/// A list whose rows have buttons that change something about them.
pub(super) trait Fixable: RowPanel {
    /// Selects what `row` is about and stays where the person is.
    fn take(&mut self, row: usize, cx: &mut Context<Self>);
}
/// The panel's element with its focus, keys and focus ring. It needs a role and a label from the panel.
pub(super) fn with_rows<P: RowPanel>(
    this: &P,
    panel: Stateful<Div>,
    window: &Window,
    cx: &mut Context<P>,
) -> Stateful<Div> {
    fn step<P: RowPanel>(this: &mut P, delta: isize, cx: &mut Context<P>) {
        let count = this.count(cx);
        this.cursor().step(delta, count);
        cx.notify();
    }
    fn turn<P: RowPanel>(this: &mut P, open: bool, window: &mut Window, cx: &mut Context<P>) {
        let count = this.count(cx);
        if let (Some(row), _) = this.cursor().shown(count) {
            this.open(row, open, window, cx);
        }
    }
    let focus = this.focus_handle(cx);
    let mut keys = gpui::KeyContext::default();
    keys.add(PANEL);
    if focus.is_focused(window) {
        keys.add(CONTEXT);
    }
    let ring = color(theme(cx).colors.focus_ring);
    panel
        .key_context(keys)
        .track_focus(&focus)
        .on_action(cx.listener(|this, _: &SelectPrev, _, cx| step(this, -1, cx)))
        .on_action(cx.listener(|this, _: &SelectNext, _, cx| step(this, 1, cx)))
        .on_action(cx.listener(|this, _: &PagePrev, _, cx| step(this, -PAGE, cx)))
        .on_action(cx.listener(|this, _: &PageNext, _, cx| step(this, PAGE, cx)))
        .on_action(cx.listener(|this, _: &SelectFirst, _, cx| step(this, isize::MIN, cx)))
        .on_action(cx.listener(|this, _: &SelectLast, _, cx| step(this, isize::MAX, cx)))
        .on_action(cx.listener(|this, _: &Collapse, window, cx| turn(this, false, window, cx)))
        .on_action(cx.listener(|this, _: &Expand, window, cx| turn(this, true, window, cx)))
        .on_action(cx.listener(|this, _: &Confirm, window, cx| {
            let count = this.count(cx);
            if let (Some(row), _) = this.cursor().shown(count) {
                this.act(row, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Cancel, window, cx| {
            let focus = this.focus_handle(cx);
            if focus.is_focused(window) {
                cx.propagate();
            } else {
                this.leave(window, cx);
                focus.focus(window, cx);
                cx.notify();
            }
        }))
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(move |s| s.border_color(ring))
}

#[cfg(test)]
mod tests {
    use super::RowCursor;

    #[test]
    fn the_cursor_stops_at_the_ends_and_follows_a_shorter_list() {
        let mut cursor = RowCursor::default();
        assert_eq!(cursor.shown(0), (None, false));
        cursor.step(1, 3);
        assert_eq!(cursor.shown(3), (Some(1), true));
        // Only the frame after a move scrolls.
        assert_eq!(cursor.shown(3), (Some(1), false));
        cursor.step(isize::MAX, 3);
        assert_eq!(cursor.shown(3).0, Some(2));
        // Rows went away: it is on the last one, and moves on from there.
        assert_eq!(cursor.shown(2).0, Some(1));
        cursor.step(-1, 2);
        assert_eq!(cursor.shown(2).0, Some(0));
        cursor.step(isize::MIN, 2);
        assert_eq!(cursor.shown(2).0, Some(0));
        cursor.step(1, 0);
        assert_eq!(cursor.shown(0).0, None);
    }
}
