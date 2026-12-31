pub mod model;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, AppContext as _, Bounds, ClickEvent, Context, DragMoveEvent, EmptyView, EntityId, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Render, ScrollStrategy,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, prelude::FluentBuilder as _,
    px, uniform_list,
};

use crate::i18n::Text;
use crate::kit::actions::{
    Confirm, ExtendNext, ExtendPrev, NarrowColumn, PageNext, PagePrev, SelectAll, SelectFirst, SelectLast,
    SelectNext, SelectPrev, SortColumn, WidenColumn,
};
use crate::kit::list::row_background;
use crate::kit::style::{FocusRing, color, px16, text_style};
use crate::kit::{Icon, IconName, theme};
use model::{Align, SelectModifiers, SortDirection, TableModel};

#[derive(Clone, Debug, PartialEq)]
pub enum TableEvent {
    /// The selection changed; row ids.
    SelectionChanged(Vec<usize>),
    /// Enter or a double click; the row id.
    Activated(usize),
    SortChanged(Option<(usize, SortDirection)>),
    ColumnResized {
        column: usize,
        width: f32,
    },
}

/// How far one key press moves the edge of a column.
const RESIZE_STEP: f32 = 16.0;

/// A row as one text: its cells that say something.
fn row_name(cells: &[model::Cell]) -> String {
    let texts: Vec<&str> = cells
        .iter()
        .map(|c| c.text.as_ref())
        .filter(|t| !t.is_empty())
        .collect();
    texts.join(", ")
}

#[derive(Clone, Copy)]
struct ColumnDrag {
    table: EntityId,
    column: usize,
}

/// A table with sortable headers (click: ascending, descending, unsorted), resizable columns (drag the
/// header edge) and multi-selection (shift extends, ctrl/cmd toggles). The body is virtualized.
pub struct TableView {
    model: TableModel,
    label: Option<Text>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    header: Rc<Cell<Bounds<Pixels>>>,
}

impl EventEmitter<TableEvent> for TableView {}

impl TableView {
    pub fn new(model: TableModel, cx: &mut Context<Self>) -> TableView {
        TableView {
            model,
            label: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            header: Rc::new(Cell::new(Bounds::default())),
        }
    }

    /// What screen readers call the table.
    pub fn label(mut self, label: impl Into<Text>) -> TableView {
        self.label = Some(label.into());
        self
    }

    pub fn model(&self) -> &TableModel {
        &self.model
    }

    pub fn model_mut(&mut self, cx: &mut Context<Self>) -> &mut TableModel {
        cx.notify();
        &mut self.model
    }

    fn selection_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.model.cursor() {
            self.scroll.scroll_to_item(p, ScrollStrategy::Center);
        }
        cx.emit(TableEvent::SelectionChanged(self.model.selection()));
        cx.notify();
    }

    fn move_cursor(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        self.model.move_cursor(delta, extend);
        self.selection_changed(cx);
    }

    /// Selects the row `by` further, as the arrow keys do.
    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        self.move_cursor(by, false, cx);
    }
    fn sort_by(&mut self, column: usize, cx: &mut Context<Self>) {
        self.model.cycle_sort(column);
        cx.emit(TableEvent::SortChanged(self.model.sort()));
        cx.notify();
    }

    fn resize_by(&mut self, column: usize, delta: f32, cx: &mut Context<Self>) {
        let width = self.model.resize_column(column, delta);
        cx.emit(TableEvent::ColumnResized { column, width });
        cx.notify();
    }

    fn resize_to(&mut self, column: usize, x: Pixels, cx: &mut Context<Self>) {
        let origin = f32::from(self.header.get().origin.x);
        let start: f32 = self.model.columns()[..column].iter().map(|c| c.width).sum();
        let current = self.model.columns()[column].width;
        let wanted = f32::from(x) - origin - start;
        let width = self.model.resize_column(column, wanted - current);
        cx.emit(TableEvent::ColumnResized { column, width });
        cx.notify();
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Stateful<gpui::Div>> {
        let t = theme(cx);
        let focused = self.focus.contains_focused(window, cx);
        let cursor = self.model.cursor();
        range
            .filter_map(|p| self.model.order().get(p).copied().map(|row| (p, row)))
            .map(|(position, row)| {
                let selected = self.model.is_selected(row);
                let cells = self.model.rows()[row].clone();
                let columns = self.model.columns().to_vec();
                text_style(div(), t.text.body)
                    .id(position)
                    .role(gpui::Role::Row)
                    // The row is what the keyboard moves to, so its name is all of it.
                    .aria_label(row_name(&cells))
                    .aria_selected(selected)
                    .aria_row_index(position)
                    .when(focused && cursor == Some(position), |d| {
                        d.aria_active_descendant()
                    })
                    .h(px16(t.metrics.row_height))
                    .flex()
                    .items_center()
                    .text_color(color(t.colors.text))
                    .when_some(row_background(&t, selected, focused), |d, bg| d.bg(bg))
                    .when(!selected, |d| d.hover(|s| s.bg(color(t.colors.hover))))
                    .when(focused && cursor == Some(position), |d| {
                        d.border_1().border_color(color(t.colors.focus_ring))
                    })
                    .children(columns.iter().enumerate().map(|(i, column)| {
                        let text = cells.get(i).map(|c| c.text.clone()).unwrap_or_default();
                        let tint = cells.get(i).and_then(|c| c.tint);
                        div()
                            .id(("cell", i))
                            .role(gpui::Role::Cell)
                            .aria_label(text.clone())
                            .aria_column_index(i)
                            .w(px(column.width))
                            .flex_none()
                            .px(px16(t.spacing.md))
                            .truncate()
                            .when(column.align == Align::End, |d| d.flex().justify_end())
                            .when_some(tint, |d, tint| d.text_color(color(tint)))
                            .child(text)
                    }))
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        let m = e.modifiers();
                        this.model.click(
                            position,
                            SelectModifiers {
                                range: m.shift,
                                toggle: m.control || m.platform,
                            },
                        );
                        this.selection_changed(cx);
                        if e.click_count() == 2 {
                            cx.emit(TableEvent::Activated(row));
                        }
                    }))
            })
            .collect()
    }
}

