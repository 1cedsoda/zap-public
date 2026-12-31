use gpui::{
    AnyView, App, AppContext as _, ClickEvent, Context, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};

use crate::i18n::Text;
use crate::kit::actions::{SelectFirst, SelectLast, SelectNext, SelectPrev};
use crate::kit::style::{color, elevation, px16, text_style};
use crate::kit::{EmptyState, Icon, IconButton, IconName, theme};

/// A tab: a title, an optional icon, the view it shows.
#[derive(Clone)]
pub struct Tab {
    pub id: SharedString,
    pub title: Text,
    pub icon: Option<IconName>,
    pub content: AnyView,
    pub closable: bool,
}

impl std::fmt::Debug for Tab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tab")
            .field("id", &self.id)
            .field("title", &self.title)
            .finish()
    }
}

impl Tab {
    pub fn new(id: impl Into<SharedString>, title: impl Into<Text>, content: AnyView) -> Tab {
        Tab {
            id: id.into(),
            title: title.into(),
            icon: None,
            content,
            closable: true,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Tab {
        self.icon = Some(icon);
        self
    }

    pub fn pinned(mut self) -> Tab {
        self.closable = false;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabEvent {
    Activated(SharedString),
    Closed(SharedString),
    /// A tab was dropped here from another pane.
    Received(SharedString),
    /// This pane has no tabs left.
    Emptied,
    /// A tab was dropped on an edge of this pane's content: the pane wants a new pane on that side holding
    /// it ([`TabPane::take_split`]); a [`crate::kit::TabArea`] makes the split.
    Split(Edge),
    /// The mouse went down somewhere in this pane.
    Pressed,
    /// A tab was clicked: its content takes the keyboard. With the arrow keys the strip keeps it.
    Clicked,
}

/// A side of a pane, where a dropped tab opens a new pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// What is dragged when a tab is dragged.
#[derive(Clone)]
struct DraggedTab {
    pane: WeakEntity<TabPane>,
    index: usize,
    title: SharedString,
    icon: Option<IconName>,
}

struct TabGhost {
    title: SharedString,
    icon: Option<IconName>,
}

impl Render for TabGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        text_style(div(), t.text.body)
            .flex()
            .items_center()
            .gap(px16(t.spacing.sm))
            .px(px16(t.spacing.md))
            .h(px16(t.metrics.bar_height - 4))
            .rounded(px16(t.radii.md))
            .bg(color(t.colors.elevated))
            .border_1()
            .border_color(color(t.colors.focus_ring))
            .shadow(elevation(&t))
            .text_color(color(t.colors.text))
            .when_some(self.icon, |d, icon| d.child(Icon::new(icon).muted()))
            .child(self.title.clone())
    }
}

/// A pane of tabs. Tabs can be dragged to reorder them or onto another pane (its strip or its content)
/// to move them there. The strip is focusable: Left/Right switch tabs, Home/End jump.
pub struct TabPane {
    tabs: Vec<Tab>,
    active: usize,
    focus: FocusHandle,
    /// Around the whole pane: strip, buttons and content.
    inside: FocusHandle,
    empty_hint: Text,
    /// A tab dropped on an edge, waiting for the area to put it in a new pane.
    split: Option<(Tab, Edge)>,
    /// A [`crate::kit::TabArea`] holds this pane: it can be split.
    in_area: bool,
    /// The pane tabs open in; its active tab carries the accent.
    current: bool,
}

impl EventEmitter<TabEvent> for TabPane {}

impl TabPane {
    pub fn new(tabs: Vec<Tab>, cx: &mut Context<Self>) -> TabPane {
        TabPane {
            tabs,
            active: 0,
            focus: cx.focus_handle().tab_stop(true),
            inside: cx.focus_handle(),
            empty_hint: Text::of("tabs-drop-here"),
            split: None,
            in_area: false,
            current: true,
        }
    }

    /// Whether the keyboard is anywhere in this pane (as last drawn).
    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.inside.contains_focused(window, cx)
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub(crate) fn set_in_area(&mut self) {
        self.in_area = true;
    }

    pub(crate) fn set_current(&mut self, current: bool, cx: &mut Context<Self>) {
        if self.current != current {
            self.current = current;
            cx.notify();
        }
    }

    pub fn active(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub fn add(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        cx.notify();
    }

    /// Puts `tab` where the tab at `index` is and shows it.
    pub fn replace(&mut self, index: usize, tab: Tab, cx: &mut Context<Self>) {
        if let Some(old) = self.tabs.get_mut(index) {
            *old = tab;
            self.activate(index, cx);
        }
    }
    pub fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get(index) {
            self.active = index;
            cx.emit(TabEvent::Activated(tab.id.clone()));
            cx.notify();
        }
    }

    pub fn close(&mut self, index: usize, cx: &mut Context<Self>) -> Option<Tab> {
        if index >= self.tabs.len() {
            return None;
        }
        let tab = self.tabs.remove(index);
        if self.active > index || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        cx.emit(TabEvent::Closed(tab.id.clone()));
        if self.tabs.is_empty() {
            cx.emit(TabEvent::Emptied);
        }
        cx.notify();
        Some(tab)
    }

    /// Closes the active tab unless it is pinned.
    pub fn close_active(&mut self, cx: &mut Context<Self>) {
        if self.active().is_some_and(|t| t.closable) {
            self.close(self.active, cx);
        }
    }
    /// Moves a tab within this pane to `to` (clamped).
    pub fn reorder(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from >= self.tabs.len() {
            return;
        }
        let active_id = self.active().map(|t| t.id.clone());
        let tab = self.tabs.remove(from);
        let to = to.min(self.tabs.len());
        self.tabs.insert(to, tab);
        self.active = active_id
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
            .unwrap_or(0);
        cx.notify();
    }

    fn receive(&mut self, dragged: &DraggedTab, at: Option<usize>, cx: &mut Context<Self>) {
        let here = cx.entity().downgrade();
        if dragged.pane == here {
            let to = at.unwrap_or(self.tabs.len().saturating_sub(1));
            self.reorder(dragged.index, to, cx);
            return;
        }
        let Some(source) = dragged.pane.upgrade() else {
            return;
        };
        let tab = source.update(cx, |pane, cx| pane.close(dragged.index, cx));
        if let Some(tab) = tab {
            let id = tab.id.clone();
            let at = at.unwrap_or(self.tabs.len()).min(self.tabs.len());
            self.tabs.insert(at, tab);
            self.active = at;
            cx.emit(TabEvent::Received(id));
            cx.notify();
        }
    }

    /// A tab dropped on the edge `edge` of the content: taken from its pane and offered as a split. A pane's
    /// only tab dropped on its own edge stays where it is.
    fn split_drop(&mut self, dragged: &DraggedTab, edge: Edge, cx: &mut Context<Self>) {
        let here = cx.entity().downgrade();
        let tab = if dragged.pane == here {
            if self.tabs.len() < 2 {
                return;
            }
            self.close(dragged.index, cx)
        } else {
            let Some(source) = dragged.pane.upgrade() else {
                return;
            };
            source.update(cx, |pane, cx| pane.close(dragged.index, cx))
        };
        if let Some(tab) = tab {
            self.split = Some((tab, edge));
            cx.emit(TabEvent::Split(edge));
        }
    }

    /// Moves the active tab to a new pane on the side `edge`; `false` when it is the pane's only one (or no
    /// area holds the pane).
    pub fn split_active(&mut self, edge: Edge, cx: &mut Context<Self>) -> bool {
        if !self.in_area || self.tabs.len() < 2 {
            return false;
        }
        let Some(tab) = self.close(self.active, cx) else {
            return false;
        };
        self.split = Some((tab, edge));
        cx.emit(TabEvent::Split(edge));
        true
    }

    /// The tab of the last [`TabEvent::Split`], for the new pane.
    pub fn take_split(&mut self) -> Option<(Tab, Edge)> {
        self.split.take()
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        let n = self.tabs.len() as isize;
        let next = (self.active as isize + delta).rem_euclid(n) as usize;
        self.activate(next, cx);
    }
}

impl Focusable for TabPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TabPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let c = t.colors;
        let strip_focused = self.focus.is_focused(window);
        let count = self.tabs.len();
        let me = cx.entity().downgrade();
        let drop_bg = color(c.drop_target);
        let tabs = self.tabs.iter().enumerate().map(|(i, tab)| {
            let active = i == self.active;
            let dragged = DraggedTab {
                pane: me.clone(),
                index: i,
                title: tab.title.shown(),
                icon: tab.icon,
            };
            text_style(div(), if active { t.text.label } else { t.text.body })
                .id(("tab", i))
                .role(gpui::Role::Tab)
                .aria_label(tab.title.shown())
                .aria_selected(active)
                .aria_position_in_set(i + 1)
                .aria_size_of_set(count)
                .when(active && strip_focused, |d| d.aria_active_descendant())
                .h_full()
                .flex()
                .flex_none()
                .items_center()
                .gap(px16(t.spacing.sm))
                .pl(px16(t.spacing.md))
                .pr(px16(if tab.closable { t.spacing.xs } else { t.spacing.md }))
                .border_r_1()
                .border_color(color(c.border))
                .text_color(color(if active { c.text } else { c.text_muted }))
                .relative()
                .when(active, |d| {
                    d.bg(color(c.sunken)).child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w_full()
                            .h(px(2.))
                            .bg(color(if self.current { c.accent } else { c.border_strong })),
                    )
                })
                .when(!active, |d| d.hover(|s| s.bg(color(c.hover))))
                .when(active && strip_focused, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .w_full()
                            .h(px(2.))
                            .bg(color(c.focus_ring)),
                    )
                })
                .cursor_pointer()
                .when_some(tab.icon, |d, icon| d.child(Icon::new(icon).muted()))
                .child(tab.title.shown())
                .when(tab.closable, |d| {
                    d.child(
                        IconButton::new(("close", i), IconName::X, t!("tabs-close"))
                            .name(t!("tabs-close-one", title = tab.title.shown()))
                            .size(crate::kit::ButtonSize::Small)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.close(i, cx);
                            })),
                    )
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.activate(i, cx);
                    cx.emit(TabEvent::Clicked);
                }))
                .on_drag(dragged, |d: &DraggedTab, _, _, cx| {
                    cx.new(|_| TabGhost {
                        title: d.title.clone(),
                        icon: d.icon,
                    })
                })
                .drag_over::<DraggedTab>(move |s, _, _, _| s.bg(drop_bg))
                .on_drop(cx.listener(move |this, d: &DraggedTab, _, cx| this.receive(d, Some(i), cx)))
        });
        // While a tab is dragged: a quarter at each edge of the content opens a new pane there.
        let edge_zones = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom].map(|edge| {
            let zone = div()
                .id(match edge {
                    Edge::Left => "split-left",
                    Edge::Right => "split-right",
                    Edge::Top => "split-top",
                    Edge::Bottom => "split-bottom",
                })
                .absolute();
            let zone = match edge {
                Edge::Left => zone.left_0().top_0().h_full().w(gpui::relative(0.25)),
                Edge::Right => zone.right_0().top_0().h_full().w(gpui::relative(0.25)),
                Edge::Top => zone
                    .top_0()
                    .left(gpui::relative(0.25))
                    .w(gpui::relative(0.5))
                    .h(gpui::relative(0.25)),
                Edge::Bottom => zone
                    .bottom_0()
                    .left(gpui::relative(0.25))
                    .w(gpui::relative(0.5))
                    .h(gpui::relative(0.25)),
            };
            zone.drag_over::<DraggedTab>(move |s, _, _, _| s.bg(drop_bg))
                .on_drop(cx.listener(move |this, d: &DraggedTab, _, cx| this.split_drop(d, edge, cx)))
        });
        let content = match self.tabs.get(self.active) {
            Some(tab) => div().size_full().child(tab.content.clone()).into_any_element(),
            None => EmptyState::new(IconName::Inbox, t!("tabs-none"))
                .hint(self.empty_hint.shown())
                .into_any_element(),
        };
        let can_split = self.in_area && self.tabs.len() > 1;
        let split_buttons = [
            (
                "split-right-button",
                IconName::Columns,
                t!("tabs-split-right"),
                Edge::Right,
            ),
            (
                "split-down-button",
                IconName::Rows,
                t!("tabs-split-down"),
                Edge::Bottom,
            ),
        ]
        .map(|(id, icon, tooltip, edge)| {
            IconButton::new(id, icon, tooltip)
                .size(crate::kit::ButtonSize::Small)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.split_active(edge, cx);
                }))
        });
        let strip = div()
            .id("tab-strip")
            .role(gpui::Role::TabList)
            .aria_label(t!("tabs-open"))
            .aria_description(t!("tabs-help"))
            .key_context(crate::kit::actions::context::TABS)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, _, cx| this.activate(0, cx)))
            .on_action(cx.listener(|this, _: &SelectLast, _, cx| {
                let last = this.tabs.len().saturating_sub(1);
                this.activate(last, cx)
            }))
            .h_full()
            .flex_1()
            .min_w_0()
            .flex()
            .overflow_x_scroll()
            .children(tabs)
            .child(
                div()
                    .id("tab-strip-end")
                    .flex_1()
                    .min_w(px(24.))
                    .h_full()
                    .drag_over::<DraggedTab>(move |s, _, _, _| s.bg(drop_bg))
                    .on_drop(cx.listener(|this, d: &DraggedTab, _, cx| this.receive(d, None, cx))),
            );
        let shown = self
            .active()
            .map(|t| t.title.shown())
            .unwrap_or_else(|| t!("tabs-empty"));
        div()
            .track_focus(&self.inside)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(c.surface))
            .capture_any_mouse_down(cx.listener(|_, _, _, cx| cx.emit(TabEvent::Pressed)))
            .child(
                div()
                    .h(px16(t.metrics.bar_height))
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(color(c.border))
                    .child(strip)
                    .when(can_split, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_none()
                                .gap(px16(t.spacing.xxs))
                                .px(px16(t.spacing.xs))
                                .children(split_buttons),
                        )
                    }),
            )
            .child(
                div()
                    .id("tab-content")
                    .role(gpui::Role::TabPanel)
                    .aria_label(shown)
                    .flex_1()
                    .min_h_0()
                    .bg(color(c.sunken))
                    .drag_over::<DraggedTab>(move |s, _, _, _| s.bg(drop_bg))
                    .on_drop(cx.listener(|this, d: &DraggedTab, _, cx| this.receive(d, None, cx)))
                    .relative()
                    .child(content)
                    .when(self.in_area && cx.has_active_drag(), |d| d.children(edge_zones)),
            )
    }
}
