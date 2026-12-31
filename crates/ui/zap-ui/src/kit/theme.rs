use std::sync::Arc;

use crate::theme::Theme;
use gpui::{AnyView, App, AppContext as _, Entity, Global, Render, Window};

use crate::kit::style::{color, px16};

struct KitTheme(Arc<Theme>);

impl Global for KitTheme {}

/// The active theme. Cheap to clone; components take it once per render.
pub fn theme(cx: &App) -> Arc<Theme> {
    cx.try_global::<KitTheme>()
        .map(|t| t.0.clone())
        .unwrap_or_else(|| Arc::new(Theme::default()))
}

pub(crate) fn install(cx: &mut App, theme: Theme) {
    sync_base(cx, &theme);
    cx.set_global(KitTheme(Arc::new(theme)));
}

/// Switches the theme and redraws every window.
pub fn set_theme(cx: &mut App, theme: Theme) {
    install(cx, theme);
    cx.refresh_windows();
}

/// GPUI Kit draws carets, selections and scrollbars from its own tokens: keep them in step with ours.
fn sync_base(cx: &mut App, theme: &Theme) {
    let c = &theme.colors;
    let base = gpui_base::Theme::global_mut(cx);
    base.appearance = match theme.appearance {
        crate::theme::Appearance::Light => gpui_base::ThemeAppearance::Light,
        crate::theme::Appearance::Dark => gpui_base::ThemeAppearance::Dark,
    };
    let t = &mut base.tokens.colors;
    t.background = color(c.background);
    t.foreground = color(c.text);
    t.surface = color(c.surface);
    t.surface_foreground = color(c.text);
    t.primary = color(c.accent);
    t.primary_foreground = color(c.text_on_accent);
    t.secondary = color(c.sunken);
    t.secondary_foreground = color(c.text);
    t.muted = color(c.sunken);
    t.muted_foreground = color(c.text_muted);
    t.accent = color(c.hover);
    t.accent_foreground = color(c.text);
    t.destructive = color(c.status.error.fg);
    t.border = color(c.border);
    t.input = color(c.border_strong);
    t.ring = color(c.focus_ring);
    t.selection = color(c.text_selection);
    let r = &mut base.tokens.radius;
    r.sm = px16(theme.radii.sm);
    r.md = px16(theme.radii.md);
    r.lg = px16(theme.radii.lg);
}

/// The window root: GPUI Kit's `Root` (tab order, focus traps, overlays) around `build`'s view. Open every
/// window with it so keyboard navigation works.
pub fn root<V: Render>(
    window: &mut Window,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut gpui::Context<V>) -> V,
) -> Entity<gpui_base::Root> {
    let view: AnyView = cx.new(|cx| build(window, cx)).into();
    cx.new(|cx| gpui_base::Root::new(view, window, cx))
}
