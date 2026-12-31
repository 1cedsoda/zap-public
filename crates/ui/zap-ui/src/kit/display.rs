//! Display components: label, icon, severity badge, keybinding hint, colour swatch, empty and loading
//! states.

use std::time::Duration;

use crate::theme::{Rgba, Severity};
use gpui::{
    Animation, AnimationExt as _, App, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Transformation, Window, div, percentage,
    prelude::FluentBuilder as _, px, svg,
};

use crate::kit::style::{color, px16, text_style};
use crate::kit::{Announce, IconName, announced, theme};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LabelSize {
    Caption,
    Small,
    #[default]
    Body,
    /// Body size, semibold.
    Strong,
    Title,
    Heading,
    Mono,
}

/// Text in one step of the type scale.
#[derive(IntoElement)]
pub struct Label {
    text: SharedString,
    size: LabelSize,
    muted: bool,
    color: Option<Rgba>,
    truncate: bool,
    id: Option<ElementId>,
}

impl Label {
    pub fn new(text: impl Into<SharedString>) -> Label {
        Label {
            text: text.into(),
            size: LabelSize::Body,
            muted: false,
            color: None,
            truncate: false,
            id: None,
        }
    }

    pub fn size(mut self, size: LabelSize) -> Label {
        self.size = size;
        self
    }

    pub fn muted(mut self) -> Label {
        self.muted = true;
        self
    }

    pub fn color(mut self, color: Rgba) -> Label {
        self.color = Some(color);
        self
    }

    /// Lets screen readers read the text. Not needed where the element around it is named by it; `id` must be
    /// unique in the element around.
    pub fn id(mut self, id: impl Into<ElementId>) -> Label {
        self.id = Some(id.into());
        self
    }

    /// One line, cut with an ellipsis.
    pub fn truncate(mut self) -> Label {
        self.truncate = true;
        self
    }
}

impl RenderOnce for Label {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let style = match self.size {
            LabelSize::Caption => t.text.caption,
            LabelSize::Small => t.text.small,
            LabelSize::Body => t.text.body,
            LabelSize::Strong => t.text.label,
            LabelSize::Title => t.text.title,
            LabelSize::Heading => t.text.heading,
            LabelSize::Mono => t.text.mono,
        };
        let fg = self.color.unwrap_or(if self.muted {
            t.colors.text_muted
        } else {
            t.colors.text
        });
        text_style(div(), style)
            .when(self.size == LabelSize::Mono, |d| {
                d.font_family(t.text.mono_family)
            })
            .text_color(color(fg))
            .when(self.truncate, |d| d.truncate().min_w_0())
            .child(match self.id {
                Some(id) => gpui::Text::new(id, self.text).into_any_element(),
                None => self.text.into_any_element(),
            })
    }
}

/// An icon of the kit's set, tinted with the text colour (or a given colour).
#[derive(IntoElement)]
pub struct Icon {
    name: IconName,
    size: Option<u16>,
    color: Option<Hsla>,
    muted: bool,
}

impl Icon {
    pub fn new(name: IconName) -> Icon {
        Icon {
            name,
            size: None,
            color: None,
            muted: false,
        }
    }

    /// Size in logical pixels (default: the density's icon size).
    pub fn size(mut self, size: u16) -> Icon {
        self.size = Some(size);
        self
    }

    pub fn color(mut self, color: Rgba) -> Icon {
        self.color = Some(crate::kit::color(color));
        self
    }

    pub fn muted(mut self) -> Icon {
        self.muted = true;
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let size = px16(self.size.unwrap_or(t.metrics.icon));
        let fg = self.color.unwrap_or(color(if self.muted {
            t.colors.text_muted
        } else {
            t.colors.text
        }));
        svg().path(self.name.path()).size(size).flex_none().text_color(fg)
    }
}

/// The icon of a severity.
pub fn severity_icon(severity: Severity) -> IconName {
    match severity {
        Severity::Error => IconName::CircleAlert,
        Severity::Warning => IconName::TriangleAlert,
        Severity::Info => IconName::Info,
        Severity::Hint => IconName::Lightbulb,
        Severity::Success => IconName::CircleCheck,
    }
}

/// A small tinted pill naming a severity, optionally with a count (`3 errors`).
#[derive(IntoElement)]
pub struct SeverityBadge {
    severity: Severity,
    label: Option<SharedString>,
}

impl SeverityBadge {
    pub fn new(severity: Severity) -> SeverityBadge {
        SeverityBadge {
            severity,
            label: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> SeverityBadge {
        self.label = Some(label.into());
        self
    }
}

impl RenderOnce for SeverityBadge {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let s = t.severity(self.severity);
        let label = self.label.unwrap_or_else(|| self.severity.label());
        text_style(div(), t.text.caption)
            .flex()
            .items_center()
            .gap(px16(t.spacing.xs))
            .px(px16(t.spacing.sm))
            .py(px(1.))
            .rounded(px16(t.radii.full))
            .bg(color(s.bg))
            .border_1()
            .border_color(color(s.border))
            .text_color(color(s.fg))
            .child(Icon::new(severity_icon(self.severity)).size(12).color(s.fg))
            .child(label)
    }
}

/// A keybinding hint: each key of `ctrl-shift-p` as a small key cap.
#[derive(IntoElement)]
pub struct KeyBinding {
    keys: SharedString,
}

impl KeyBinding {
    /// `keys` in GPUI's notation (`ctrl-shift-p`, `cmd-k cmd-s` for a chord).
    pub fn new(keys: impl Into<SharedString>) -> KeyBinding {
        KeyBinding { keys: keys.into() }
    }