impl Focusable for TableView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TableView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let me = cx.entity_id();
        let header_cell = self.header.clone();
        let sort = self.model.sort();
        let header = div()
            .h(px16(t.metrics.row_height + 2))
            .flex_none()
            .flex()
            .items_center()
            .relative()
            .bg(color(t.colors.sunken))
            .border_b_1()
            .border_color(color(t.colors.border))
            .on_drag_move::<ColumnDrag>(cx.listener(move |this, e: &DragMoveEvent<ColumnDrag>, _, cx| {
                let drag = *e.drag(cx);
                if drag.table == me {
                    this.resize_to(drag.column, e.event.position.x, cx);
                }
            }))
            .child(crate::kit::style::track_bounds(header_cell))
            .children(self.model.columns().iter().enumerate().map(|(i, column)| {
                let arrow = match sort {
                    Some((c, SortDirection::Ascending)) if c == i => Some(IconName::ArrowUp),
                    Some((c, SortDirection::Descending)) if c == i => Some(IconName::ArrowDown),
                    _ => None,
                };
                let sortable = column.sortable;
                text_style(div(), t.text.label)
                    .id(("column", i))
                    .role(gpui::Role::ColumnHeader)
                    .aria_label(column.title.shown())
                    .aria_description(match sort {
                        Some((c, SortDirection::Ascending)) if c == i => t!("table-ascending"),
                        Some((c, SortDirection::Descending)) if c == i => t!("table-descending"),
                        _ => t!("table-unsorted"),
                    })
                    .w(px(column.width))
                    .h_full()
                    .flex_none()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px16(t.spacing.xs))
                    .px(px16(t.spacing.md))
                    .when(column.align == Align::End, |d| d.justify_end())
                    .text_color(color(t.colors.text_muted))
                    .when(sortable, |d| {
                        d.tab_index(0)
                            .focus_ring(&t)
                            .cursor_pointer()
                            .hover(|s| s.bg(color(t.colors.hover)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.sort_by(i, cx)))
                            .key_context(crate::kit::actions::context::COLUMN)
                            .on_action(cx.listener(move |this, _: &SortColumn, _, cx| this.sort_by(i, cx)))
                            .on_action(cx.listener(move |this, _: &NarrowColumn, _, cx| {
                                this.resize_by(i, -RESIZE_STEP, cx)
                            }))
                            .on_action(cx.listener(move |this, _: &WidenColumn, _, cx| {
                                this.resize_by(i, RESIZE_STEP, cx)
                            }))
                    })
                    .child(div().truncate().child(column.title.shown()))
                    .when_some(arrow, |d, a| {
                        d.child(Icon::new(a).size(12).color(t.colors.accent_text))
                    })
                    .child(
                        div()
                            .id(("resize", i))
                            .absolute()
                            .top_0()
                            .right(px(-3.))
                            .w(px(6.))
                            .h_full()
                            .cursor_col_resize()
                            .flex()
                            .justify_center()
                            .child(div().w(px(1.)).h_full().bg(color(t.colors.border)))
                            .on_drag(ColumnDrag { table: me, column: i }, |_, _, _, cx| {
                                cx.new(|_| EmptyView)
                            })
                            .on_click(|_, _, cx| cx.stop_propagation()),
                    )
            }));
        div()
            .id("table")
            .role(gpui::Role::Table)
            .when_some(self.label.as_ref().map(Text::shown), |d, label| {
                d.aria_label(label)
            })
            .aria_row_count(self.model.order().len())
            .aria_column_count(self.model.columns().len())
            .key_context(crate::kit::actions::context::TABLE)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.move_cursor(-1, false, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_cursor(1, false, cx)))
            .on_action(cx.listener(|this, _: &ExtendPrev, _, cx| this.move_cursor(-1, true, cx)))
            .on_action(cx.listener(|this, _: &ExtendNext, _, cx| this.move_cursor(1, true, cx)))
            .on_action(cx.listener(|this, _: &PagePrev, _, cx| this.move_cursor(-10, false, cx)))
            .on_action(cx.listener(|this, _: &PageNext, _, cx| this.move_cursor(10, false, cx)))
            .on_action(
                cx.listener(|this, _: &SelectFirst, _, cx| this.move_cursor(isize::MIN / 2, false, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectLast, _, cx| this.move_cursor(isize::MAX / 2, false, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.model.select_all();
                this.selection_changed(cx);
            }))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                if let Some(row) = this
                    .model
                    .cursor()
                    .and_then(|p| this.model.order().get(p).copied())
                {
                    cx.emit(TableEvent::Activated(row));
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_1()
            .border_color(color(t.colors.border))
            .rounded(px16(t.radii.md))
            .focus_visible(move |s| s.border_color(color(t.colors.focus_ring)))
            .child(header)
            .child(
                uniform_list("rows", self.model.order().len(), cx.processor(Self::render_rows))
                    .track_scroll(&self.scroll)
                    .flex_1(),
            )
    }
}
