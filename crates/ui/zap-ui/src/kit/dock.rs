//! The editor layout: a centre between a left and a right dock. A dock shows exactly one of its panels at a
//! time, or is closed; the host places the icon strip that switches them ([`Dock::strip`]), typically in its
//! status bar, so that a closed dock takes no room at all.

use std::rc::Rc;

use gpui::{
    AnyView, App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Render, Role, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Window, div,
};

use crate::i18n::Text;
use crate::kit::split::model::{Pane, SavedPane, SplitSizes};
use crate::kit::split::{Axis, SplitEvent, SplitView};
use crate::kit::style::{color, px16};
use crate::kit::{ButtonSize, Icon, IconButton, IconName, Label, LabelSize, theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockSide {
    Left,
    Right,
}

impl DockSide {
    pub const BOTH: [DockSide; 2] = [DockSide::Left, DockSide::Right];

    /// Its place in the split (left dock, centre, right dock).
    fn index(self) -> usize {
        match self {
            DockSide::Left => 0,
            DockSide::Right => 2,
        }
    }
}

/// A panel of a dock.
#[derive(Clone)]
pub struct DockPanel {
    pub id: SharedString,
    pub title: Text,
    pub icon: IconName,
    /// The key that shows it, in GPUI's notation; named by the icon strip.
    pub keys: Option<SharedString>,
    pub view: AnyView,
    /// What takes the keyboard when the panel is shown.
    pub focus: FocusHandle,
}

/// What is saved of one dock. Every part is optional: a missing one keeps what the dock has.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DockLayout {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
    /// The width while open, in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// The id of the active panel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockEvent {
    /// A dock opened, closed or changed its width, or another panel became active.
    Changed,
}

struct HideDock;

/// One dock's content: the active panel under its title.
struct PanelStack {
    panels: Vec<DockPanel>,
    active: usize,
    focus: FocusHandle,
    side: DockSide,
}

impl EventEmitter<HideDock> for PanelStack {}

impl PanelStack {
    fn active(&self) -> Option<&DockPanel> {
        self.panels.get(self.active)
    }
}

impl Render for PanelStack {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let hide = cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(HideDock));
        let title = self.active().map(|p| p.title.shown()).unwrap_or_default();
        div()
            .id(match self.side {
                DockSide::Left => "left-dock",
                DockSide::Right => "right-dock",
            })
            .role(Role::Region)
            .aria_label(title.clone())
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(t.colors.surface))
            .children(self.active().cloned().map(|panel| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px16(t.spacing.xs))
                    .pl(px16(t.spacing.md))
                    .pr(px16(t.spacing.xs))
                    .h(px16(t.metrics.bar_height))
                    .border_b_1()
                    .border_color(color(t.colors.border))
                    .child(Icon::new(panel.icon).muted())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Label::new(panel.title.shown()).size(LabelSize::Strong).truncate()),
                    )
                    .child(
                        IconButton::new("hide-dock", IconName::X, t!("dock-hide"))
                            .name(t!("dock-hide-panel", title = title))
                            .size(ButtonSize::Small)
                            .on_click(hide),
                    )
            }))
            .children(
                self.active()
                    .map(|panel| div().flex_1().min_h_0().child(panel.view.clone())),
            )
    }
}

/// See the module docs. The docks keep their widths when the window is resized; the centre takes the rest.
pub struct Dock {
    split: Entity<SplitView>,
    left: Entity<PanelStack>,
    right: Entity<PanelStack>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DockEvent> for Dock {}

impl Dock {
    /// The first panel of each side is the active one.
    pub fn new(center: AnyView, left: Vec<DockPanel>, right: Vec<DockPanel>, cx: &mut Context<Self>) -> Dock {
        let [left, right] = [(left, DockSide::Left), (right, DockSide::Right)].map(|(panels, side)| {
            cx.new(|cx| PanelStack {
                panels,
                active: 0,
                focus: cx.focus_handle(),
                side,
            })
        });
        let split = cx.new(|cx| {
            SplitView::new(
                Axis::Horizontal,
                vec![left.clone().into(), center, right.clone().into()],
                SplitSizes::new(vec![
                    Pane::new(240.0).min(160.0).max(560.0).collapsible().fixed(),
                    Pane::new(700.0).min(240.0),
                    Pane::new(280.0).min(180.0).max(640.0).collapsible().fixed(),
                ]),
                cx,
            )
            .labels([Text::of("dock-width-left"), Text::of("dock-width-right")])
        });
        let subscriptions = vec![
            cx.subscribe(&split, |_, _, _: &SplitEvent, cx| {
                cx.emit(DockEvent::Changed);
                cx.notify();
            }),
            cx.subscribe(&left, |this, _, _: &HideDock, cx| {
                this.set_open(DockSide::Left, false, cx)
            }),
            cx.subscribe(&right, |this, _, _: &HideDock, cx| {
                this.set_open(DockSide::Right, false, cx)
            }),
        ];
        Dock {
            split,
            left,
            right,
            _subscriptions: subscriptions,
        }
    }

    fn stack(&self, side: DockSide) -> &Entity<PanelStack> {
        match side {
            DockSide::Left => &self.left,
            DockSide::Right => &self.right,
        }
    }

