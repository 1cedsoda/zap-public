use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyView, App, AppContext as _, Bounds, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window, anchored, deferred, div,
    prelude::FluentBuilder as _, px,
};

use crate::kit::actions::{Cancel, Confirm, OpenMenu, SelectFirst, SelectLast, SelectNext, SelectPrev};
use crate::kit::style::{beside, color, elevation, px16, text_style};
use crate::kit::{Button, Icon, IconName, KeyHint, theme};

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// An entry of a menu.
#[derive(Clone)]
pub enum MenuItem {
    Action {
        label: SharedString,
        icon: Option<IconName>,
        keys: Option<SharedString>,
        disabled: bool,
        /// A check mark before the label (toggles, the current choice of a select).
        checked: bool,
        handler: Handler,
    },
    Separator,
    /// A non-interactive section title.
    Header(SharedString),
}

impl std::fmt::Debug for MenuItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MenuItem::Action { label, .. } => write!(f, "Action({label})"),
            MenuItem::Separator => write!(f, "Separator"),
            MenuItem::Header(h) => write!(f, "Header({h})"),
        }
    }
}

impl MenuItem {
    pub fn action(
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> MenuItem {
        MenuItem::Action {
            label: label.into(),
            icon: None,
            keys: None,
            disabled: false,
            checked: false,
            handler: Rc::new(handler),
        }
    }

    pub fn icon(mut self, new_icon: IconName) -> MenuItem {
        if let MenuItem::Action { icon, .. } = &mut self {
            *icon = Some(new_icon);
        }
        self
    }

    pub fn keys(mut self, new_keys: impl Into<SharedString>) -> MenuItem {
        if let MenuItem::Action { keys, .. } = &mut self {
            *keys = Some(new_keys.into());
        }
        self
    }

    pub fn disabled(mut self, value: bool) -> MenuItem {
        if let MenuItem::Action { disabled, .. } = &mut self {
            *disabled = value;
        }
        self
    }

    pub fn checked(mut self, value: bool) -> MenuItem {
        if let MenuItem::Action { checked, .. } = &mut self {
            *checked = value;
        }
        self
    }

    fn enabled(&self) -> bool {
        matches!(self, MenuItem::Action { disabled: false, .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    /// An item ran, Escape was pressed or the user clicked outside: the owner closes the menu.
    Dismissed,
}

/// A menu panel. Keyboard: Up/Down (skipping separators and disabled items), Home/End, Enter or Space
/// runs the item, Escape dismisses.
pub struct Menu {
    items: Vec<MenuItem>,
    highlighted: Option<usize>,
    focus: FocusHandle,
    min_width: f32,
}

impl EventEmitter<MenuEvent> for Menu {}

impl Menu {
    pub fn new(items: Vec<MenuItem>, cx: &mut Context<Self>) -> Menu {
        let highlighted = items.iter().position(MenuItem::enabled);
        Menu {
            items,
            highlighted,
            focus: cx.focus_handle(),
            min_width: 180.0,
        }
    }

    pub fn min_width(mut self, width: f32) -> Menu {
        self.min_width = width;
        self
    }

    /// Highlights the first item whose label is `label` (the current value of a select).
    pub fn highlight_label(&mut self, label: &str) {
        if let Some(i) = self
            .items
            .iter()
            .position(|i| matches!(i, MenuItem::Action { label: l, .. } if l.as_ref() == label))
        {
            self.highlighted = Some(i);
        }
    }

    fn move_by(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.items.len() as isize;
        if n == 0 {
            return;
        }
        let mut i = self
            .highlighted
            .map_or(if delta > 0 { -1 } else { n }, |h| h as isize);
        for _ in 0..n {
            i = (i + delta).rem_euclid(n);
            if self.items[i as usize].enabled() {
                self.highlighted = Some(i as usize);
                break;
            }
        }
        cx.notify();
    }

    fn edge(&mut self, last: bool, cx: &mut Context<Self>) {
        let found = if last {
            self.items.iter().rposition(MenuItem::enabled)
        } else {
            self.items.iter().position(MenuItem::enabled)
        };
        self.highlighted = found.or(self.highlighted);
        cx.notify();
    }

    fn run(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(MenuItem::Action {
            disabled: false,
            handler,
            ..
        }) = self.items.get(index)
        {
            let handler = handler.clone();
            handler(window, cx);
            cx.emit(MenuEvent::Dismissed);
        }
    }
}

impl Focusable for Menu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let c = t.colors;
        let any_icon = self.items.iter().any(|i| {
            matches!(
                i,
                MenuItem::Action { icon: Some(_), .. } | MenuItem::Action { checked: true, .. }
            )
        });
        div()
            .id("menu")
            .role(gpui::Role::Menu)
            .key_context(crate::kit::actions::context::MENU)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, _, cx| this.edge(false, cx)))
            .on_action(cx.listener(|this, _: &SelectLast, _, cx| this.edge(true, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                if let Some(i) = this.highlighted {
                    this.run(i, window, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(MenuEvent::Dismissed)))
            .on_mouse_down_out(cx.listener(|_, _: &MouseDownEvent, _, cx| cx.emit(MenuEvent::Dismissed)))
            .occlude()
            .min_w(px(self.min_width))
            .flex()
            .flex_col()
            .py(px16(t.spacing.xs))
            .rounded(px16(t.radii.lg))
            .bg(color(c.elevated))
            .border_1()
            .border_color(color(c.border))
            .shadow(elevation(&t))
            .children(self.items.iter().enumerate().map(|(i, item)| {
                match item {
                    MenuItem::Separator => div()
                        .my(px16(t.spacing.xs))
                        .h(px(1.))
                        .bg(color(c.border))
                        .into_any_element(),
                    MenuItem::Header(label) => text_style(div(), t.text.caption)
                        .px(px16(t.spacing.md))
                        .pt(px16(t.spacing.sm))
                        .pb(px16(t.spacing.xxs))
                        .text_color(color(c.text_muted))
                        .child(label.clone())
                        .into_any_element(),
                    MenuItem::Action {
                        label,
                        icon,
                        keys,
                        disabled,
                        checked,
                        ..
                    } => {
                        let highlighted = self.highlighted == Some(i) && !disabled;
                        let lead = if *checked { Some(IconName::Check) } else { *icon };
                        text_style(div(), t.text.body)
                            .id(i)
                            .role(if *checked {
                                gpui::Role::MenuItemCheckBox
                            } else {
                                gpui::Role::MenuItem
                            })
                            .when(*checked, |d| d.aria_toggled(gpui::Toggled::True))
                            .when_some(keys.clone(), |d, keys| d.aria_keyshortcuts(keys))
                            .aria_disabled(*disabled)
                            .aria_label(label.clone())
                            .when(highlighted, |d| d.aria_active_descendant())
                            .mx(px16(t.spacing.xs))
                            .h(px16(t.metrics.row_height + 2))
                            .flex()
                            .items_center()
                            .gap(px16(t.spacing.sm))
                            .px(px16(t.spacing.sm))
                            .rounded(px16(t.radii.sm))
                            .text_color(color(if *disabled { c.text_disabled } else { c.text }))
                            .when(highlighted, |d| d.bg(color(c.selection)))
                            .when(any_icon, |d| {
                                d.child(div().size(px16(t.metrics.icon)).flex_none().when_some(
                                    lead,
                                    |d, icon| {
                                        d.child(Icon::new(icon).color(if *disabled {
                                            c.text_disabled
                                        } else {
                                            c.text
                                        }))
                                    },
                                ))
                            })
                            .child(div().flex_1().child(label.clone()))
                            .when_some(keys.clone(), |d, k| d.child(KeyHint::new(k)))
                            .when(!disabled, |d| {
                                d.cursor_pointer()
                                    .on_mouse_move(cx.listener(
                                        move |this, _: &gpui::MouseMoveEvent, _, cx| {
                                            if this.highlighted != Some(i) {
                                                this.highlighted = Some(i);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        this.run(i, window, cx)
                                    }))
                            })
                            .into_any_element()
                    }
                }
            }))
    }
}

/// The open menu of a [`MenuButton`] or [`ContextMenu`].
struct OpenMenu_ {
    menu: Entity<Menu>,
    _subscription: Subscription,
}

fn open_menu<T: 'static>(
    items: Vec<MenuItem>,
    window: &mut Window,
    cx: &mut Context<T>,
    on_dismiss: fn(&mut T, &mut Context<T>),
) -> OpenMenu_ {
    let menu = cx.new(|cx| Menu::new(items, cx));
    // The keyboard goes back to where it was, unless the chosen item moved it (into a dialog).
    let before = window.focused(cx);
    let subscription = cx.subscribe_in(&menu, window, move |this, menu, _: &MenuEvent, window, cx| {
        if let Some(before) = before.as_ref().filter(|_| menu.read(cx).focus.is_focused(window)) {
            before.focus(window, cx);
        }
        on_dismiss(this, cx)
    });
    crate::kit::style::focus_when_shown(&menu.read(cx).focus.clone(), window, cx);
    OpenMenu_ {
        menu,
        _subscription: subscription,
    }
}

type ItemsBuilder = Rc<dyn Fn(&mut Window, &mut App) -> Vec<MenuItem>>;

/// A button that opens a menu below it.
pub struct MenuButton {
    label: SharedString,
    icon: Option<IconName>,
    items: ItemsBuilder,
    open: Option<OpenMenu_>,
    anchor: Rc<Cell<Bounds<Pixels>>>,
}

impl MenuButton {
    pub fn new(
        label: impl Into<SharedString>,
        items: impl Fn(&mut Window, &mut App) -> Vec<MenuItem> + 'static,
    ) -> MenuButton {
        MenuButton {
            label: label.into(),
            icon: None,
            items: Rc::new(items),
            open: None,
            anchor: Rc::new(Cell::new(Bounds::default())),
        }
    }

    pub fn icon(mut self, icon: IconName) -> MenuButton {
        self.icon = Some(icon);
        self
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = (self.items)(window, cx);
        self.open = Some(open_menu(items, window, cx, |this: &mut MenuButton, cx| {
            this.open = None;
            cx.notify();
        }));
        cx.notify();
    }
}

impl Render for MenuButton {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let anchor = self.anchor.clone();
        let weak = cx.entity().downgrade();
        let mut button = Button::new("menu-button", self.label.clone())
            .expanded(self.open.is_some())
            .on_click(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.open.is_some() {
                        this.open = None;
                        cx.notify();
                    } else {
                        this.open(window, cx);
                    }
                });
            });
        if let Some(icon) = self.icon {
            button = button.icon(icon);
        }
        div()
            .relative()
            .flex()
            .flex_none()
            .on_action(cx.listener(|this, _: &OpenMenu, window, cx| this.open(window, cx)))
            .child(button)
            .child(crate::kit::style::track_bounds(anchor))
            .when_some(self.open.as_ref(), |d, open| {
                d.child(deferred(beside(self.anchor.get(), px(4.)).child(open.menu.clone())).with_priority(1))
            })
    }
}

