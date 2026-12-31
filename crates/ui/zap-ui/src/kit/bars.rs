//! Toolbar and status bar: horizontal strips of controls.

use crate::theme::Severity;
use gpui::{
    AnyElement, App, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};

use crate::kit::actions::{SelectNext, SelectPrev, context};
use crate::kit::display::severity_icon;
use crate::kit::style::{color, px16, text_style};
use crate::kit::{Icon, IconName, theme};

/// Moves the keyboard to the next or previous control inside `bar`, and nowhere at its ends.
fn step_within(bar: &FocusHandle, forward: bool, window: &mut Window, cx: &mut App) {
    let before = window.focused(cx);
    if forward {
        window.focus_next(cx);
    } else {
        window.focus_prev(cx);
    }
    if let Some(before) = before.filter(|_| !bar.contains_focused(window, cx) || bar.is_focused(window)) {
        before.focus(window, cx);
    }
}

/// A group of toolbar controls; groups are divided by a thin line.
#[derive(IntoElement, Default)]
pub struct ToolbarGroup {
    label: Option<(&'static str, SharedString)>,
    children: Vec<AnyElement>,
}

impl ToolbarGroup {
    pub fn new() -> ToolbarGroup {
        ToolbarGroup::default()
    }

    /// What screen readers call the group, and its id, unique in its bar.
    pub fn label(mut self, id: &'static str, label: impl Into<SharedString>) -> ToolbarGroup {
        self.label = Some((id, label.into()));
        self
    }
}

impl ParentElement for ToolbarGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ToolbarGroup {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let row = div()
            .flex()
            .items_center()
            .gap(px16(t.spacing.xxs))
            .children(self.children);
        match self.label {
            Some((id, label)) => row.id(id).role(Role::Group).aria_label(label).into_any_element(),
            None => row.into_any_element(),
        }
    }
}

/// A bar of tools: groups on the left, optional groups on the right.
#[derive(IntoElement, Default)]
pub struct Toolbar {
    start: Vec<ToolbarGroup>,
    end: Vec<AnyElement>,
    label: Option<SharedString>,
    focus: Option<FocusHandle>,
}

impl Toolbar {
    pub fn new() -> Toolbar {
        Toolbar::default()
    }

    pub fn group(mut self, group: ToolbarGroup) -> Toolbar {
        self.start.push(group);
        self
    }

    /// What screen readers call the bar.
    pub fn label(mut self, label: impl Into<SharedString>) -> Toolbar {
        self.label = Some(label.into());
        self
    }

    /// `focus` contains the bar's controls: Left and Right move between them while one has the keyboard.
    pub fn track_focus(mut self, focus: &FocusHandle) -> Toolbar {
        self.focus = Some(focus.clone());
        self
    }

    /// Right-aligned content (search, mode switch).
    pub fn end(mut self, element: impl IntoElement) -> Toolbar {
        self.end.push(element.into_any_element());
        self
    }
}

impl RenderOnce for Toolbar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let count = self.start.len();
        let divider = color(t.colors.border);
        div()
            .id("toolbar")
            .role(Role::Toolbar)
            .when_some(self.label, |d, label| d.aria_label(label))
            .key_context(context::TOOLBAR)
            .when_some(self.focus, |d, focus| {
                let (prev, next) = (focus.clone(), focus.clone());
                d.track_focus(&focus)
                    .on_action(move |_: &SelectPrev, window, cx| step_within(&prev, false, window, cx))
                    .on_action(move |_: &SelectNext, window, cx| step_within(&next, true, window, cx))
            })
            // A click on a tool leaves the keyboard where it is: the keys of the canvas go on working.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .h(px16(t.metrics.bar_height))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px16(t.spacing.sm))
            .px(px16(t.spacing.sm))
            .bg(color(t.colors.surface))
            .border_b_1()
            .border_color(color(t.colors.border))
            .children(self.start.into_iter().enumerate().flat_map(|(i, g)| {
                let sep = (i + 1 < count).then(|| {
                    div()
                        .w(gpui::px(1.))
                        .h(px16(t.metrics.icon + 4))
                        .bg(divider)
                        .into_any_element()
                });
                std::iter::once(g.into_any_element()).chain(sep)
            }))
            .child(div().flex_1())
            .children(self.end)
    }
}