    /// The caps a keystroke string shows as (`ctrl-shift-p` → `Ctrl`, `Shift`, `P`).
    pub fn caps(keys: &str) -> Vec<String> {
        keys.split_whitespace()
            .flat_map(|stroke| {
                // `-` itself is a key: `ctrl--` is ctrl and minus.
                let mut parts: Vec<&str> = stroke.split('-').collect();
                if stroke.ends_with("--") {
                    parts.truncate(parts.len().saturating_sub(2));
                    parts.push("-");
                }
                parts
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .map(cap_name)
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

/// Untranslated: the words are printed on the keys.
fn cap_name(key: &str) -> String {
    match key {
        "ctrl" => "Ctrl".into(),
        "shift" => "Shift".into(),
        "alt" => "Alt".into(),
        "cmd" => "⌘".into(),
        "platform" => "Super".into(),
        "enter" => "Enter".into(),
        "escape" => "Esc".into(),
        "space" => "Space".into(),
        "tab" => "Tab".into(),
        "backspace" => "⌫".into(),
        "delete" => "Del".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "pageup" => "PgUp".into(),
        "pagedown" => "PgDn".into(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        }
    }
}

impl RenderOnce for KeyBinding {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .children(KeyBinding::caps(&self.keys).into_iter().map(|cap| {
                text_style(div(), t.text.caption)
                    .font_family(t.text.mono_family)
                    .min_w(px(16.))
                    .px(px(4.))
                    .flex()
                    .justify_center()
                    .rounded(px16(t.radii.sm))
                    .border_1()
                    .border_color(color(t.colors.border))
                    .border_b_2()
                    .bg(color(t.colors.sunken))
                    .text_color(color(t.colors.text_muted))
                    .child(cap)
            }))
    }
}

/// A colour chip (net and layer colours), optionally with its name.
#[derive(IntoElement)]
pub struct ColorSwatch {
    color: Rgba,
    label: Option<SharedString>,
    size: u16,
}

impl ColorSwatch {
    pub fn new(color: Rgba) -> ColorSwatch {
        ColorSwatch {
            color,
            label: None,
            size: 14,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> ColorSwatch {
        self.label = Some(label.into());
        self
    }

    pub fn size(mut self, size: u16) -> ColorSwatch {
        self.size = size;
        self
    }
}

impl RenderOnce for ColorSwatch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        // Translucent colours show over a neutral base so they stay visible on any surface.
        let chip = self.color.over(t.colors.sunken);
        div()
            .flex()
            .items_center()
            .gap(px16(t.spacing.sm))
            .child(
                div()
                    .size(px16(self.size))
                    .flex_none()
                    .rounded(px16(t.radii.sm))
                    .bg(color(chip))
                    .border_1()
                    .border_color(color(t.colors.border_strong)),
            )
            .when_some(self.label, |d, label| {
                d.child(Label::new(label).size(LabelSize::Small))
            })
    }
}

/// A rotating loader icon.
#[derive(IntoElement)]
pub struct Spinner {
    size: u16,
}

impl Spinner {
    pub fn new() -> Spinner {
        Spinner { size: 16 }
    }

    pub fn size(mut self, size: u16) -> Spinner {
        self.size = size;
        self
    }
}

impl Default for Spinner {
    fn default() -> Spinner {
        Spinner::new()
    }
}

impl RenderOnce for Spinner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        svg()
            .path(IconName::LoaderCircle.path())
            .size(px16(self.size))
            .flex_none()
            .text_color(color(t.colors.accent_text))
            .with_animation(
                "spinner",
                Animation::new(Duration::from_millis(900)).repeat(),
                |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
            )
    }
}

/// What a list, panel or search shows when it has nothing: an icon, a title, a hint, an optional action.
#[derive(IntoElement)]
pub struct EmptyState {
    icon: IconName,
    title: SharedString,
    hint: Option<SharedString>,
    action: Option<gpui::AnyElement>,
}

impl EmptyState {
    pub fn new(icon: IconName, title: impl Into<SharedString>) -> EmptyState {
        EmptyState {
            icon,
            title: title.into(),
            hint: None,
            action: None,
        }
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> EmptyState {
        self.hint = Some(hint.into());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> EmptyState {
        self.action = Some(action.into_any_element());
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let text = match &self.hint {
            Some(hint) => format!("{}. {hint}", self.title),
            None => self.title.to_string(),
        };
        div()
            .id(ElementId::Name(format!("empty-{}", self.title).into()))
            .role(gpui::Role::Label)
            .aria_value(text)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px16(t.spacing.sm))
            .p(px16(t.spacing.xl))
            .child(Icon::new(self.icon).size(28).muted())
            .child(Label::new(self.title).size(LabelSize::Strong))
            .when_some(self.hint, |d, hint| {
                d.child(Label::new(hint).size(LabelSize::Small).muted())
            })
            .when_some(self.action, |d, action| {
                d.child(div().mt(px16(t.spacing.xs)).child(action))
            })
    }
}

/// A spinner with a message, for panels waiting on work.
#[derive(IntoElement)]
pub struct LoadingState {
    message: SharedString,
}

impl LoadingState {
    pub fn new(message: impl Into<SharedString>) -> LoadingState {
        LoadingState {
            message: message.into(),
        }
    }
}

impl RenderOnce for LoadingState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        announced("loading", self.message.clone(), Announce::Politely)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px16(t.spacing.md))
            .p(px16(t.spacing.xl))
            .child(Spinner::new().size(22))
            .child(Label::new(self.message).size(LabelSize::Small).muted())
    }
}
