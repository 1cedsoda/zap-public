//! The legend of the colors that show drop or density over the copper of the board.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{CanvasView, Mode};
use crate::kit::{Label, LabelSize, color, px16, theme};
use crate::model::current::CurrentMap;

/// The colors in the bar; enough that the steps between them are hard to see.
const STEPS: i64 = 40;
const STEP_WIDTH: f32 = 5.0;

impl CanvasView {
    /// The colors in force: those of the board in the plan view.
    pub(super) fn current_map<'a>(&self, cx: &'a App) -> Option<&'a CurrentMap> {
        let map = self.session.read(cx).currents();
        map.filter(|_| self.is_board() && self.mode == Mode::Plan)
    }

    pub(super) fn current_legend(&self, cx: &App) -> Option<AnyElement> {
        let map = self.current_map(cx)?;
        let t = theme(cx);
        let steps = (0..STEPS).map(|i| {
            let c = map.color(map.end.saturating_mul(i) / (STEPS - 1));
            let c = crate::theme::Rgba {
                r: c.r,
                g: c.g,
                b: c.b,
                a: c.a,
            };
            div().w(px(STEP_WIDTH)).h(px(10.)).bg(color(c))
        });
        let marks = map.marks().map(|mark| Label::new(mark).size(LabelSize::Small));
        Some(
            div()
                .id("current-legend")
                .role(gpui::Role::Group)
                .aria_label(t!("current-legend", what = map.measure.title()))
                .absolute()
                // Above the line that names the renderer.
                .bottom(px(30.))
                .right(px16(t.spacing.md))
                .p(px16(t.spacing.xs))
                .flex()
                .flex_col()
                .gap(px16(t.spacing.xxs))
                .rounded(px16(t.radii.md))
                .border_1()
                .border_color(color(t.colors.border))
                .bg(color(t.colors.surface))
                .occlude()
                .child(Label::new(map.measure.title()).size(LabelSize::Small).muted())
                .child(div().flex().children(steps))
                .child(div().flex().justify_between().children(marks))
                .into_any_element(),
        )
    }
}
