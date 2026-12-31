pub mod model;
#[cfg(test)]
mod tests;

use std::ops::Range;

use gpui::{
    App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, prelude::FluentBuilder as _,
    px, uniform_list,
};

use crate::i18n::Text;
use crate::kit::actions::{
    Collapse, Confirm, Expand, PageNext, PagePrev, SelectFirst, SelectLast, SelectNext, SelectPrev,
};
use crate::kit::list::row_background;
use crate::kit::style::{color, px16, text_style};
use crate::kit::{Icon, IconName, theme};
use model::{FlatRow, TreeModel, TreeNode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeEvent {
    Selected(SharedString),
    /// A click on a node, after its `Selected`; keyboard moves only select.
    Clicked(SharedString),
    /// Enter or a double click on a node.
    Activated(SharedString),
}

/// A virtualized tree. Keyboard: Up/Down move, Right expands or enters the first child, Left collapses or
/// goes to the parent, Enter activates.
pub struct TreeView {
    model: TreeModel,
    label: Option<Text>,
    rows: Vec<FlatRow>,
    selected: Option<SharedString>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<TreeEvent> for TreeView {}

impl TreeView {
    pub fn new(model: TreeModel, cx: &mut Context<Self>) -> TreeView {
        let rows = model.flatten();
        TreeView {
            label: None,
            model,
            rows,
            selected: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// What screen readers call the tree.
    pub fn label(mut self, label: impl Into<Text>) -> TreeView {
        self.label = Some(label.into());
        self
    }

    pub fn model(&self) -> &TreeModel {
        &self.model
    }

    pub fn set_roots(&mut self, roots: Vec<TreeNode>, cx: &mut Context<Self>) {
        self.model.set_roots(roots);
        self.refresh(cx);
    }

    pub fn expand_all(&mut self, cx: &mut Context<Self>) {
        self.model.expand_all();
        self.refresh(cx);
    }

    pub fn expand(&mut self, ids: impl IntoIterator<Item = SharedString>, cx: &mut Context<Self>) {
        for id in ids {
            self.model.set_expanded(id, true);
        }
        self.refresh(cx);
    }
    pub fn selected(&self) -> Option<&SharedString> {
        self.selected.as_ref()
    }

    /// Selects `id`, expanding its ancestors.
    pub fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.model.reveal(id) {
            self.rows = self.model.flatten();
            self.select_row(self.rows.iter().position(|r| r.id.as_ref() == id), cx);
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.rows = self.model.flatten();
        cx.notify();
    }

    fn cursor(&self) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.rows.iter().position(|r| &r.id == id)
    }

    fn select_row(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        if let Some(r) = row.and_then(|i| self.rows.get(i)) {
            let id = r.id.clone();
            if self.selected.as_ref() != Some(&id) {
                self.selected = Some(id.clone());
                cx.emit(TreeEvent::Selected(id));
            }
            if let Some(i) = row {
                self.scroll.scroll_to_item(i, ScrollStrategy::Center);
            }
        }
        cx.notify();
    }

    fn move_by(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        let next = match self.cursor() {
            None if delta < 0 => last,
            None => 0,
            Some(i) => i.saturating_add_signed(delta).min(last),
        };
        self.select_row(Some(next), cx);
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        self.model.toggle(id);
        self.refresh(cx);
    }

    fn step_in(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.cursor() else { return };
        let row = self.rows[i].clone();
        if row.has_children && !row.expanded {
            self.toggle(&row.id, cx);
        } else if row.expanded {
            self.select_row(Some(i + 1), cx);
        }
    }

    fn collapse(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.cursor() else { return };
        let row = self.rows[i].clone();
        if row.expanded {
            self.toggle(&row.id, cx);
        } else if row.parent.is_some() {
            self.select_row(row.parent, cx);
        }
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Stateful<gpui::Div>> {
        let t = theme(cx);
        let focused = self.focus.contains_focused(window, cx);
        let indent = f32::from(t.metrics.indent);
        range
            .filter_map(|i| self.rows.get(i).cloned().map(|r| (i, r)))
            .map(|(i, row)| {
                let selected = self.selected.as_ref() == Some(&row.id);
                let id = row.id.clone();
                let toggle_id = row.id.clone();
                let menu_id = row.id.clone();
                let chevron = div()
                    .id("chevron")
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(row.has_children, |d| {
                        d.child(
                            Icon::new(if row.expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(12)
                            .muted(),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.toggle(&toggle_id, cx);
                        }))
                    });
                text_style(div(), t.text.body)
                    .id(i)
                    .role(gpui::Role::TreeItem)
                    .aria_label(row.label.clone())
                    .when_some(description(&row), |d, words| d.aria_description(words))
                    .aria_level(row.depth + 1)
                    .when(row.has_children, |d| d.aria_expanded(row.expanded))
                    .aria_selected(selected)
                    .when(selected && focused, |d| d.aria_active_descendant())
                    .h(px16(t.metrics.row_height))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px16(t.spacing.xs))
                    .pl(px(f32::from(t.spacing.xs) + indent * row.depth as f32))
                    .pr(px16(t.spacing.md))
                    .text_color(color(t.colors.text))
                    .when_some(row_background(&t, selected, focused), |d, bg| d.bg(bg))
                    .when(!selected, |d| d.hover(|s| s.bg(color(t.colors.hover))))
                    .child(chevron)
                    .when_some(row.icon, |d, icon| d.child(Icon::new(icon).muted()))
                    .child(div().flex_1().min_w_0().truncate().child(row.label))
                    .when_some(row.detail, |d, detail| {
                        d.child(
                            text_style(div(), t.text.small)
                                .text_color(color(t.colors.text_muted))
                                .child(detail),
                        )
                    })
                    .when_some(row.mark, |d, mark| {
                        d.child(
                            text_style(div(), t.text.small)
                                .flex_none()
                                .text_color(color(t.severity(mark.tone).fg))
                                .child(mark.sign),
                        )
                    })
                    // A context menu around the tree is about the row under the pointer.
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            let row = this.rows.iter().position(|r| r.id == menu_id);
                            this.select_row(row, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        let row = this.rows.iter().position(|r| r.id == id);
                        this.select_row(row, cx);
                        if e.click_count() == 1 {
                            cx.emit(TreeEvent::Clicked(id.clone()));
                        }
                        if e.click_count() == 2 {
                            if row.is_some_and(|r| this.rows[r].has_children) {
                                this.toggle(&id, cx);
                            }
                            cx.emit(TreeEvent::Activated(id.clone()));
                        }
                    }))
            })
            .collect()
    }
}

