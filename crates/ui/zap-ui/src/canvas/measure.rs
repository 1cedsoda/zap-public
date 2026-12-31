//! The measure tool on the canvas: what it takes under the pointer, its lines over the scene and its words in the corner.

use gpui::{App, Context, Pixels, Point, SharedString, Window};
use zap_base::color::Rgba;
use zap_base::grid::LengthUnit;
use zap_base::num::{Angle, Nm, Point2};
use zap_client::Tool;
use zap_client::measure::{Feature, Measured, Measurement, feature_at};
use zap_scene::{
    Cap, Circle, Fill, HAlign, Item, Layer, LayerId, LayerRole, Polygon, Polyline, Scene, Style, Text, VAlign,
};

use super::rulers::length;
use super::{CanvasView, Mode};

/// How near the pointer has to be to a corner or an edge, in pixels.
const REACH: i64 = 7;
/// The height of the numbers and the length of the marks at the ends, in pixels.
const TEXT: i64 = 11;
const MARK: i64 = 6;

/// The one number that stands at the line.
fn label(of: &Measured, unit: LengthUnit) -> String {
    let length = |v: Nm| length(v, unit);
    if let Some(angle) = of.angle {
        return degrees(angle);
    }
    match (of.radius, of.length.or(of.distance)) {
        (Some(radius), _) => format!("Ø {}", length(Nm(radius.0.saturating_mul(2)))),
        (None, Some(way)) => length(way),
        (None, None) => String::new(),
    }
}

fn degrees(micro: i64) -> String {
    let milli = micro / 1000;
    let text = format!("{}.{:03}", milli / 1000, milli % 1000);
    format!("{}°", text.trim_end_matches('0').trim_end_matches('.'))
}

/// Everything a measurement says, for the corner and for a screen reader.
fn words(of: &Measured, unit: LengthUnit) -> SharedString {
    let length = |v: Nm| length(v, unit);
    let mut out: Vec<SharedString> = Vec::new();
    if let Some(radius) = of.radius {
        out.push(t!(
            "measure-diameter",
            value = length(Nm(radius.0.saturating_mul(2)))
        ));
        out.push(t!("measure-radius", value = length(radius)));
    }
    out.extend(of.length.map(|v| t!("measure-length", value = length(v))));
    out.extend(of.distance.map(|v| t!("measure-distance", value = length(v))));
    out.extend(of.gap.map(|v| t!("measure-gap", value = length(v))));
    out.extend(of.angle.map(|v| t!("measure-angle", value = degrees(v))));
    if let Some((x, y)) = of.step {
        out.push(t!("measure-step", x = length(x), y = length(y)));
    }
    out.join(" · ").into()
}

impl CanvasView {
    /// The feature the tool takes at `position`.
    fn feature(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Feature> {
        let at = self.world(position, window, cx)?;
        let camera = self.plan_camera(cx)?;
        let client = self.session.read(cx).client();
        let scene = client.replica().scenes.get(&self.view)?;
        let reach = Nm(camera.nm_per_pixel.0.saturating_mul(REACH));
        let shown = client.view.shown(&self.view, self.front(cx));
        Some(feature_at(scene, at, client.snap(&self.view, at), reach, shown))
    }

    pub(super) fn measure_to(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let under = self.feature(position, window, cx);
        let view = self.view.clone();
        self.session
            .update(cx, |s, _| s.client_mut().view.measuring.point(&view, under));
        self.changed(cx);
    }

    pub(super) fn measure_click(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(feature) = self.feature(position, window, cx) else {
            return;
        };
        let view = self.view.clone();
        self.session
            .update(cx, |s, _| s.client_mut().view.measuring.click(&view, feature));
        self.changed(cx);
    }

    /// What the tool says now: the measurement that the pointer makes, or what to do.
    pub(super) fn measure_words(&self, cx: &App) -> SharedString {
        let unit = self.grid_settings(cx).unit;
        let client = self.session.read(cx).client();
        match client.view.measuring.live(&self.view) {
            Some(live) => words(&live.measured, unit),
            None => t!("hint-measure"),
        }
    }

    /// The measurements over the scene. They keep their size on the screen, so they are drawn anew when it is zoomed.
    pub(super) fn draw_measurements(&mut self, scene: &mut Scene, color: Rgba, cx: &App) {
        self.measured_at = None;
        if self.mode != Mode::Plan {
            return;
        }
        let client = self.session.read(cx).client();
        let of = &client.view.measuring;
        let is_on = self.tool(cx) == Tool::Measure;
        let live = of.live(&self.view).filter(|_| is_on);
        let marked = of.features(&self.view).filter(|_| is_on);
        let Some(camera) = client.view.seen(&self.view) else {
            return;
        };
        let pixel = camera.nm_per_pixel.0.max(1) as f32 * self.ratio;
        let pen = Pen {
            unit: self.grid_settings(cx).unit,
            pixel: pixel as i64,
            items: Vec::new(),
            numbers: Vec::new(),
        };
        let mut pen = marked.fold(pen, Pen::feature);
        for each in of.pinned(&self.view).iter().chain(&live) {
            pen.measurement(each);
        }
        if pen.items.is_empty() {
            return;
        }
        self.measured_at = Some(camera.nm_per_pixel);
        let top = scene.layers.values().map(|l| l.z).max().unwrap_or(0);
        let id = scene.layers.keys().map(|id| id.0).max().unwrap_or(0);
        // Untranslated: the layer panel lists no overlay.
        for (above, items) in [(1, pen.items), (2, pen.numbers)] {
            let z = top.saturating_add(above);
            let mut layer = Layer::new("measure", LayerRole::Dimension, color, z);
            layer.items = items.into();
            scene
                .layers
                .insert(LayerId(id.saturating_add(above.unsigned_abs())), layer);
        }
    }
}

struct Pen {
    unit: LengthUnit,
    /// The size of a pixel.
    pixel: i64,
    items: Vec<Item>,
    /// With their plates; above every line.
    numbers: Vec<Item>,
}

impl Pen {
    fn line(&mut self, points: Vec<Point2>, pixels: i64) {
        self.items.push(Item::new(Polyline {
            points,
            width: Nm(self.pixel * pixels),
            cap: Cap::Round,
            closed: false,
        }));
    }

