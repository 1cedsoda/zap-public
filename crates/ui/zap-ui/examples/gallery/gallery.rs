//! The gallery's root view and its pages.

use gpui::{
    AnyElement, AnyView, App, AppContext as _, Bounds, ClickEvent, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, actions, canvas, div, fill, point,
    prelude::FluentBuilder as _, px, size,
};
use zap_base::units::Dim;
use zap_ui::kit::{
    Axis, Button, ButtonSize, CheckState, Checkbox, ColorSwatch, Combobox, CommandPalette, ContextMenu,
    Dialog, Dock, DockPanel, DockSide, EmptyState, Icon, IconButton, IconName, KeyHint, Label, LabelSize,
    LoadingState, Menu, MenuButton, MenuItem, NumberInput, PaletteEvent, Pane, Popover, Property,
    PropertyGrid, PropertyGroup, QuantityField, QuantitySpec, RadioGroup, Range, ScrollArea, Select,
    SeverityBadge, Slider, Spinner, SplitSizes, SplitView, StatusBar, StatusItem, Switch, Tab, TabArea,
    TabPane, TableView, TextInput, Toast, ToastStack, Toolbar, ToolbarGroup, Tooltip, TreeModel, TreeView,
    VirtualList, color, px16, text_style, theme,
};
use zap_ui::model::commands::{self, CommandId};
use zap_ui::theme::{Appearance, Severity, Theme};

use crate::data;

actions!(gallery, [OpenPalette, ToggleTheme]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-p", OpenPalette, None),
        KeyBinding::new("cmd-shift-p", OpenPalette, None),
        KeyBinding::new("ctrl-shift-l", ToggleTheme, None),
        KeyBinding::new("cmd-shift-l", ToggleTheme, None),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Layout,
    Data,
    Inputs,
    Overlays,
    Dialog,
    Palette,
    Display,
}

impl Page {
    pub const ALL: [Page; 7] = [
        Page::Layout,
        Page::Data,
        Page::Inputs,
        Page::Overlays,
        Page::Dialog,
        Page::Palette,
        Page::Display,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Page::Layout => "layout",
            Page::Data => "data",
            Page::Inputs => "inputs",
            Page::Overlays => "overlays",
            Page::Dialog => "dialog",
            Page::Palette => "palette",
            Page::Display => "display",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Page::Layout => "Layout",
            Page::Data => "Data",
            Page::Inputs => "Inputs",
            Page::Overlays => "Overlays",
            Page::Dialog => "Dialog",
            Page::Palette => "Palette",
            Page::Display => "Display",
        }
    }

    pub fn from_name(name: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.name() == name)
    }
}

type PanelFn = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// A view drawing whatever its closure returns: static content for split panes and tabs.
struct Panel {
    render: PanelFn,
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        (self.render)(window, cx)
    }
}

fn panel(cx: &mut App, render: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> AnyView {
    cx.new(|_| Panel {
        render: Box::new(render),
    })
    .into()
}

/// A titled block on a page.
fn section(t: &Theme, title: &str, caption: &str, content: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px16(t.spacing.md))
        .p(px16(t.spacing.xl))
        .rounded(px16(t.radii.lg))
        .bg(color(t.colors.surface))
        .border_1()
        .border_color(color(t.colors.border))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px16(t.spacing.xxs))
                .child(Label::new(title.to_owned()).size(LabelSize::Title))
                .child(Label::new(caption.to_owned()).size(LabelSize::Small).muted()),
        )
        .child(content)
}

fn row() -> gpui::Div {
    div().flex().flex_wrap().items_center().gap(px(10.))
}

pub struct Gallery {
    page: Page,
    focus: FocusHandle,
    dock: Entity<Dock>,
    data_split: Entity<SplitView>,
    // Inputs.
    select: Entity<Select>,
    kind: Entity<Select>,
    combobox: Entity<Combobox>,
    slider: Entity<Slider>,
    slider_stepped: Entity<Slider>,
    text: Entity<TextInput>,
    search: Entity<TextInput>,
    dialog_search: Entity<TextInput>,
    text_error: Entity<TextInput>,
    number: Entity<NumberInput>,
    quantity: Entity<QuantityField>,
    quantity_range: Entity<QuantityField>,
    quantity_bad: Entity<QuantityField>,
    checks: [CheckState; 3],
    radio: usize,
    switches: [bool; 2],
    toggle_grid: bool,
    // Overlays.
    menu: Entity<Menu>,
    menu_button: Entity<MenuButton>,
    context_menu: Entity<ContextMenu>,
    popover: Entity<Popover>,
    tooltip: Entity<Tooltip>,
    toasts: Entity<ToastStack>,
    dialog_focus: FocusHandle,
    dialog_open: bool,
    palette: Option<(Entity<CommandPalette>, Subscription)>,
    last_action: SharedString,
}

