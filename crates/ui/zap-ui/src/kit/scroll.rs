use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, canvas, div, fill, point,
    prelude::FluentBuilder as _, px, size,
};

use crate::kit::style::{color, px16};
use crate::kit::theme;

/// An invisible element that scrolls `area` so that the element around it (positioned, inside the area) is in
/// view. Add it on the frame the keyboard moves there, not always: it would undo scrolling by hand.
pub(crate) fn reveal(area: ScrollHandle) -> impl IntoElement {
    canvas(
        move |bounds: Bounds<gpui::Pixels>, window, _| {
            let view = area.bounds();
            let mut offset = area.offset();
            if bounds.top() < view.top() {
                offset.y += view.top() - bounds.top();
            } else if bounds.bottom() > view.bottom() {
                offset.y -= bounds.bottom() - view.bottom();
            } else {
                return;
            }
            area.set_offset(offset);
            window.request_animation_frame();
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A vertically scrolling area with an overlay scrollbar (drawn over the content, no layout space).
#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    children: Vec<AnyElement>,
    handle: Option<ScrollHandle>,
    /// It scrolls sideways too.
    both: bool,
}

impl ScrollArea {
    pub fn new(id: impl Into<ElementId>) -> ScrollArea {
        ScrollArea {
            id: id.into(),
            children: Vec::new(),
            handle: None,
            both: false,
        }
    }

    /// Lets content that is wider than the area scroll sideways.
    pub fn both_ways(mut self) -> ScrollArea {
        self.both = true;
        self
    }

    /// Uses a caller-owned handle (to scroll programmatically).
    pub fn track_scroll(mut self, handle: &ScrollHandle) -> ScrollArea {
        self.handle = Some(handle.clone());
        self
    }
}

impl ParentElement for ScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let handle = match self.handle {
            Some(h) => h,
            None => window
                .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone(),
        };
        let thumb = color(t.colors.scrollbar_thumb);
        let width = px16(t.metrics.scrollbar);
        let radius = px16(t.radii.full);
        let painter = handle.clone();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id(self.id)
                    .size_full()
                    .map(|d| match self.both {
                        true => d.overflow_scroll(),
                        false => d.overflow_y_scroll(),
                    })
                    .track_scroll(&handle)
                    .children(self.children),
            )
            .child(
                // Painted at paint time from the live offset, so it follows scrolling without a re-render.
                canvas(
                    |_, _, _| {},
                    move |bounds: Bounds<gpui::Pixels>, _, window, _| {
                        let view = bounds.size.height;
                        let max = painter.max_offset().y;
                        if max <= px(0.5) || view <= px(0.) {
                            return;
                        }
                        let content = view + max;
                        let length = (view * (view / content)).max(px(24.));
                        let progress = (-painter.offset().y / max).clamp(0.0, 1.0);
                        let y = bounds.origin.y + (view - length) * progress;
                        let x = bounds.origin.x + bounds.size.width - width - px(2.);
                        window.paint_quad(
                            fill(Bounds::new(point(x, y), size(width, length)), thumb).corner_radii(radius),
                        );
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}
