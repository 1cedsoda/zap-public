use std::rc::Rc;

use crate::theme::Theme;
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};

use crate::kit::style::{FocusRing, color, px16, text_style};
use crate::kit::{Icon, IconName, Tooltip, theme};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    /// The one main action of a view or dialog.
    Primary,
    #[default]
    Secondary,
    /// No frame until hovered: toolbars, inline actions.
    Ghost,
    /// Destructive actions.
    Danger,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    /// Two thirds of the control height: inline in rows.
    Small,
    #[default]
    Medium,
}

struct Look {
    bg: gpui::Hsla,
    hover: gpui::Hsla,
    active: gpui::Hsla,
    fg: gpui::Hsla,
    border: gpui::Hsla,
}

fn look(t: &Theme, variant: ButtonVariant, selected: bool) -> Look {
    let c = &t.colors;
    let transparent = gpui::transparent_black();
    match variant {
        ButtonVariant::Primary => Look {
            bg: color(c.accent),
            hover: color(c.accent_hover),
            active: color(c.accent_hover),
            fg: color(c.text_on_accent),
            border: color(c.accent),
        },
        ButtonVariant::Danger => Look {
            bg: color(c.status.error.fg),
            hover: color(c.status.error.fg.mix(c.text, 40)),
            active: color(c.status.error.fg.mix(c.text, 60)),
            fg: color(if t.appearance == crate::theme::Appearance::Dark {
                c.background
            } else {
                c.text_on_accent
            }),
            border: color(c.status.error.fg),
        },
        ButtonVariant::Secondary => Look {
            bg: color(if selected { c.selection } else { c.sunken }),
            hover: color(c.hover.over(c.sunken)),
            active: color(c.active.over(c.sunken)),
            fg: color(if selected { c.accent_text } else { c.text }),
            border: color(c.border_strong),
        },
        ButtonVariant::Ghost => Look {
            bg: if selected { color(c.active) } else { transparent },
            hover: color(c.hover),
            active: color(c.active),
            fg: color(if selected { c.accent_text } else { c.text }),
            border: transparent,
        },
    }
}

/// A push button with a label and an optional leading icon. Enter and Space press it when focused.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    icon: Option<IconName>,
    variant: ButtonVariant,
    size: ButtonSize,
    disabled: bool,
    selected: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
    full_width: bool,
    left: bool,
    name: Option<SharedString>,
    keys: Option<SharedString>,
    pressed: Option<bool>,
    expanded: Option<bool>,
    tab_stop: bool,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
        Button {
            id: id.into(),
            label: Some(label.into()),
            icon: None,
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Medium,
            disabled: false,
            selected: false,
            tooltip: None,
            on_click: None,
            full_width: false,
            left: false,
            name: None,
            keys: None,
            pressed: None,
            expanded: None,
            tab_stop: true,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    pub fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Pressed look of a toggle button; screen readers say whether it is pressed.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self.pressed = Some(selected);
        self
    }

    /// For a button that opens something (a menu, a panel): whether that is open. Looks pressed while it is.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.selected = expanded;
        self.expanded = Some(expanded);
        self
    }

    /// What screen readers call it when the label (or an icon button's tooltip) does not say enough alone.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// The key that does the same, in GPUI's notation (`ctrl-z`), shown in the tooltip.
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys = Some(keys.into());
        self
    }

    /// Leaves it out of the Tab order, where its container offers the same by keyboard.
    pub fn skip_tab(mut self) -> Self {
        self.tab_stop = false;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// The label starts at the left and is cut where the button ends: a row of a list.
    pub fn left(mut self) -> Self {
        self.left = true;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let l = look(&t, self.variant, self.selected);
        let height = match self.size {
            ButtonSize::Small => t.metrics.control_height * 3 / 4,
            ButtonSize::Medium => t.metrics.control_height,
        };
        let style = if self.variant == ButtonVariant::Primary {
            t.text.label
        } else {
            t.text.body
        };
        let icon_color = if self.disabled {
            t.colors.text_disabled
        } else if self.variant == ButtonVariant::Primary {
            t.colors.text_on_accent
        } else if self.selected {
            t.colors.accent_text
        } else {
            t.colors.text
        };
        let only_icon = self.label.is_none();
        // Screen readers name the button by its label, an icon button by its tooltip.
        let accessible = self
            .name
            .or_else(|| self.label.clone())
            .or_else(|| self.tooltip.clone());
        let described = self
            .tooltip
            .clone()
            .filter(|tip| Some(tip) != accessible.as_ref());
        let keys = self.keys;
        let base = div()
            .id(self.id)
            .role(gpui::Role::Button)
            .when_some(accessible, |d, name| d.aria_label(name))
            .when_some(described, |d, text| d.aria_description(text))
            .when_some(keys.clone(), |d, keys| d.aria_keyshortcuts(keys))
            .when_some(self.pressed, |d, on| {
                d.aria_toggled(if on {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
            })
            .when_some(self.expanded, |d, open| d.aria_expanded(open))
            .aria_disabled(self.disabled)
            .h(px16(height))
            .when(only_icon, |d| d.w(px16(height)).justify_center())
            .when(!only_icon, |d| {
                d.px(px16(if self.size == ButtonSize::Small {
                    t.spacing.sm
                } else {
                    t.metrics.control_padding
                }))
            })
            .when(self.full_width, |d| d.w_full())
            .when(self.full_width && !self.left, |d| d.justify_center())
            .flex()
            .flex_none()
            .items_center()
            .gap(px16(t.spacing.sm))
            .rounded(px16(t.radii.md))
            .border_1()
            .border_color(l.border)
            .bg(l.bg)
            .text_color(l.fg)
            .when_some(self.icon, |d, icon| d.child(Icon::new(icon).color(icon_color)))
            .when_some(self.label, |d, label| {
                let text = text_style(div(), style).child(label);
                d.child(if self.left {
                    text.min_w_0().truncate()
                } else {
                    text
                })
            })
            .when_some(self.tooltip, |d, tip| match keys {
                Some(keys) => d.tooltip(Tooltip::with_keys(tip, keys)),
                None => d.tooltip(Tooltip::text(tip)),
            });
        if self.disabled {
            base.opacity(0.5)
                .text_color(color(t.colors.text_disabled))
                .cursor_not_allowed()
        } else {
            let (hover, active) = (l.hover, l.active);
            base.tab_index(0)
                .tab_stop(self.tab_stop)
                .focus_ring(&t)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(move |s| s.bg(active))
                .when_some(self.on_click, |d, handler| {
                    d.on_click(move |e, w, cx| handler(e, w, cx))
                })
        }
    }
}

/// A square button showing only an icon; the tooltip names it (and is its accessible label).
#[derive(IntoElement)]
pub struct IconButton {
    inner: Button,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: IconName, tooltip: impl Into<SharedString>) -> IconButton {
        let mut inner = Button::new(id, "").icon(icon).ghost().tooltip(tooltip);
        inner.label = None;
        IconButton { inner }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.inner = self.inner.variant(variant);
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.inner = self.inner.size(size);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.inner = self.inner.selected(selected);
        self
    }

    /// See [`Button::name`].
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.inner = self.inner.name(name);
        self
    }

    /// See [`Button::keys`].
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.inner = self.inner.keys(keys);
        self
    }

    /// See [`Button::skip_tab`].
    pub fn skip_tab(mut self) -> Self {
        self.inner = self.inner.skip_tab();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.inner = self.inner.disabled(disabled);
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_click(handler);
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.inner
    }
}