impl Gallery {
    pub fn new(page: Page, window: &mut Window, cx: &mut Context<Self>) -> Gallery {
        let t = theme(cx);
        let dock = build_dock(window, cx);
        let data_split = build_data(cx);
        let select = cx.new(|cx| Select::new(data::footprints(), Some(1), cx));
        let kind = cx.new(|cx| Select::new(data::kinds(), None, cx).placeholder("Part kind"));
        let combobox =
            cx.new(|cx| Combobox::new(data::footprints(), window, cx).placeholder("Footprint…", window, cx));
        let slider = cx.new(|cx| Slider::new(0.35, Range::new(0.0, 1.0, 0.0), cx).label("Opacity"));
        let slider_stepped = cx.new(|cx| {
            Slider::new(8.0, Range::new(0.0, 20.0, 1.0), cx)
                .label("Grid")
                .decimals(0)
        });
        let text = cx.new(|cx| TextInput::new(window, cx).placeholder("Part name", window, cx));
        let dialog_search = cx.new(|cx| {
            let mut input = TextInput::new(window, cx).leading_icon(IconName::Search);
            input.set_text("100nF 0402 X7R", window, cx);
            input
        });
        let search = cx.new(|cx| {
            TextInput::new(window, cx)
                .leading_icon(IconName::Search)
                .placeholder("Search parts…", window, cx)
        });
        let text_error = cx.new(|cx| {
            let mut input = TextInput::new(window, cx);
            input.set_text("R 1", window, cx);
            input.set_error(Some("A designator has no spaces".into()), cx);
            input
        });
        let number = cx.new(|cx| {
            NumberInput::new(0.2, Range::new(0.05, 5.0, 0.05), window, cx)
                .decimals(2, window, cx)
                .unit("mm")
        });
        let quantity =
            cx.new(|cx| QuantityField::new(QuantitySpec::of(Dim::RESISTANCE, "Ω"), "10k +- 1%", window, cx));
        let quantity_range =
            cx.new(|cx| QuantityField::new(QuantitySpec::of(Dim::VOLTAGE, "V"), "3V .. 3.6V", window, cx));
        let quantity_bad = cx.new(|cx| {
            let mut field = QuantityField::new(QuantitySpec::of(Dim::CAPACITANCE, "F"), "100nF", window, cx);
            field.set_text("100 nQ", window, cx);
            field
        });
        let weak = cx.entity().downgrade();
        let note = move |what: &'static str| {
            let weak = weak.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |this, cx| {
                    this.last_action = format!("Menu: {what}").into();
                    cx.notify();
                });
            }
        };
        let menu_items = {
            let note = note.clone();
            move || {
                vec![
                    MenuItem::Header("Edit".into()),
                    MenuItem::action("Undo", note("Undo"))
                        .icon(IconName::Undo)
                        .keys("ctrl-z"),
                    MenuItem::action("Redo", note("Redo"))
                        .icon(IconName::Redo)
                        .keys("ctrl-shift-z"),
                    MenuItem::Separator,
                    MenuItem::action("Copy", note("Copy"))
                        .icon(IconName::Copy)
                        .keys("ctrl-c"),
                    MenuItem::action("Delete", note("Delete"))
                        .icon(IconName::Trash)
                        .keys("delete"),
                    MenuItem::action("Lock position", note("Lock"))
                        .icon(IconName::Lock)
                        .disabled(true),
                    MenuItem::Separator,
                    MenuItem::action("Show ratsnest", note("Ratsnest")).checked(true),
                ]
            }
        };
        let menu = cx.new(|cx| Menu::new(menu_items(), cx));
        let menu_button = {
            let items = menu_items.clone();
            cx.new(|_| MenuButton::new("Edit", move |_, _| items()).icon(IconName::Ellipsis))
        };
        let context_target = panel(cx, |_, cx| {
            let t = theme(cx);
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px16(t.radii.md))
                .border_1()
                .border_dashed()
                .border_color(color(t.colors.border_strong))
                .child(Label::new("Right-click here").muted())
                .into_any_element()
        });
        let context_menu = {
            let items = menu_items.clone();
            cx.new(|_| ContextMenu::new(context_target, move |_, _| items()))
        };
        let popover_content = panel(cx, |_, cx| {
            let t = theme(cx);
            div()
                .w(px(240.))
                .flex()
                .flex_col()
                .gap(px16(t.spacing.sm))
                .child(Label::new("Net class").size(LabelSize::Strong))
                .child(
                    Label::new("Power nets use 0.4 mm tracks and 0.2 mm clearance.")
                        .size(LabelSize::Small)
                        .muted(),
                )
                .child(
                    row()
                        .child(SeverityBadge::new(Severity::Info).label("Power"))
                        .child(ColorSwatch::new(t.eda.net(1)).label("+3V3")),
                )
                .into_any_element()
        });
        let popover = cx.new(|cx| Popover::new("Net class", popover_content, cx).icon(IconName::Cable));
        let tooltip = cx.new(|_| Tooltip::new("Zoom to fit", Some("ctrl-0".into())));
        let toasts = cx.new(|_| ToastStack::new());
        let mut gallery = Gallery {
            page,
            focus: cx.focus_handle(),
            dock,
            data_split,
            select,
            kind,
            combobox,
            slider,
            slider_stepped,
            text,
            search,
            dialog_search,
            text_error,
            number,
            quantity,
            quantity_range,
            quantity_bad,
            checks: [CheckState::Checked, CheckState::Unchecked, CheckState::Mixed],
            radio: 1,
            switches: [true, false],
            toggle_grid: true,
            menu,
            menu_button,
            context_menu,
            popover,
            tooltip,
            toasts,
            dialog_focus: cx.focus_handle(),
            dialog_open: false,
            palette: None,
            last_action: format!("Theme: {}", t.appearance.name()).into(),
        };
        gallery.enter(page, window, cx);
        gallery
    }

    /// Opens what a page shows open (for screenshots of overlays).
    fn enter(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.dialog_open = page == Page::Dialog;
        if page == Page::Dialog {
            self.dialog_focus.focus(window, cx);
        }
        if page == Page::Palette {
            self.open_palette(window, cx);
        } else {
            self.palette = None;
        }
        if page == Page::Inputs {
            self.combobox.update(cx, |c, cx| c.set_open(true, cx));
        }
        if page == Page::Overlays {
            self.popover.update(cx, |p, cx| p.set_open(true, window, cx));
            self.toasts.update(cx, |s, cx| {
                if s.is_empty() {
                    s.push(
                        Toast::new(Severity::Success, "Design rule check passed")
                            .body("0 errors, 2 warnings")
                            .sticky(),
                        cx,
                    );
                    s.push(
                        Toast::new(Severity::Error, "Export failed")
                            .body("gerber: layer In3.Cu is not defined")
                            .sticky(),
                        cx,
                    );
                }
            });
        }
        cx.notify();
    }

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let palette = cx.new(|cx| {
            let mut p = CommandPalette::new(data::commands(), window, cx);
            if self.page == Page::Palette {
                p.set_query("zoom", window, cx);
            }
            p
        });
        let subscription = cx.subscribe_in(&palette, window, |this, _, event: &PaletteEvent, window, cx| {
            if let PaletteEvent::Run(id) = event {
                this.last_action = format!("Command: {id}").into();
                if id.as_ref() == "view.toggle_theme" {
                    this.toggle_theme(window, cx);
                }
            }
            this.palette = None;
            this.focus.focus(window, cx);
            cx.notify();
        });
        self.palette = Some((palette, subscription));
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let t = theme(cx);
        let next = Theme::new(t.appearance.toggled(), t.density);
        self.last_action = format!("Theme: {}", next.appearance.name()).into();
        zap_ui::kit::set_theme(cx, next);
    }

    fn header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let dark = t.appearance == Appearance::Dark;
        let mut pages = ToolbarGroup::new();
        for page in Page::ALL {
            pages = pages.child(
                Button::new(SharedString::from(format!("page-{}", page.name())), page.title())
                    .ghost()
                    .selected(self.page == page)
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, window, cx| this.enter(page, window, cx)),
                    ),
            );
        }
        Toolbar::new()
            .group(
                ToolbarGroup::new()
                    .child(Icon::new(IconName::Zap).color(t.colors.accent_text))
                    .child(Label::new("zap-ui gallery").size(LabelSize::Strong)),
            )
            .group(pages)
            .end(
                IconButton::new(
                    "palette",
                    IconName::Command,
                    commands::tooltip("Command palette", CommandId::OpenPalette),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_palette(window, cx))),
            )
            .end(
                IconButton::new(
                    "theme",
                    if dark { IconName::Sun } else { IconName::Moon },
                    commands::tooltip("Toggle dark mode", CommandId::ToggleTheme),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_theme(window, cx))),
            )
            .into_any_element()
    }

    fn inputs(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let buttons = section(
            &t,
            "Buttons",
            "Primary, secondary, ghost, danger; small; icon buttons; toggle buttons; disabled. Enter or Space press a focused button.",
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    row()
                        .child(Button::new("b1", "Run checks").primary().icon(IconName::Play))
                        .child(Button::new("b2", "Export…"))
                        .child(Button::new("b3", "Cancel").ghost())
                        .child(Button::new("b4", "Delete part").danger().icon(IconName::Trash))
                        .child(Button::new("b5", "Disabled").disabled(true)),
                )
                .child(
                    row()
                        .child(Button::new("b6", "Small").size(ButtonSize::Small))
                        .child(
                            Button::new("b7", "Small primary")
                                .primary()
                                .size(ButtonSize::Small),
                        )
                        .child(IconButton::new("i1", IconName::ZoomIn, "Zoom in"))
                        .child(IconButton::new("i2", IconName::ZoomOut, "Zoom out"))
                        .child(
                            IconButton::new("i3", IconName::Settings, "Settings")
                                .variant(zap_ui::kit::ButtonVariant::Secondary),
                        )
                        .child(
                            Button::new("toggle-grid", "Grid")
                                .icon(IconName::Table)
                                .selected(self.toggle_grid)
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.toggle_grid = !this.toggle_grid;
                                    cx.notify();
                                })),
                        )
                        .child(IconButton::new("i4", IconName::Eye, "Visible").selected(true)),
                ),
        );
        let choices = section(
            &t,
            "Checkbox, radio, switch",
            "Space toggles the focused control; a checkbox can be mixed.",
            div()
                .flex()
                .gap(px(32.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .children((0..3).map(|i| {
                            let label = ["Show pads", "Show vias", "All layers (mixed)"][i];
                            Checkbox::new(("check", i), self.checks[i])
                                .label(label)
                                .on_change(cx.listener(move |this, state: &CheckState, _, cx| {
                                    this.checks[i] = *state;
                                    cx.notify();
                                }))
                        }))
                        .child(
                            Checkbox::new("check-disabled", true)
                                .label("Locked")
                                .disabled(true),
                        ),
                )
                .child(
                    RadioGroup::new("units", ["Millimetres", "Mils", "Inches"])
                        .selected(Some(self.radio))
                        .on_change(cx.listener(|this, i: &usize, _, cx| {
                            this.radio = *i;
                            cx.notify();
                        })),
                )
                .child(div().flex().flex_col().children((0..2).map(|i| {
                    let label = ["Snap to grid", "Auto-route"][i];
                    Switch::new(("switch", i), self.switches[i])
                        .label(label)
                        .on_change(cx.listener(move |this, on: &bool, _, cx| {
                            this.switches[i] = *on;
                            cx.notify();
                        }))
                }))),
        );
        let fields = section(
            &t,
            "Text, number and quantity",
            "The quantity field reads values with units and tolerances (10k +- 1% becomes 10kΩ ± 1%) and shows why a value does not parse.",
            div()
                .grid()
                .grid_cols(2)
                .gap(px(12.))
                .child(labelled("Name", self.text.clone()))
                .child(labelled("Search", self.search.clone()))
                .child(labelled("Designator (error)", self.text_error.clone()))
                .child(labelled("Track width", self.number.clone()))
                .child(labelled("Resistance", self.quantity.clone()))
                .child(labelled("Supply range", self.quantity_range.clone()))
                .child(labelled("Capacitance (error)", self.quantity_bad.clone())),
        );
        let pickers = section(
            &t,
            "Select, combobox, slider",
            "Up, Down or Enter open a select; a combobox filters while typing.",
            div()
                .grid()
                .grid_cols(2)
                .gap(px(12.))
                .child(labelled("Footprint", self.select.clone()))
                .child(labelled("Kind", self.kind.clone()))
                .child(self.slider.clone())
                .child(self.slider_stepped.clone())
                .child(labelled("Package (combobox, open)", self.combobox.clone())),
        );
        ScrollArea::new("inputs-scroll")
            .child(
                div()
                    .p(px(16.))
                    .grid()
                    .grid_cols(2)
                    .gap(px(16.))
                    .child(buttons)
                    .child(choices)
                    .child(fields)
                    .child(pickers),
            )
            .into_any_element()
    }

    fn overlays(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        ScrollArea::new("overlays-scroll")
            .child(
                div()
                    .p(px(16.))
                    .grid()
                    .grid_cols(3)
                    .gap(px(16.))
                    .child(section(
                        &t,
                        "Menu",
                        "Up/Down, Enter, Escape; disabled items are skipped. The button opens the same menu.",
                        div()
                            .flex()
                            .gap(px(16.))
                            .items_start()
                            .child(self.menu.clone())
                            .child(self.menu_button.clone()),
                    ))
                    .child(section(
                        &t,
                        "Context menu",
                        "Right-click or Shift+F10.",
                        div().h(px(160.)).child(self.context_menu.clone()),
                    ))
                    .child(section(
                        &t,
                        "Popover",
                        "Escape or a click outside closes it.",
                        div().h(px(200.)).child(self.popover.clone()),
                    ))
                    .child(section(
                        &t,
                        "Tooltip",
                        "Hover the buttons; the specimen shows the look.",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                row()
                                    .child(IconButton::new("tip1", IconName::ZoomIn, "Zoom in"))
                                    .child(
                                        div()
                                            .id("tip2")
                                            .child(Button::new("tip2b", "Hover me"))
                                            .tooltip(Tooltip::with_keys("Zoom to fit", "ctrl-0")),
                                    ),
                            )
                            .child(div().flex().child(self.tooltip.clone())),
                    ))
                    .child(section(
                        &t,
                        "Dialog and command palette",
                        "Modal: Tab stays inside, Escape closes.",
                        row()
                            .child(Button::new("open-dialog", "Open dialog").on_click(cx.listener(
                                |this, _: &ClickEvent, window, cx| {
                                    this.dialog_open = true;
                                    this.dialog_focus.focus(window, cx);
                                    cx.notify();
                                },
                            )))
                            .child(
                                Button::new("open-palette", "Command palette")
                                    .icon(IconName::Command)
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.open_palette(window, cx)
                                    })),
                            ),
                    ))
                    .child(section(
                        &t,
                        "Toast",
                        "Bottom right; info toasts time out, these two are sticky.",
                        row()
                            .child(Button::new("toast-info", "Info toast").on_click(cx.listener(
                                |this, _: &ClickEvent, _, cx| {
                                    this.toasts.update(cx, |s, cx| {
                                        s.push(Toast::new(Severity::Info, "Saved").body("board.zap"), cx)
                                    });
                                },
                            )))
                            .child(Button::new("toast-warn", "Warning toast").on_click(cx.listener(
                                |this, _: &ClickEvent, _, cx| {
                                    this.toasts.update(cx, |s, cx| {
                                        s.push(
                                            Toast::new(Severity::Warning, "2 unrouted nets")
                                                .body("USB_DP, USB_DM"),
                                            cx,
                                        )
                                    });
                                },
                            ))),
                    )),
            )
            .into_any_element()
    }

    fn display(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let eda = t.eda;
        let type_scale = [
            ("Heading", LabelSize::Heading),
            ("Title", LabelSize::Title),
            ("Strong body", LabelSize::Strong),
            ("Body text", LabelSize::Body),
            ("Small text", LabelSize::Small),
            ("Caption", LabelSize::Caption),
            ("Mono 10kΩ ± 1%", LabelSize::Mono),
        ];
        let layers = data::layers(&eda);
        ScrollArea::new("display-scroll")
            .child(
                div()
                    .p(px(16.))
                    .grid()
                    .grid_cols(2)
                    .gap(px(16.))
                    .child(section(
                        &t,
                        "Labels",
                        "The type scale (IBM Plex Sans and Mono).",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .children(
                                type_scale
                                    .iter()
                                    .map(|(text, size)| Label::new(*text).size(*size)),
                            )
                            .child(Label::new("Muted label").muted()),
                    ))
                    .child(section(
                        &t,
                        "Badges and keybindings",
                        "Severity badges for findings; keybinding hints for menus and tooltips.",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(row().children(Severity::ALL.iter().map(|s| SeverityBadge::new(*s))))
                            .child(
                                row()
                                    .child(SeverityBadge::new(Severity::Error).label("3 errors"))
                                    .child(SeverityBadge::new(Severity::Warning).label("12 warnings")),
                            )
                            .child(
                                row()
                                    .child(KeyHint::new("ctrl-shift-p"))
                                    .child(KeyHint::new("cmd-k cmd-s"))
                                    .child(KeyHint::new("alt-enter"))
                                    .child(KeyHint::new("escape"))
                                    .child(KeyHint::new("ctrl--")),
                            ),
                    ))
                    .child(section(
                        &t,
                        "Icons",
                        "Lucide icons, tinted with the text colour.",
                        row().children(IconName::ALL.iter().map(|i| {
                            div()
                                .id(SharedString::new_static(i.name()))
                                .p(px(4.))
                                .rounded(px16(t.radii.sm))
                                .hover(|s| s.bg(color(t.colors.hover)))
                                .tooltip(Tooltip::text(i.name()))
                                .child(Icon::new(*i).size(16))
                        })),
                    ))
                    .child(section(
                        &t,
                        "Colour swatches",
                        "The EDA palette: net colours and board layers.",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                row().children(
                                    eda.nets
                                        .iter()
                                        .enumerate()
                                        .map(|(i, c)| ColorSwatch::new(*c).size(18).label(format!("N{i}"))),
                                ),
                            )
                            .child(row().children(layers.into_iter().map(|l| {
                                ColorSwatch::new(l.swatch.unwrap_or(eda.highlight)).label(l.label)
                            }))),
                    ))
                    .child(section(
                        &t,
                        "Empty and loading",
                        "What a panel shows with nothing in it or while it waits.",
                        div()
                            .flex()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex_1()
                                    .rounded(px16(t.radii.md))
                                    .bg(color(t.colors.sunken))
                                    .child(
                                        EmptyState::new(IconName::Inbox, "No findings")
                                            .hint("Run the checks to see errors and warnings.")
                                            .action(
                                                Button::new("run-empty", "Run checks")
                                                    .primary()
                                                    .size(ButtonSize::Small),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .rounded(px16(t.radii.md))
                                    .bg(color(t.colors.sunken))
                                    .child(LoadingState::new("Resolving parts…")),
                            ),
                    ))
                    .child(section(
                        &t,
                        "Status items",
                        "Status bar contents; the window's status bar is below.",
                        row()
                            .child(StatusItem::severity("errors", Severity::Error, 3, cx))
                            .child(StatusItem::severity("warnings", Severity::Warning, 12, cx))
                            .child(StatusItem::new("at", "x 12.70 mm  y 8.20 mm").icon(IconName::Ruler))
                            .child(Spinner::new().size(14)),
                    )),
            )
            .into_any_element()
    }
}