/// "1 error", "3 warnings".
pub(crate) fn severity_count(severity: Severity, count: usize) -> SharedString {
    match severity {
        Severity::Error => t!("count-errors", count = count),
        Severity::Warning => t!("count-warnings", count = count),
        Severity::Info | Severity::Success => t!("count-infos", count = count),
        Severity::Hint => t!("count-hints", count = count),
    }
}

/// One item of a status bar.
#[derive(IntoElement)]
pub struct StatusItem {
    id: &'static str,
    icon: Option<(IconName, Option<crate::theme::Rgba>)>,
    text: SharedString,
    /// What screen readers say when the text alone is not enough.
    name: Option<SharedString>,
    muted: bool,
}

impl StatusItem {
    /// `id` is unique in the bar.
    pub fn new(id: &'static str, text: impl Into<SharedString>) -> StatusItem {
        StatusItem {
            id,
            icon: None,
            text: text.into(),
            name: None,
            muted: true,
        }
    }

    pub fn icon(mut self, icon: IconName) -> StatusItem {
        self.icon = Some((icon, None));
        self
    }

    /// An item counting findings of a severity (`2` with the warning icon in warning colour).
    pub fn severity(id: &'static str, severity: Severity, count: usize, cx: &App) -> StatusItem {
        let fg = theme(cx).severity(severity).fg;
        StatusItem {
            id,
            icon: Some((severity_icon(severity), Some(fg))),
            text: count.to_string().into(),
            name: Some(severity_count(severity, count)),
            muted: false,
        }
    }
}

impl RenderOnce for StatusItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let name = self.name.unwrap_or_else(|| self.text.clone());
        text_style(div(), t.text.caption)
            .id(self.id)
            .role(Role::Label)
            .aria_value(name)
            .flex()
            .items_center()
            .gap(px16(t.spacing.xs))
            .text_color(color(if self.muted {
                t.colors.text_muted
            } else {
                t.colors.text
            }))
            .when_some(self.icon, |d, (icon, tint)| {
                d.child(match tint {
                    Some(c) => Icon::new(icon).size(12).color(c),
                    None => Icon::new(icon).size(12).muted(),
                })
            })
            .child(self.text)
    }
}

/// The bar at the bottom of a window: items on the left and on the right.
#[derive(IntoElement, Default)]
pub struct StatusBar {
    start: Vec<AnyElement>,
    end: Vec<AnyElement>,
    focus: Option<FocusHandle>,
}

impl StatusBar {
    pub fn new() -> StatusBar {
        StatusBar::default()
    }

    /// `focus` contains the bar's controls.
    pub fn track_focus(mut self, focus: &FocusHandle) -> StatusBar {
        self.focus = Some(focus.clone());
        self
    }

    pub fn start(mut self, item: impl IntoElement) -> StatusBar {
        self.start.push(item.into_any_element());
        self
    }

    pub fn end(mut self, item: impl IntoElement) -> StatusBar {
        self.end.push(item.into_any_element());
        self
    }
}

impl RenderOnce for StatusBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        div()
            .id("status-bar")
            .role(Role::Group)
            .aria_label(t!("kit-status-bar"))
            .when_some(self.focus, |d, focus| d.track_focus(&focus))
            .h(px16(t.metrics.status_height))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px16(t.spacing.lg))
            .px(px16(t.spacing.md))
            .bg(color(t.colors.surface))
            .border_t_1()
            .border_color(color(t.colors.border))
            .children(self.start)
            .child(div().flex_1())
            .children(self.end)
    }
}

#[cfg(test)]
mod tests {
    use super::severity_count;
    use crate::theme::Severity;

    #[test]
    fn counts_are_said_in_words() {
        assert_eq!(severity_count(Severity::Error, 0), "0 errors");
        assert_eq!(severity_count(Severity::Error, 1), "1 error");
        assert_eq!(severity_count(Severity::Warning, 3), "3 warnings");
    }
}
