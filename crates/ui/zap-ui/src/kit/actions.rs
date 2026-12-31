//! Keyboard actions of the kit's components and their default bindings. Each component sets a key
//! context; bindings are scoped to it, so the same key means different things in a list and in a slider.

use gpui::{App, KeyBinding, actions};

actions!(
    zap_ui_kit,
    [
        SelectPrev,
        SelectNext,
        SelectFirst,
        SelectLast,
        PagePrev,
        PageNext,
        ExtendPrev,
        ExtendNext,
        Confirm,
        Cancel,
        Expand,
        Collapse,
        Increment,
        Decrement,
        IncrementLarge,
        DecrementLarge,
        ToggleCollapse,
        SortColumn,
        NarrowColumn,
        WidenColumn,
        SelectAll,
        OpenMenu,
    ]
);

/// Key contexts of the components.
pub mod context {
    pub const LIST: &str = "ZapList";
    pub const TREE: &str = "ZapTree";
    pub const TABLE: &str = "ZapTable";
    pub const COLUMN: &str = "ZapColumn";
    pub const MENU: &str = "ZapMenu";
    pub const TOOLBAR: &str = "ZapToolbar";
    pub const TABS: &str = "ZapTabs";
    pub const SLIDER: &str = "ZapSlider";
    pub const SEPARATOR: &str = "ZapSeparator";
    pub const DIALOG: &str = "ZapDialog";
    pub const PALETTE: &str = "ZapPalette";
    pub const COMBOBOX: &str = "ZapCombobox";
    pub const NUMBER: &str = "ZapNumber";
    pub const SELECT: &str = "ZapSelect";
    pub const POPOVER: &str = "ZapPopover";
}

pub(crate) fn bind_keys(cx: &mut App) {
    use context::*;
    let nav = |ctx: &'static str| {
        vec![
            KeyBinding::new("up", SelectPrev, Some(ctx)),
            KeyBinding::new("down", SelectNext, Some(ctx)),
            KeyBinding::new("home", SelectFirst, Some(ctx)),
            KeyBinding::new("end", SelectLast, Some(ctx)),
            KeyBinding::new("pageup", PagePrev, Some(ctx)),
            KeyBinding::new("pagedown", PageNext, Some(ctx)),
            KeyBinding::new("enter", Confirm, Some(ctx)),
            KeyBinding::new("escape", Cancel, Some(ctx)),
        ]
    };
    let mut bindings = Vec::new();
    for ctx in [LIST, TREE, TABLE, MENU] {
        bindings.extend(nav(ctx));
    }
    bindings.extend([
        KeyBinding::new("space", Confirm, Some(LIST)),
        KeyBinding::new("space", Confirm, Some(MENU)),
        KeyBinding::new("left", Collapse, Some(TREE)),
        KeyBinding::new("right", Expand, Some(TREE)),
        KeyBinding::new("shift-up", ExtendPrev, Some(TABLE)),
        KeyBinding::new("shift-down", ExtendNext, Some(TABLE)),
        KeyBinding::new("ctrl-a", SelectAll, Some(TABLE)),
        KeyBinding::new("cmd-a", SelectAll, Some(TABLE)),
        // A focused column header is inside the table, whose Enter opens the row.
        KeyBinding::new("enter", SortColumn, Some(COLUMN)),
        KeyBinding::new("space", SortColumn, Some(COLUMN)),
        KeyBinding::new("left", NarrowColumn, Some(COLUMN)),
        KeyBinding::new("right", WidenColumn, Some(COLUMN)),
        KeyBinding::new("left", SelectPrev, Some(TOOLBAR)),
        KeyBinding::new("right", SelectNext, Some(TOOLBAR)),
        KeyBinding::new("left", SelectPrev, Some(TABS)),
        KeyBinding::new("right", SelectNext, Some(TABS)),
        KeyBinding::new("home", SelectFirst, Some(TABS)),
        KeyBinding::new("end", SelectLast, Some(TABS)),
        KeyBinding::new("left", Decrement, Some(SLIDER)),
        KeyBinding::new("down", Decrement, Some(SLIDER)),
        KeyBinding::new("right", Increment, Some(SLIDER)),
        KeyBinding::new("up", Increment, Some(SLIDER)),
        KeyBinding::new("pagedown", DecrementLarge, Some(SLIDER)),
        KeyBinding::new("pageup", IncrementLarge, Some(SLIDER)),
        KeyBinding::new("home", SelectFirst, Some(SLIDER)),
        KeyBinding::new("end", SelectLast, Some(SLIDER)),
        KeyBinding::new("left", Decrement, Some(SEPARATOR)),
        KeyBinding::new("up", Decrement, Some(SEPARATOR)),
        KeyBinding::new("right", Increment, Some(SEPARATOR)),
        KeyBinding::new("down", Increment, Some(SEPARATOR)),
        KeyBinding::new("enter", ToggleCollapse, Some(SEPARATOR)),
        KeyBinding::new("escape", Cancel, Some(DIALOG)),
        KeyBinding::new("escape", Cancel, Some(POPOVER)),
        KeyBinding::new("down", OpenMenu, Some(SELECT)),
        KeyBinding::new("up", OpenMenu, Some(SELECT)),
        KeyBinding::new("alt-down", OpenMenu, Some(SELECT)),
        KeyBinding::new("shift-f10", OpenMenu, None),
        // Inside the text input of the palette, a combobox and a number input; registered after GPUI Kit's
        // input bindings, which they override for these contexts.
        KeyBinding::new("up", SelectPrev, Some("ZapPalette > Input")),
        KeyBinding::new("down", SelectNext, Some("ZapPalette > Input")),
        KeyBinding::new("enter", Confirm, Some("ZapPalette > Input")),
        KeyBinding::new("escape", Cancel, Some("ZapPalette > Input")),
        KeyBinding::new("up", SelectPrev, Some("ZapCombobox > Input")),
        KeyBinding::new("down", SelectNext, Some("ZapCombobox > Input")),
        KeyBinding::new("enter", Confirm, Some("ZapCombobox > Input")),
        KeyBinding::new("escape", Cancel, Some("ZapCombobox > Input")),
        KeyBinding::new("up", Increment, Some("ZapNumber > Input")),
        KeyBinding::new("down", Decrement, Some("ZapNumber > Input")),
        KeyBinding::new("shift-up", IncrementLarge, Some("ZapNumber > Input")),
        KeyBinding::new("shift-down", DecrementLarge, Some("ZapNumber > Input")),
        KeyBinding::new("enter", Confirm, Some("ZapNumber > Input")),
        KeyBinding::new("enter", Confirm, Some("ZapQuantity > Input")),
    ]);
    cx.bind_keys(bindings);
}
