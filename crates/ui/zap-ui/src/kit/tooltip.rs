use gpui::{
    AnyView, App, AppContext as _, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, prelude::FluentBuilder as _,
};

use crate::kit::style::{color, elevation, px16, text_style};
use crate::kit::{KeyHint, theme};

/// The content of a tooltip: a short text and an optional keybinding.
#[derive(Debug)]
pub struct Tooltip {
    title: SharedString,
    keys: Option<SharedString>,
}

impl Tooltip {
    /// The tooltip content as a view of its own (to show it outside a hover, e.g. in a gallery).
    pub fn new(title: impl Into<SharedString>, keys: Option<SharedString>) -> Tooltip {
        Tooltip {
            title: title.into(),
            keys,
        }
    }

    /// A builder for `.tooltip(...)` on any interactive element.
    pub fn text(title: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let title = title.into();
        move |_, cx| {
            cx.new(|_| Tooltip {
                title: title.clone(),
                keys: None,
            })
            .into()
        }
    }

    /// A tooltip naming a command and its keybinding.
    pub fn with_keys(
        title: impl Into<SharedString>,
        keys: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let (title, keys) = (title.into(), keys.into());
        move |_, cx| {
            cx.new(|_| Tooltip {
                title: title.clone(),
                keys: Some(keys.clone()),
            })
            .into()
        }
    }
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        // GPUI positions tooltips at the cursor; the margin keeps it clear of the pointer.
        div().pl(px16(t.spacing.md)).pt(px16(t.spacing.lg)).child(
            text_style(div(), t.text.small)
                .flex()
                .items_center()
                .gap(px16(t.spacing.md))
                .px(px16(t.spacing.md))
                .py(px16(t.spacing.xs))
                .rounded(px16(t.radii.md))
                .bg(color(t.colors.elevated))
                .border_1()
                .border_color(color(t.colors.border))
                .shadow(elevation(&t))
                .text_color(color(t.colors.text))
                .child(self.title.clone())
                .when_some(self.keys.clone(), |d, keys| d.child(KeyHint::new(keys))),
        )
    }
}
