//! Checkbox, radio buttons and switch. Each is a focusable element; Space and Enter toggle it, clicks on
//! the label too.

use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, Toggled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::kit::style::{FocusRing, color, px16, text_style};
use crate::kit::{Icon, IconName, theme};

/// State of a checkbox; `Mixed` for a parent of partly checked children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckState {
    #[default]
    Unchecked,
    Checked,
    Mixed,
}

impl CheckState {
    /// The state after a click: mixed and unchecked become checked.
    pub fn toggled(self) -> CheckState {
        match self {
            CheckState::Checked => CheckState::Unchecked,
            CheckState::Unchecked | CheckState::Mixed => CheckState::Checked,
        }
    }
}

impl From<bool> for CheckState {
    fn from(checked: bool) -> CheckState {
        if checked {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        }
    }
}

type ToggleHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    state: CheckState,
    label: Option<SharedString>,
    disabled: bool,
    on_change: Option<ToggleHandler<CheckState>>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, state: impl Into<CheckState>) -> Checkbox {
        Checkbox {
            id: id.into(),
            state: state.into(),
            label: None,
            disabled: false,
            on_change: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the new state.
    pub fn on_change(mut self, handler: impl Fn(&CheckState, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let c = &t.colors;
        let on = self.state != CheckState::Unchecked;
        let box_size = 14;
        let mark = match self.state {
            CheckState::Checked => Some(IconName::Check),
            CheckState::Mixed => Some(IconName::Minus),
            CheckState::Unchecked => None,
        };
        let next = self.state.toggled();
        let indicator = div()
            .size(px16(box_size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px16(t.radii.sm))
            .border_1()
            .border_color(color(if on { c.accent } else { c.border_strong }))
            .bg(color(if on { c.accent } else { c.sunken }))
            .when_some(mark, |d, m| {
                d.child(Icon::new(m).size(12).color(c.text_on_accent))
            });
        choice_row(self.id, self.label, self.disabled, &t, indicator, move |w, cx| {
            if let Some(h) = &self.on_change {
                h(&next, w, cx);
            }
        })
        .role(Role::CheckBox)
        .aria_toggled(match self.state {
            CheckState::Checked => Toggled::True,
            CheckState::Mixed => Toggled::Mixed,
            CheckState::Unchecked => Toggled::False,
        })
    }
}

fn choice_row(
    id: ElementId,
    label: Option<SharedString>,
    disabled: bool,
    t: &crate::theme::Theme,
    indicator: impl IntoElement,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let row = div()
        .id(id)
        .when_some(label.clone(), |d, name| d.aria_label(name))
        .aria_disabled(disabled)
        .flex()
        .flex_none()
        .items_center()
        .gap(px16(t.spacing.sm))
        .rounded(px16(t.radii.sm))
        .h(px16(t.metrics.row_height))
        .child(indicator)
        .when_some(label, |d, l| {
            d.child(
                text_style(div(), t.text.body)
                    .text_color(color(t.colors.text))
                    .child(l),
            )
        });
    if disabled {
        row.opacity(0.5).cursor_not_allowed()
    } else {
        row.tab_index(0)
            .focus_ring(t)
            .cursor_pointer()
            .on_click(move |_, w, cx| on_toggle(w, cx))
    }
}

/// One option of a [`RadioGroup`] or a standalone radio button.
#[derive(IntoElement)]
pub struct Radio {
    id: ElementId,
    selected: bool,
    label: Option<SharedString>,
    disabled: bool,
    on_select: Option<ToggleHandler<()>>,
}

impl Radio {
    pub fn new(id: impl Into<ElementId>, selected: bool) -> Radio {
        Radio {
            id: id.into(),
            selected,
            label: None,
            disabled: false,
            on_select: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Radio {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let c = &t.colors;
        let indicator = div()
            .size(px(14.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px16(t.radii.full))
            .border_1()
            .border_color(color(if self.selected { c.accent } else { c.border_strong }))
            .bg(color(c.sunken))
            .when(self.selected, |d| {
                d.child(div().size(px(8.)).rounded(px16(t.radii.full)).bg(color(c.accent)))
            });
        choice_row(self.id, self.label, self.disabled, &t, indicator, move |w, cx| {
            if let Some(h) = &self.on_select {
                h(&(), w, cx);
            }
        })
        .role(Role::RadioButton)
        .aria_toggled(if self.selected {
            Toggled::True
        } else {
            Toggled::False
        })
    }
}

/// Radio buttons for `options`, one selected; vertical by default.
#[derive(IntoElement)]
pub struct RadioGroup {
    id: SharedString,
    options: Vec<SharedString>,
    selected: Option<usize>,
    horizontal: bool,
    on_change: Option<ToggleHandler<usize>>,
}

impl RadioGroup {
    pub fn new(
        id: impl Into<SharedString>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> RadioGroup {
        RadioGroup {
            id: id.into(),
            options: options.into_iter().map(Into::into).collect(),
            selected: None,
            horizontal: false,
            on_change: None,
        }
    }

    pub fn selected(mut self, index: Option<usize>) -> Self {
        self.selected = index;
        self
    }

    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for RadioGroup {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let handler = self.on_change;
        div()
            .id(self.id.clone())
            .role(Role::RadioGroup)
            .flex()
            .when(!self.horizontal, |d| d.flex_col())
            .gap(px16(if self.horizontal {
                t.spacing.lg
            } else {
                t.spacing.xxs
            }))
            .children(self.options.into_iter().enumerate().map(|(i, label)| {
                let handler = handler.clone();
                Radio::new(
                    SharedString::from(format!("{}-{i}", self.id)),
                    self.selected == Some(i),
                )
                .label(label)
                .on_select(move |_, w, cx| {
                    if let Some(h) = &handler {
                        h(&i, w, cx);
                    }
                })
            }))
    }
}

/// An on/off switch (the "toggle" of settings).
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    label: Option<SharedString>,
    disabled: bool,
    on_change: Option<ToggleHandler<bool>>,
    /// What screen readers call it when its label is drawn elsewhere.
    name: Option<SharedString>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Switch {
        Switch {
            id: id.into(),
            on,
            label: None,
            name: None,
            disabled: false,
            on_change: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// What screen readers call it when its label is drawn elsewhere (a row of a form).
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let c = &t.colors;
        let on = self.on;
        let track = div()
            .w(px(28.))
            .h(px(16.))
            .flex_none()
            .flex()
            .items_center()
            .px(px(2.))
            .when(on, |d| d.justify_end())
            .rounded(px16(t.radii.full))
            .bg(color(if on { c.accent } else { c.border_strong }))
            .child(
                div()
                    .size(px(12.))
                    .rounded(px16(t.radii.full))
                    .bg(color(c.elevated)),
            );
        choice_row(self.id, self.label, self.disabled, &t, track, move |w, cx| {
            if let Some(h) = &self.on_change {
                h(&!on, w, cx);
            }
        })
        .role(Role::Switch)
        .when_some(self.name, |d, name| d.aria_label(name))
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
    }
}