    /// Marks what the tool holds on to.
    fn feature(mut self, of: Feature) -> Pen {
        match of {
            Feature::Edge(a, b) => self.line(vec![a, b], 3),
            Feature::Point(center) => self.ring(center, Nm(self.pixel * MARK / 2)),
            Feature::Round { center, radius } => self.ring(center, radius),
        }
        self
    }

    fn ring(&mut self, center: Point2, radius: Nm) {
        let width = Nm(self.pixel * 2);
        let ring = Item::new(Circle { center, radius });
        self.items.push(ring.with_style(Style {
            fill: Fill::Outline { width },
            ..Style::default()
        }));
    }

    fn measurement(&mut self, of: &Measurement) {
        let (a, b) = of.line;
        // Readable on copper of any color: the line on a light one, the number on a plate.
        self.line(vec![a, b], 4);
        if let Some(under) = self.items.last_mut() {
            under.style.color = Some(Rgba::WHITE);
        }
        self.line(vec![a, b], 2);
        let (dx, dy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
        let way = zap_base::num::math::hypot(dx, dy);
        // Across the line; of two features that touch straight up.
        let across = if way < 1.0 {
            (0.0, 1.0)
        } else {
            (-dy / way, dx / way)
        };
        let across = if across.1 < 0.0 || (across.1 == 0.0 && across.0 > 0.0) {
            (-across.0, -across.1)
        } else {
            across
        };
        let beside = |p: Point2, pixels: i64| {
            let by = (self.pixel * pixels) as f64;
            Point2::new(
                Nm(p.x.0.saturating_add((across.0 * by) as i64)),
                Nm(p.y.0.saturating_add((across.1 * by) as i64)),
            )
        };
        let ends = [a, b].map(|end| vec![beside(end, -MARK), beside(end, MARK)]);
        let middle = a.lerp(b, 1, 2).unwrap_or(a);
        let text = Text {
            anchor: beside(middle, TEXT + 6),
            text: label(&of.measured, self.unit),
            height: Nm(self.pixel * TEXT),
            rotation: Angle::ZERO,
            // Beside a steep line the text starts at it.
            h_align: match across.0 {
                x if x < -0.5 => HAlign::Right,
                x if x > 0.5 => HAlign::Left,
                _ => HAlign::Center,
            },
            v_align: VAlign::Middle,
            mirrored: false,
            italic: false,
        };
        for end in ends {
            self.line(end, 2);
        }
        // `Text::bounds` estimates narrower than digits are; the plate needs the width that is drawn.
        let width = zap_scene::render::text_extent_nm(&text).map_or(0, |(width, _)| width);
        let left = match text.h_align {
            HAlign::Left => 0,
            HAlign::Center => -width / 2,
            HAlign::Right => -width,
        };
        let (x, y) = (self.pixel * 5, self.pixel * (TEXT / 2 + 4));
        let corner = |x: i64, y: i64| Point2::new(Nm(text.anchor.x.0 + x), Nm(text.anchor.y.0 + y));
        let (lo, hi) = (corner(left - x, -y), corner(left + width + x, y));
        self.numbers.push(Item::new(Polygon {
            outer: vec![lo, Point2::new(hi.x, lo.y), hi, Point2::new(lo.x, hi.y)].into(),
            holes: Vec::new(),
        }));
        let mut text = Item::new(text);
        text.style.color = Some(Rgba::WHITE);
        self.numbers.push(text);
    }
}
