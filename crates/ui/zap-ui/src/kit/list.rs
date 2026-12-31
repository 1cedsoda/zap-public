use std::ops::Range;

use crate::theme::{Rgba, Theme};
use gpui::{
    App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px, uniform_list,
};

use crate::i18n::Text;
use crate::kit::actions::{
    Cancel, Confirm, PageNext, PagePrev, SelectFirst, SelectLast, SelectNext, SelectPrev,
};
use crate::kit::style::{color, px16, text_style};
use crate::kit::{ColorSwatch, Icon, IconName, theme};

/// A row of a [`VirtualList`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub id: SharedString,
    pub label: SharedString,
    /// Secondary text, right-aligned and muted.
    pub detail: Option<SharedString>,
    pub icon: Option<IconName>,
    /// A colour chip before the label (nets, layers).
    pub swatch: Option<Rgba>,
}

impl ListItem {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> ListItem {
        ListItem {
            id: id.into(),
            label: label.into(),
            detail: None,
            icon: None,
            swatch: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> ListItem {
        self.detail = Some(detail.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> ListItem {
        self.icon = Some(icon);
        self
    }

    pub fn swatch(mut self, swatch: Rgba) -> ListItem {
        self.swatch = Some(swatch);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListEvent {
    Selected(usize),
    /// A click on a row, after its `Selected`; keyboard moves only select.
    Clicked(usize),
    /// Enter, Space or a double click.
    Activated(usize),
    Cancelled,
}

/// The background of a row in a selectable list, tree or table.
pub(crate) fn row_background(t: &Theme, selected: bool, focused: bool) -> Option<gpui::Hsla> {
    selected.then(|| {
        color(if focused {
            t.colors.selection
        } else {
            t.colors.selection_inactive
        })
    })
}

/// A virtualized, single-selection list: only visible rows are built, so it scales to many thousand
/// items. Keyboard: Up/Down, Home/End, PageUp/PageDown, Enter or Space activate, Escape cancels.
pub struct VirtualList {
    id: SharedString,
    label: Option<Text>,
    items: Vec<ListItem>,
    selected: Option<usize>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<ListEvent> for VirtualList {}

const PAGE: isize = 10;

impl VirtualList {
    pub fn new(id: impl Into<SharedString>, items: Vec<ListItem>, cx: &mut Context<Self>) -> VirtualList {
        VirtualList {
            id: id.into(),
            label: None,
            items,
            selected: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// What screen readers call the list.
    pub fn label(mut self, label: impl Into<Text>) -> VirtualList {
        self.label = Some(label.into());
        self
    }

    pub fn items(&self) -> &[ListItem] {
        &self.items
    }

    pub fn set_items(&mut self, items: Vec<ListItem>, cx: &mut Context<Self>) {
        self.items = items;
        self.selected = self.selected.filter(|&i| i < self.items.len());
        cx.notify();
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn select(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let index = index.filter(|&i| i < self.items.len());
        if index != self.selected {
            self.selected = index;
            if let Some(i) = index {
                self.scroll.scroll_to_item(i, ScrollStrategy::Center);
                cx.emit(ListEvent::Selected(i));
            }
        }
        cx.notify();
    }

    fn move_by(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        let last = self.items.len() - 1;
        let next = match self.selected {
            None if delta < 0 => last,
            None => 0,
            Some(i) => i.saturating_add_signed(delta).min(last),
        };
        self.select(Some(next), cx);
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Stateful<gpui::Div>> {
        let t = theme(cx);
        let focused = self.focus.contains_focused(window, cx);
        let count = self.items.len();
        range
            .filter_map(|i| self.items.get(i).cloned().map(|item| (i, item)))
            .map(|(i, item)| {
                let selected = self.selected == Some(i);
                text_style(div(), t.text.body)
                    .id(i)
                    .role(gpui::Role::ListBoxOption)
                    .aria_label(item.label.clone())
                    .when_some(item.detail.clone(), |d, detail| d.aria_description(detail))
                    .aria_selected(selected)
                    .aria_position_in_set(i + 1)
                    .aria_size_of_set(count)
                    .when(selected && focused, |d| d.aria_active_descendant())
                    .h(px16(t.metrics.row_height))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px16(t.spacing.sm))
                    .px(px16(t.spacing.md))
                    .text_color(color(t.colors.text))
                    .when_some(row_background(&t, selected, focused), |d, bg| d.bg(bg))
                    .when(!selected, |d| d.hover(|s| s.bg(color(t.colors.hover))))
                    .cursor_pointer()
                    .when_some(item.swatch, |d, s| d.child(ColorSwatch::new(s).size(10)))
                    .when_some(item.icon, |d, icon| d.child(Icon::new(icon).muted()))
                    .child(div().flex_1().min_w_0().truncate().child(item.label))
                    .when_some(item.detail, |d, detail| {
                        d.child(
                            text_style(div(), t.text.small)
                                .text_color(color(t.colors.text_muted))
                                // The name of the row stays readable beside a long detail.
                                .max_w(gpui::relative(0.55))
                                .truncate()
                                .child(detail),
                        )
                    })
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        this.select(Some(i), cx);
                        cx.emit(ListEvent::Clicked(i));
                        if e.click_count() == 2 {
                            cx.emit(ListEvent::Activated(i));
                        }
                    }))
            })
            .collect()
    }
}

impl Focusable for VirtualList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for VirtualList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .id(self.id.clone())
            .role(gpui::Role::ListBox)
            .when_some(self.label.as_ref().map(Text::shown), |d, label| {
                d.aria_label(label)
            })
            .key_context(crate::kit::actions::context::LIST)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &PagePrev, _, cx| this.move_by(-PAGE, cx)))
            .on_action(cx.listener(|this, _: &PageNext, _, cx| this.move_by(PAGE, cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, _, cx| this.select(Some(0), cx)))
            .on_action(cx.listener(|this, _: &SelectLast, _, cx| {
                let last = this.items.len().checked_sub(1);
                this.select(last, cx)
            }))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                if let Some(i) = this.selected {
                    cx.emit(ListEvent::Activated(i));
                }
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(ListEvent::Cancelled)))
            .size_full()
            .min_h(px(40.))
            .relative()
            .focus_visible(move |s| s.border_color(color(t.colors.focus_ring)))
            .border_1()
            .border_color(gpui::transparent_black())
            .child(
                uniform_list("rows", self.items.len(), cx.processor(Self::render_rows))
                    .track_scroll(&self.scroll)
                    .size_full(),
            )
    }
}