/// Wraps content with a right-click menu (also Shift+F10 when the content has focus).
pub struct ContextMenu {
    content: AnyView,
    items: ItemsBuilder,
    open: Option<(OpenMenu_, Point<Pixels>)>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl ContextMenu {
    pub fn new(
        content: AnyView,
        items: impl Fn(&mut Window, &mut App) -> Vec<MenuItem> + 'static,
    ) -> ContextMenu {
        ContextMenu {
            content,
            items: Rc::new(items),
            open: None,
            bounds: Rc::new(Cell::new(Bounds::default())),
        }
    }

    pub fn open_at(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let items = (self.items)(window, cx);
        if items.is_empty() {
            return;
        }
        let menu = open_menu(items, window, cx, |this: &mut ContextMenu, cx| {
            this.open = None;
            cx.notify();
        });
        self.open = Some((menu, position));
        cx.notify();
    }
}

impl Render for ContextMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cell = self.bounds.clone();
        div()
            .relative()
            .size_full()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, window, cx| this.open_at(e.position, window, cx)),
            )
            .on_action(cx.listener(|this, _: &OpenMenu, window, cx| {
                let origin = this.bounds.get().center();
                this.open_at(origin, window, cx)
            }))
            .child(self.content.clone())
            .child(crate::kit::style::track_bounds(cell))
            .when_some(self.open.as_ref(), |d, (open, position)| {
                d.child(
                    deferred(
                        anchored()
                            .position(*position)
                            .snap_to_window_with_margin(px(8.))
                            .child(open.menu.clone()),
                    )
                    .with_priority(1),
                )
            })
    }
}
