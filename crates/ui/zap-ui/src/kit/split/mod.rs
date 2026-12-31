pub mod model;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyView, AppContext as _, Bounds, Context, DragMoveEvent, EmptyView, EntityId, EventEmitter, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};

use crate::i18n::Text;
use crate::kit::actions::{Decrement, Increment, ToggleCollapse};
use crate::kit::style::{color, px16};
use crate::kit::theme;
use model::{SavedPane, SplitSizes};

/// The direction panes are laid out in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side, vertical separators.
    Horizontal,
    /// Stacked, horizontal separators.
    Vertical,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SplitEvent {
    /// The sizes changed (drag, keyboard, collapse); persist them if wanted.
    Resized(SplitSizes),
}

#[derive(Clone, Copy)]
struct SeparatorDrag {
    split: EntityId,
    index: usize,
}

/// Resizable panes with draggable separators. Sizes are data ([`SplitSizes`]): set them, read them,
/// persist them. Separators are focusable: arrow keys move them by 16 px, Enter collapses or restores
/// the collapsible pane next to it.
pub struct SplitView {
    axis: Axis,
    /// What screen readers call the separators; one for each, or none.
    labels: Vec<Text>,
    panes: Vec<AnyView>,
    sizes: SplitSizes,
    separators: Vec<FocusHandle>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    fitted: Option<f32>,
}

impl EventEmitter<SplitEvent> for SplitView {}

const STEP: f32 = 16.0;
/// Thickness of the visible separator line.
const SEP: f32 = 1.0;

impl SplitView {
    /// `panes` and `sizes` must have the same length.
    pub fn new(axis: Axis, panes: Vec<AnyView>, sizes: SplitSizes, cx: &mut Context<Self>) -> SplitView {
        let separators = (1..panes.len())
            .map(|_| cx.focus_handle().tab_stop(true))
            .collect();
        SplitView {
            axis,
            labels: Vec::new(),
            panes,
            sizes,
            separators,
            bounds: Rc::new(Cell::new(Bounds::default())),
            fitted: None,
        }
    }

    /// Names the separators for screen readers, in order ("Width of the left dock").
    pub fn labels(mut self, labels: impl IntoIterator<Item = Text>) -> SplitView {
        self.labels = labels.into_iter().collect();
        self
    }

    pub fn sizes(&self) -> &SplitSizes {
        &self.sizes
    }

    pub fn set_sizes(&mut self, sizes: SplitSizes, cx: &mut Context<Self>) {
        self.sizes = sizes;
        self.fitted = None;
        cx.notify();
    }

    /// Replaces the panes and their sizes (`panes` and `sizes` of the same length), as a layout that
    /// gains or loses a pane does.
    pub fn set_panes(&mut self, panes: Vec<AnyView>, sizes: SplitSizes, cx: &mut Context<Self>) {
        let separators = panes.len().saturating_sub(1);
        if separators != self.separators.len() {
            self.separators = (0..separators)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect();
        }
        self.panes = panes;
        self.set_sizes(sizes, cx);
    }

    /// Takes saved sizes back ([`SplitSizes::restore`]); `false` when they do not fit these panes.
    pub fn restore(&mut self, saved: &[SavedPane], cx: &mut Context<Self>) -> bool {
        let mut sizes = self.sizes.clone();
        if !sizes.restore(saved) {
            return false;
        }
        self.set_sizes(sizes, cx);
        true
    }