/// What screen readers say after the label: the detail, and the mark in words.
fn description(row: &FlatRow) -> Option<SharedString> {
    let mark = row.mark.as_ref().map(|m| m.name.clone());
    match (row.detail.clone(), mark) {
        (Some(detail), Some(mark)) => Some(format!("{detail}, {mark}").into()),
        (detail, mark) => detail.or(mark),
    }
}

impl Focusable for TreeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TreeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .id("tree")
            .role(gpui::Role::Tree)
            .when_some(self.label.as_ref().map(Text::shown), |d, label| {
                d.aria_label(label)
            })
            .key_context(crate::kit::actions::context::TREE)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &PagePrev, _, cx| this.move_by(-10, cx)))
            .on_action(cx.listener(|this, _: &PageNext, _, cx| this.move_by(10, cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, _, cx| this.select_row(Some(0), cx)))
            .on_action(cx.listener(|this, _: &SelectLast, _, cx| {
                let last = this.rows.len().checked_sub(1);
                this.select_row(last, cx)
            }))
            .on_action(cx.listener(|this, _: &Expand, _, cx| this.step_in(cx)))
            .on_action(cx.listener(|this, _: &Collapse, _, cx| this.collapse(cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                if let Some(id) = this.selected.clone() {
                    cx.emit(TreeEvent::Activated(id));
                }
            }))
            .size_full()
            .min_h(px(40.))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(move |s| s.border_color(color(t.colors.focus_ring)))
            .child(
                uniform_list("rows", self.rows.len(), cx.processor(Self::render_rows))
                    .track_scroll(&self.scroll)
                    .size_full(),
            )
    }
}
