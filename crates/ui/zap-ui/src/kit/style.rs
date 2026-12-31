use std::cell::Cell;
use std::rc::Rc;

use crate::theme::{Rgba, TextStyle, Theme};
use gpui::{
    Anchor, Anchored, Bounds, BoxShadow, Canvas, FontFallbacks, FontWeight, Hsla, InteractiveElement, Pixels,
    Styled, anchored, canvas, point, px, rgba,
};

/// A theme colour as a GPUI colour.
pub fn color(c: Rgba) -> Hsla {
    rgba(c.to_u32()).into()
}

/// A token in logical pixels.
pub fn px16(v: u16) -> Pixels {
    px(f32::from(v))
}

/// Applies a step of the type scale.
pub fn text_style<E: Styled>(element: E, style: TextStyle) -> E {
    element
        .text_size(px16(style.size))
        .line_height(px16(style.line_height))
        .font_weight(FontWeight(f32::from(style.weight)))
}

/// The UI's font, for the root of a window: IBM Plex Sans, and for what it lacks the Simplified Chinese faces of
/// the systems by name, since the font a system picks by itself may write Han characters the Japanese way.
pub fn app_font<E: Styled>(mut element: E, theme: &Theme) -> E {
    // Untranslated: names of fonts.
    const CHINESE: [&str; 5] = [
        "Noto Sans SC",
        "Noto Sans CJK SC",
        "Source Han Sans SC",
        "PingFang SC",
        "Microsoft YaHei",
    ];
    element = element.font_family(theme.text.sans_family);
    let fallbacks = CHINESE.map(str::to_owned).to_vec();
    element.text_style().font_fallbacks = Some(FontFallbacks::from_fonts(fallbacks));
    element
}
/// The keyboard focus ring: shown only for keyboard focus (`focus-visible`), drawn as an inset shadow so
/// the layout does not move and transparent (ghost) controls are not filled by it.
pub trait FocusRing: InteractiveElement + Styled + Sized {
    fn focus_ring(self, theme: &Theme) -> Self {
        let ring = color(theme.colors.focus_ring);
        let width = px16(theme.metrics.focus_ring);
        self.focus_visible(move |s| {
            s.shadow(vec![
                BoxShadow::new(px(0.), px(0.), ring).spread_radius(width).inset(),
            ])
        })
    }
}

impl<E: InteractiveElement + Styled> FocusRing for E {}

/// Focuses `handle` of a popup opened just now, and again once it is drawn: a handle focused before its
/// element is in the rendered frame did not keep the keyboard (menus opened by a click ignored Up and
/// Down), so the focus is repeated on the frame that first shows it.
pub fn focus_when_shown(handle: &gpui::FocusHandle, window: &mut gpui::Window, cx: &mut gpui::App) {
    handle.focus(window, cx);
    let handle = handle.clone();
    window.on_next_frame(move |window, cx| handle.focus(window, cx));
}

/// An invisible element over the whole of its parent that stores its bounds in `cell` at prepaint, for
/// anchoring popups and converting pointer positions. When the bounds change, the view renders again on the
/// next frame, so popups opened before the first layout land in the right place.
pub(crate) fn track_bounds(cell: Rc<Cell<Bounds<Pixels>>>) -> Canvas<()> {
    canvas(
        move |bounds, window, _| {
            if cell.get() != bounds {
                cell.set(bounds);
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    // Without an edge it would start below the children before it.
    .top_0()
    .left_0()
    .size_full()
}

/// What opens from `target`: below it by `gap`, or above it where the window has no room below, never over it.
pub(crate) fn beside(target: Bounds<Pixels>, gap: Pixels) -> Anchored {
    anchored()
        .attach(target, Anchor::BottomLeft)
        .offset(point(px(0.), gap))
        .snap_to_window_with_margin(px(8.))
}

/// The drop shadow of menus, popovers and dialogs.
pub(crate) fn elevation(theme: &Theme) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(4.), color(theme.colors.shadow)).blur_radius(px(14.))]
}