fn labelled(label: &str, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(Label::new(label.to_owned()).size(LabelSize::Small).muted())
        .child(control)
}

fn dock_panel<V: Render + Focusable>(
    id: &'static str,
    title: &'static str,
    icon: IconName,
    view: &Entity<V>,
    cx: &App,
) -> DockPanel {
    DockPanel {
        id: id.into(),
        title: title.into(),
        icon,
        keys: None,
        view: view.clone().into(),
        focus: view.focus_handle(cx),
    }
}
fn build_dock(window: &mut Window, cx: &mut Context<Gallery>) -> Entity<Dock> {
    let t = theme(cx);
    let tree = cx.new(|cx| {
        let mut model = TreeModel::new(data::hierarchy());
        model.set_expanded("top", true);
        model.set_expanded("top/psu", true);
        let mut view = TreeView::new(model, cx);
        view.select("top/psu/R1", cx);
        view
    });
    let nets = cx.new(|cx| {
        let mut list = VirtualList::new("nets", data::nets(&t.eda), cx);
        list.select(Some(1), cx);
        list
    });
    let layers = cx.new(|cx| VirtualList::new("layers", data::layers(&t.eda), cx));
    let left = vec![
        dock_panel("hierarchy", "Hierarchy", IconName::ListTree, &tree, cx),
        dock_panel("nets", "Nets", IconName::Cable, &nets, cx),
        dock_panel("layers", "Layers", IconName::Layers, &layers, cx),
    ];
    let board = panel(cx, |_, cx| board_canvas(cx).into_any_element());
    let schematic = panel(cx, |_, _| {
        EmptyState::new(IconName::Palette, "Schematic")
            .hint("Drag a tab here from another pane.")
            .into_any_element()
    });
    let center = cx.new(|cx| {
        TabPane::new(
            vec![
                Tab::new("board", "board.zap", board).icon(IconName::Layers),
                Tab::new("schematic", "power.zap", schematic).icon(IconName::Zap),
            ],
            cx,
        )
    });
    let value =
        cx.new(|cx| QuantityField::new(QuantitySpec::of(Dim::RESISTANCE, "Ω"), "100k +- 1%", window, cx));
    let footprint = cx.new(|cx| Select::new(data::footprints(), Some(1), cx));
    let rotation = cx.new(|cx| {
        NumberInput::new(90.0, Range::new(0.0, 359.0, 1.0), window, cx)
            .decimals(0, window, cx)
            .unit("°")
    });
    let inspector = panel(cx, move |_, cx| {
        let t = theme(cx);
        ScrollArea::new("inspector")
            .child(
                PropertyGrid::new()
                    .group(
                        PropertyGroup::new("Part")
                            .property(Property::text("Path", "top/psu/R1"))
                            .property(Property::text("Kind", "Resistor"))
                            .property(
                                Property::new("Value", value.clone())
                                    .modified()
                                    .hint("Parsed by zap_base::units"),
                            )
                            .property(Property::new("Footprint", footprint.clone())),
                    )
                    .group(
                        PropertyGroup::new("Placement")
                            .property(Property::text("Position", "12.70, 8.20 mm"))
                            .property(Property::new("Rotation", rotation.clone()))
                            .property(Property::new("Side", Switch::new("side", false).label("Bottom"))),
                    )
                    .group(
                        PropertyGroup::new("Net")
                            .property(Property::new(
                                "Pin 1",
                                ColorSwatch::new(t.eda.net(13)).label("FB"),
                            ))
                            .property(Property::new(
                                "Pin 2",
                                ColorSwatch::new(t.eda.net(0)).label("GND"),
                            )),
                    ),
            )
            .into_any_element()
    });
    let findings = cx.new(|cx| TableView::new(data::findings(), cx));
    let log = panel(cx, |_, cx| {
        let t = theme(cx);
        ScrollArea::new("log")
            .child(
                text_style(div(), t.text.mono)
                    .font_family(t.text.mono_family)
                    .p(px(8.))
                    .text_color(color(t.colors.text_muted))
                    .children((0..60).map(|i| {
                        div().child(format!(
                            "[{:>4}.{:03}] compile: phase {} done",
                            i / 10,
                            (i * 37) % 1000,
                            i % 7
                        ))
                    })),
            )
            .into_any_element()
    });
    let still = |id: &'static str, title: &'static str, icon, view, cx: &mut Context<Gallery>| DockPanel {
        id: id.into(),
        title: title.into(),
        icon,
        keys: None,
        view,
        focus: cx.focus_handle(),
    };
    let right = vec![
        still("inspector", "Inspector", IconName::Settings, inspector, cx),
        dock_panel("findings", "Findings", IconName::TriangleAlert, &findings, cx),
        still("log", "Log", IconName::File, log, cx),
    ];
    let area = cx.new(|cx| TabArea::new(center, cx));
    cx.new(|cx| Dock::new(area.into(), left, right, cx))
}

