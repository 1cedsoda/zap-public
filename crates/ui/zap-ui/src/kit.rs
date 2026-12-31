//! The styled UI primitives of ZapDesigner on GPUI.
//!
//! Every editor view is assembled from these components; they know nothing about the editor. Colours,
//! spacing and type come from `zap_ui::theme` through [`theme`], never as literals. Behaviour that is hard to
//! get right (text editing, IME, focus traps, tab order) comes from `gpui-base` (GPUI Kit, Apache-2.0); the
//! look is ours. Non-visual logic (split sizes, tree flattening, table sort, quantity parsing, command
//! filtering, value snapping) lives in plain modules with unit tests.
//!
//! Setup, once per application, before the first window:
//!
//! Elements hold closures and GPUI entities, which have no useful `Debug`; the workspace lint is relaxed
//! for this crate (see the `allow` below).
//!
//! ```ignore
//! app.with_assets(crate::kit::KitAssets).run(|cx| {
//!     crate::kit::init(cx, crate::theme::Theme::dark());
//!     cx.open_window(options, |window, cx| crate::kit::root(window, cx, |window, cx| MyView::new(window, cx)));
//! });
//! ```

mod a11y;
pub mod actions;
mod assets;
mod bars;
mod button;
mod choice;
mod dialog;
mod display;
mod dock;
mod input;
mod list;
mod menu;
mod palette;
mod popover;
mod property_grid;
mod quantity;
mod scroll;
mod select;
mod slider;
mod split;
mod style;
mod tab_area;
mod table;
mod tabs;
mod theme;
mod toast;
mod tooltip;
mod tree;

pub use a11y::{Announce, announced};
pub use assets::{IconName, KitAssets, fonts};
pub(crate) use bars::severity_count;
pub use bars::{StatusBar, StatusItem, Toolbar, ToolbarGroup};
pub use button::{Button, ButtonSize, ButtonVariant, IconButton};
pub use choice::{CheckState, Checkbox, Radio, RadioGroup, Switch};
pub use dialog::{Dialog, DialogEvent};
pub(crate) use display::severity_icon;
pub use display::{
    ColorSwatch, EmptyState, Icon, KeyBinding as KeyHint, Label, LabelSize, LoadingState, SeverityBadge,
    Spinner,
};
pub use dock::{Dock, DockEvent, DockLayout, DockPanel, DockSide};
pub use input::{InputEvent, NumberInput, QuantityField, QuantityFieldEvent, TextInput};
pub use list::{ListEvent, ListItem, VirtualList};
pub use menu::{ContextMenu, Menu, MenuButton, MenuEvent, MenuItem};
pub use palette::filter::{Command, Match, filter_commands};
pub use palette::{CommandPalette, PaletteEvent};
pub use popover::Popover;
pub use property_grid::{Property, PropertyGrid, PropertyGroup};
pub use quantity::parse::{ParsedQuantity, QuantityError, QuantitySpec, parse_quantity};
pub use scroll::ScrollArea;
pub(crate) use scroll::reveal;
pub use select::{Combobox, Select, SelectEvent, SelectOption};
pub use slider::model::{Range, format_number, parse_number};
pub use slider::{Slider, SliderEvent};
pub use split::model::{Pane, SavedPane, SplitSizes};
pub use split::{Axis, SplitEvent, SplitView};
pub(crate) use style::elevation;
pub use style::focus_when_shown;
pub(crate) use style::track_bounds;
pub use style::{FocusRing, app_font, color, px16, text_style};
pub use tab_area::{AreaLayout, TabArea, TabAreaEvent};
pub use table::model::{
    Align, Cell, Column, SelectModifiers, SortDirection, SortKey, TableModel, compare_keys, natural_cmp,
};
pub use table::{TableEvent, TableView};
pub use tabs::{Edge, Tab, TabEvent, TabPane};
pub use theme::{root, set_theme, theme};
pub use toast::{Toast, ToastStack};
pub use tooltip::Tooltip;
pub use tree::model::{FlatRow, TreeMark, TreeModel, TreeNode};
pub use tree::{TreeEvent, TreeView};

use gpui::App;

/// Registers the theme, the key bindings and GPUI Kit's base infrastructure. Call once before the first
/// window; fonts are registered too ([`fonts`]).
pub fn init(cx: &mut App, theme: crate::theme::Theme) {
    gpui_base::init(cx);
    // Font registration fails only if the bytes are not fonts, which the embedded files are.
    let _ = cx.text_system().add_fonts(fonts());
    theme::install(cx, theme);
    actions::bind_keys(cx);
}