    pub fn toggle_collapsed(&mut self, pane: usize, cx: &mut Context<Self>) {
        if self.sizes.toggle_collapsed(pane) {
            self.changed(cx);
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(SplitEvent::Resized(self.sizes.clone()));
        cx.notify();
    }

    fn along(&self, p: gpui::Point<Pixels>) -> f32 {
        f32::from(match self.axis {
            Axis::Horizontal => p.x,
            Axis::Vertical => p.y,
        })
    }

    fn drag_to(&mut self, index: usize, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let origin = self.along(self.bounds.get().origin);
        let sizes = self.sizes.sizes();
        let current: f32 = sizes[..=index].iter().sum::<f32>() + SEP * index as f32;
        let target = self.along(position) - origin;
        if self.sizes.drag(index, target - current).abs() > 0.0 {
            self.changed(cx);
        }
    }

    fn nudge(&mut self, index: usize, delta: f32, cx: &mut Context<Self>) {
        if self.sizes.drag(index, delta).abs() > 0.0 {
            self.changed(cx);
        }
    }

    fn toggle_near(&mut self, index: usize, cx: &mut Context<Self>) {
        let panes = self.sizes.panes();
        let pane = if panes.get(index).is_some_and(|p| p.collapsible) {
            index
        } else {
            index + 1
        };
        self.toggle_collapsed(pane, cx);
    }
}

impl Render for SplitView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let bounds = self.bounds.get();
        let sep = SEP;
        let total = self.along(gpui::point(bounds.size.width, bounds.size.height))
            - sep * self.separators.len() as f32;
        if total > 0.0 && self.fitted.is_none_or(|f| (f - total).abs() > 0.5) {
            self.sizes.fit(total);
            self.fitted = Some(total);
        }
        let sizes = self.sizes.sizes();
        let horizontal = self.axis == Axis::Horizontal;
        let me = cx.entity_id();
        let hit = px16(t.metrics.separator_hit);
        let line = color(t.colors.border);
        let line_hover = color(t.colors.focus_ring);
        let pull = px(-(f32::from(hit) - sep) / 2.0);
        let cell = self.bounds.clone();
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .when(!horizontal, |d| d.flex_col())
            .overflow_hidden()
            .on_drag_move::<SeparatorDrag>(cx.listener(
                move |this, e: &DragMoveEvent<SeparatorDrag>, _, cx| {
                    let drag = *e.drag(cx);
                    if drag.split == me {
                        this.drag_to(drag.index, e.event.position, cx);
                    }
                },
            ))
            .child(crate::kit::style::track_bounds(cell));
        for (i, pane) in self.panes.iter().enumerate() {
            let size = px(sizes.get(i).copied().unwrap_or(0.0));
            let collapsed = self.sizes.panes().get(i).is_some_and(|p| p.collapsed);
            let last = i + 1 == self.panes.len();
            let body = div()
                .relative()
                .overflow_hidden()
                .when(horizontal, |d| d.h_full())
                .when(!horizontal, |d| d.w_full())
                .when(last, |d| d.flex_1().min_w_0().min_h_0())
                .when(!last, |d| {
                    if horizontal {
                        d.w(size).flex_none()
                    } else {
                        d.h(size).flex_none()
                    }
                })
                .when(!collapsed, |d| d.child(pane.clone()));
            root = root.child(body);
            if let Some(focus) = self.separators.get(i) {
                let index = i;
                let group: gpui::SharedString = format!("separator-{i}").into();
                let separator = div()
                    .id(("separator", i))
                    .role(gpui::Role::Splitter)
                    .aria_label(
                        self.labels
                            .get(i)
                            .map(Text::shown)
                            .unwrap_or_else(|| t!("split-separator")),
                    )
                    .aria_description(t!("split-help"))
                    .aria_orientation(if horizontal {
                        gpui::Orientation::Vertical
                    } else {
                        gpui::Orientation::Horizontal
                    })
                    .aria_min_numeric_value(0.0)
                    .aria_max_numeric_value(100.0)
                    .aria_numeric_value(f64::from(
                        (sizes.iter().take(i + 1).sum::<f32>() / total.max(1.0) * 100.0).round(),
                    ))
                    .group(group.clone())
                    .key_context(crate::kit::actions::context::SEPARATOR)
                    .track_focus(focus)
                    .on_action(cx.listener(move |this, _: &Increment, _, cx| this.nudge(index, STEP, cx)))
                    .on_action(cx.listener(move |this, _: &Decrement, _, cx| this.nudge(index, -STEP, cx)))
                    .on_action(
                        cx.listener(move |this, _: &ToggleCollapse, _, cx| this.toggle_near(index, cx)),
                    )
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        if e.click_count() == 2 {
                            this.toggle_near(index, cx);
                        }
                    }))
                    .on_drag(SeparatorDrag { split: me, index }, |_, _, _, cx| {
                        cx.new(|_| EmptyView)
                    })
                    .flex_none()
                    // The hit area is wider than the 1 px line; negative margins keep the layout at 1 px.
                    .flex()
                    .justify_center()
                    .items_center()
                    .when(horizontal, |d| d.w(hit).mx(pull).h_full().cursor_col_resize())
                    .when(!horizontal, |d| {
                        d.h(hit).my(pull).w_full().flex_col().cursor_row_resize()
                    })
                    .focus_visible(move |s| s.bg(line_hover.opacity(0.35)))
                    .child(
                        div()
                            .bg(line)
                            .group_hover(group, move |s| s.bg(line_hover))
                            .when(horizontal, |d| d.w(px(sep)).h_full())
                            .when(!horizontal, |d| d.h(px(sep)).w_full()),
                    );
                // Over both panes: the hit area reaches into them, and a press on it is not theirs.
                root = root.child(gpui::deferred(separator.occlude()));
            }
        }
        root
    }
}