fn build_data(cx: &mut Context<Gallery>) -> Entity<SplitView> {
    let t = theme(cx);
    let bom = cx.new(|cx| {
        let mut table = TableView::new(data::bom(2000), cx);
        table.model_mut(cx).cycle_sort(0);
        table
            .model_mut(cx)
            .click(2, zap_ui::kit::SelectModifiers::default());
        table.model_mut(cx).click(
            4,
            zap_ui::kit::SelectModifiers {
                range: true,
                toggle: false,
            },
        );
        table
    });
    let tree = cx.new(|cx| {
        let mut view = TreeView::new(TreeModel::new(data::hierarchy()), cx);
        view.expand_all(cx);
        view
    });
    let nets = cx.new(|cx| VirtualList::new("nets-data", data::nets(&t.eda), cx));
    let titled = |cx: &mut App, title: &'static str, caption: &'static str, view: AnyView| {
        panel(cx, move |_, cx| {
            let t = theme(cx);
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(12.))
                .bg(color(t.colors.surface))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(Label::new(title).size(LabelSize::Title))
                        .child(Label::new(caption).size(LabelSize::Small).muted()),
                )
                .child(div().flex_1().min_h_0().child(view.clone()))
                .into_any_element()
        })
    };
    let panes = vec![
        titled(
            cx,
            "Table",
            "BOM, 2000 rows: click headers to sort, drag their edges, shift/ctrl-click.",
            bom.into(),
        ),
        titled(
            cx,
            "Tree",
            "Hierarchy: Left/Right collapse and expand.",
            tree.into(),
        ),
        titled(cx, "List", "5015 nets, virtualized.", nets.into()),
    ];
    cx.new(|cx| {
        SplitView::new(
            Axis::Horizontal,
            panes,
            SplitSizes::new(vec![
                Pane::new(640.0).min(300.0),
                Pane::new(380.0).min(200.0).collapsible(),
                Pane::new(380.0).min(160.0),
            ]),
            cx,
        )
    })
}