    pub fn is_open(&self, side: DockSide, cx: &App) -> bool {
        let sizes = self.split.read(cx).sizes();
        sizes.panes().get(side.index()).is_some_and(|p| !p.collapsed)
    }

    /// Opening does nothing while the window has no room for the dock.
    pub fn set_open(&mut self, side: DockSide, open: bool, cx: &mut Context<Self>) {
        if self.is_open(side, cx) != open {
            self.split
                .update(cx, |s, cx| s.toggle_collapsed(side.index(), cx));
        }
    }

    pub fn toggle(&mut self, side: DockSide, cx: &mut Context<Self>) {
        let open = self.is_open(side, cx);
        self.set_open(side, !open, cx);
    }

    /// The active panel of `side`, shown while the side is open.
    pub fn active(&self, side: DockSide, cx: &App) -> Option<DockPanel> {
        self.stack(side).read(cx).active().cloned()
    }

    /// Whether the panel `id` is on screen.
    pub fn is_showing(&self, id: &str, cx: &App) -> bool {
        DockSide::BOTH
            .into_iter()
            .any(|side| self.is_open(side, cx) && self.active(side, cx).is_some_and(|p| p.id.as_ref() == id))
    }

    fn find(&self, id: &str, cx: &App) -> Option<(DockSide, usize)> {
        DockSide::BOTH.into_iter().find_map(|side| {
            let index = self
                .stack(side)
                .read(cx)
                .panels
                .iter()
                .position(|p| p.id.as_ref() == id)?;
            Some((side, index))
        })
    }

    /// The side the panel `id` belongs to.
    pub fn side_of(&self, id: &str, cx: &App) -> Option<DockSide> {
        self.find(id, cx).map(|(side, _)| side)
    }

    /// Makes `id` the active panel of its side and opens the side.
    pub fn show(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((side, index)) = self.find(id, cx) else {
            return;
        };
        self.stack(side).clone().update(cx, |s, cx| {
            s.active = index;
            cx.notify();
        });
        self.set_open(side, true, cx);
        cx.emit(DockEvent::Changed);
        cx.notify();
    }

    /// Whether the keyboard focus is inside the dock `side` (as last drawn).
    pub fn contains_focus(&self, side: DockSide, window: &Window, cx: &App) -> bool {
        self.stack(side).read(cx).focus.contains_focused(window, cx)
    }

    pub fn layout(&self, side: DockSide, cx: &App) -> DockLayout {
        let sizes = self.split.read(cx).sizes();
        DockLayout {
            open: Some(self.is_open(side, cx)),
            width: sizes.panes().get(side.index()).map(|p| p.size),
            panel: self.active(side, cx).map(|p| p.id.to_string()),
        }
    }

    /// Takes saved docks back; widths are clamped to the limits, an unknown panel is ignored.
    pub fn restore(&mut self, left: &DockLayout, right: &DockLayout, cx: &mut Context<Self>) {
        let mut saved: Vec<SavedPane> = self.split.read(cx).sizes().saved();
        for (side, layout) in [(DockSide::Left, left), (DockSide::Right, right)] {
            if let Some(pane) = saved.get_mut(side.index()) {
                pane.size = layout.width.unwrap_or(pane.size);
                pane.collapsed = layout.open.map_or(pane.collapsed, |open| !open);
            }
            if let Some((found, index)) = layout.panel.as_deref().and_then(|id| self.find(id, cx))
                && found == side
            {
                self.stack(side).clone().update(cx, |s, cx| {
                    s.active = index;
                    cx.notify();
                });
            }
        }
        self.split.update(cx, |s, cx| s.restore(&saved, cx));
        cx.notify();
    }

    /// The icons of `side`'s panels, the one on screen pressed; `on_pick` gets the id of a clicked one.
    pub fn strip(
        &self,
        side: DockSide,
        on_pick: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let t = theme(cx);
        let open = self.is_open(side, cx);
        let stack = self.stack(side).read(cx);
        let on_pick = Rc::new(on_pick);
        let buttons: Vec<IconButton> = stack
            .panels
            .iter()
            .enumerate()
            .map(|(i, panel)| {
                let id = panel.id.clone();
                let on_pick = on_pick.clone();
                let button = IconButton::new(
                    gpui::ElementId::Name(format!("dock-{id}").into()),
                    panel.icon,
                    panel.title.shown(),
                );
                match &panel.keys {
                    Some(keys) => button.keys(keys.clone()),
                    None => button,
                }
                .size(ButtonSize::Small)
                .selected(open && i == stack.active)
                .on_click(move |_, window, cx| on_pick(&id, window, cx))
            })
            .collect();
        let (strip, name) = match side {
            DockSide::Left => ("left-strip", t!("dock-panels-left")),
            DockSide::Right => ("right-strip", t!("dock-panels-right")),
        };
        div()
            .id(strip)
            .role(Role::Toolbar)
            .aria_label(name)
            .flex()
            .items_center()
            .gap(px16(t.spacing.xxs))
            .children(buttons)
    }
}

impl Render for Dock {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .size_full()
            .bg(color(t.colors.background))
            .child(self.split.clone())
    }
}