/// A stand-in for the board canvas: a grid, a board outline, pads and tracks in layer colours.
fn board_canvas(cx: &App) -> impl IntoElement {
    let t = theme(cx);
    let layers = t.eda.layers;
    let nets = t.eda.nets;
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<gpui::Pixels>, _, window, _| {
            window.paint_quad(fill(bounds, color(layers.canvas)));
            let step = 20.0;
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let mut x = 0.0;
            while x < w {
                window.paint_quad(fill(
                    Bounds::new(
                        bounds.origin + point(px(x), px(0.)),
                        size(px(1.), bounds.size.height),
                    ),
                    color(layers.grid),
                ));
                x += step;
            }
            let mut y = 0.0;
            while y < h {
                window.paint_quad(fill(
                    Bounds::new(
                        bounds.origin + point(px(0.), px(y)),
                        size(bounds.size.width, px(1.)),
                    ),
                    color(layers.grid),
                ));
                y += step;
            }
            let o = bounds.origin + point(px(60.), px(40.));
            let rect =
                |x: f32, y: f32, w: f32, h: f32| Bounds::new(o + point(px(x), px(y)), size(px(w), px(h)));
            // Outline.
            for r in [
                rect(0., 0., 420., 2.),
                rect(0., 280., 422., 2.),
                rect(0., 0., 2., 280.),
                rect(420., 0., 2., 280.),
            ] {
                window.paint_quad(fill(r, color(layers.edge_cuts)));
            }
            // Tracks.
            window.paint_quad(fill(rect(80., 98., 200., 4.), color(layers.copper_top)));
            window.paint_quad(fill(rect(278., 60., 4., 42.), color(layers.copper_top)));
            window.paint_quad(fill(rect(120., 178., 220., 4.), color(layers.copper_bottom)));
            window.paint_quad(fill(rect(150., 130., 4., 50.), color(layers.copper_bottom)));
            // Pads with net colours.
            for (i, (x, y)) in [
                (70., 90.),
                (270., 50.),
                (110., 170.),
                (330., 170.),
                (140., 120.),
                (200., 220.),
            ]
            .iter()
            .enumerate()
            {
                window.paint_quad(
                    fill(rect(*x, *y, 22., 20.), color(nets[i % nets.len()])).corner_radii(px(3.)),
                );
            }
            // Silkscreen.
            window.paint_quad(fill(rect(60., 80., 60., 1.5), color(layers.silkscreen_top)));
            window.paint_quad(fill(rect(250., 40., 60., 1.5), color(layers.silkscreen_top)));
        },
    )
    .size_full()
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let header = self.header(cx);
        let body = match self.page {
            Page::Layout | Page::Palette => {
                let strip = |side| {
                    let dock = self.dock.clone();
                    self.dock.read(cx).strip(
                        side,
                        move |id, _, cx| {
                            dock.update(cx, |d, cx| {
                                if d.is_showing(id, cx) {
                                    d.set_open(side, false, cx);
                                } else {
                                    d.show(id, cx);
                                }
                            });
                        },
                        cx,
                    )
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().child(self.dock.clone()))
                    .child(
                        StatusBar::new()
                            .start(strip(DockSide::Left))
                            .end(strip(DockSide::Right)),
                    )
                    .into_any_element()
            }
            Page::Data => div()
                .size_full()
                .child(self.data_split.clone())
                .into_any_element(),
            Page::Inputs | Page::Dialog => self.inputs(cx),
            Page::Overlays => self.overlays(cx),
            Page::Display => self.display(cx),
        };
        let dialog = self.dialog_open.then(|| {
            let close = cx.listener(|this, _: &ClickEvent, window, cx| {
                this.dialog_open = false;
                this.focus.focus(window, cx);
                cx.notify();
            });
            let close2 = cx.listener(|this, _: &ClickEvent, window, cx| {
                this.dialog_open = false;
                this.last_action = "Dialog: replaced 6 parts".into();
                this.focus.focus(window, cx);
                cx.notify();
            });
            let on_close = cx.listener(|this, _: &(), window, cx| {
                this.dialog_open = false;
                this.focus.focus(window, cx);
                cx.notify();
            });
            Dialog::new("replace", "Replace part", &self.dialog_focus)
                .description("Replace the 100nF capacitors in mcu/decoupling with another part.")
                .body(labelled("Replacement", self.dialog_search.clone()))
                .body(Checkbox::new("dialog-check", true).label("Keep the footprint"))
                .button(Button::new("dialog-cancel", "Cancel").on_click(close))
                .button(
                    Button::new("dialog-ok", "Replace 6 parts")
                        .primary()
                        .on_click(close2),
                )
                .on_close(move |window, cx| on_close(&(), window, cx))
        });
        let _ = window;
        div()
            .id("gallery")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| this.open_palette(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleTheme, window, cx| this.toggle_theme(window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(color(t.colors.background))
            .font_family(t.text.sans_family)
            .text_color(color(t.colors.text))
            .child(header)
            .child(div().flex_1().min_h_0().child(body))
            .child(
                StatusBar::new()
                    .start(StatusItem::severity("errors", Severity::Error, 1, cx))
                    .start(StatusItem::severity("warnings", Severity::Warning, 2, cx))
                    .start(StatusItem::new("action", self.last_action.clone()))
                    .end(StatusItem::new("at", "x 12.70 mm  y 8.20 mm").icon(IconName::Ruler))
                    .end(StatusItem::new(
                        "theme",
                        format!(
                            "{} · {}",
                            t.appearance.name(),
                            match t.density {
                                zap_ui::theme::Density::Compact => "compact",
                                zap_ui::theme::Density::Comfortable => "comfortable",
                            }
                        ),
                    )),
            )
            .child(self.toasts.clone())
            .when_some(self.palette.as_ref(), |d, (p, _)| d.child(p.clone()))
            .when_some(dialog, |d, dialog| d.child(dialog))
    }
}
