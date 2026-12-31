use zap_base::num::{Angle, Nm, Point2};

use crate::SourceId;
use zap_base::color::Rgba;

/// The points of a closed ring. Shared, for the scene shows the rings of the board, and those of poured zones are long.
pub type Ring = std::sync::Arc<[Point2]>;

/// Identifies what a drawn item stands for when it is picked. Opaque to the scene and the renderer; the
/// producer maps it back to a design object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PickId(pub u64);

/// One drawable thing on a layer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Item {
    pub shape: Shape,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Style::is_default"))]
    pub style: Style,
    /// `None`: the item is drawn but cannot be picked.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub pick: Option<PickId>,
    /// What made the item; `None` only for what stands for nothing in a design (a drawing of its own, a
    /// draft of a tool).
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub source: Option<SourceId>,
}

impl Item {
    pub fn new(shape: impl Into<Shape>) -> Item {
        Item {
            shape: shape.into(),
            style: Style::default(),
            pick: None,
            source: None,
        }
    }

    pub fn with_pick(mut self, pick: PickId) -> Item {
        self.pick = Some(pick);
        self
    }

    pub fn with_source(mut self, source: SourceId) -> Item {
        self.source = Some(source);
        self
    }

    pub fn with_style(mut self, style: Style) -> Item {
        self.style = style;
        self
    }
}

/// How an item is painted. On the wire only what is not as in the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(default)
)]
pub struct Style {
    /// `None`: the layer's color.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub color: Option<Rgba>,
    /// Applies to areas (polygons, circles); strokes and text ignore it.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Fill::is_solid"))]
    pub fill: Fill,
    /// Strokes only: the color runs from `color` at the first point to this one at the last, along the
    /// straight line between them. A renderer without gradients uses `color`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub fade_to: Option<Rgba>,
    /// Strokes and outlines only: dashed, dashes and gaps this long. A renderer without dashes draws solid.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub dash: Option<Nm>,
    /// Strokes and outlines only: painted with diagonal stripes of `color` and this color, each stripe
    /// the given width. A renderer without patterns paints `color`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub hatch: Option<(Rgba, Nm)>,
    /// Not painted: instead it fades out what lies below it in draw order (lower layers; never the
    /// grid), by the alpha of `color`, with edges blurred over this radius. A renderer without masks
    /// paints it as a filled area in `color`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub cutout: Option<Nm>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Fill {
    #[default]
    Solid,
    /// Only the boundary, as a stroke of this width centered on it.
    Outline { width: Nm },
}

#[cfg(feature = "serde")]
impl Style {
    fn is_default(&self) -> bool {
        *self == Style::default()
    }
}

#[cfg(feature = "serde")]
impl Fill {
    fn is_solid(&self) -> bool {
        *self == Fill::Solid
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Shape {
    Polyline(Polyline),
    Polygon(Polygon),
    Circle(Circle),
    Arc(Arc),
    Text(Text),
}

impl Shape {
    /// Moves it by `(dx, dy)`.
    pub fn translate(&mut self, dx: Nm, dy: Nm) {
        let mv = |p: &mut Point2| {
            p.x = Nm(p.x.0.saturating_add(dx.0));
            p.y = Nm(p.y.0.saturating_add(dy.0));
        };
        match self {
            Shape::Polyline(line) => line.points.iter_mut().for_each(mv),
            Shape::Polygon(polygon) => {
                Ring::make_mut(&mut polygon.outer).iter_mut().for_each(mv);
                polygon.holes.iter_mut().flat_map(Ring::make_mut).for_each(mv);
            }
            Shape::Circle(c) => mv(&mut c.center),
            Shape::Arc(a) => mv(&mut a.center),
            Shape::Text(t) => mv(&mut t.anchor),
        }
    }
}

/// End of an open stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Cap {
    /// Half a width beyond the end point, rounded: what a round aperture or a router leaves.
    #[default]
    Round,
    /// Half a width beyond the end point, square.
    Square,
    /// Ends exactly at the end point.
    Butt,
}

/// A stroked path, as a trace or a line of silkscreen. Joins are round.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Polyline {
    #[cfg_attr(feature = "serde", serde(with = "crate::wire"))]
    pub points: Vec<Point2>,
    pub width: Nm,
    pub cap: Cap,
    /// Connects the last point back to the first.
    pub closed: bool,
}

/// A filled area. Holes are cut out regardless of their winding.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Polygon {
    #[cfg_attr(feature = "serde", serde(with = "crate::wire"))]
    pub outer: Ring,
    #[cfg_attr(feature = "serde", serde(with = "crate::wire::rings"))]
    pub holes: Vec<Ring>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Circle {
    pub center: Point2,
    pub radius: Nm,
}

/// A stroked circular arc from `start`, counterclockwise for a positive `sweep`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Arc {
    pub center: Point2,
    pub radius: Nm,
    pub start: Angle,
    pub sweep: Angle,
    pub width: Nm,
    pub cap: Cap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum HAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum VAlign {
    Top,
    Middle,
    /// The baseline of the first line.
    #[default]
    Baseline,
    Bottom,
}

/// How far italic text leans: to the right for its height above the baseline, about 11 degrees as the italics of the
/// interface's font.
pub const SLANT: f64 = 0.2;
/// Text as data: shaping and glyphs are the consumer's business.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Text {
    pub anchor: Point2,
    pub text: String,
    /// Cap height.
    pub height: Nm,
    /// Counterclockwise about the anchor.
    pub rotation: Angle,
    pub h_align: HAlign,
    pub v_align: VAlign,
    /// Read from the other side (bottom silkscreen): mirrored about the vertical axis through the anchor.
    pub mirrored: bool,
    /// Leaning to the right by [`SLANT`].
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "core::ops::Not::not")
    )]
    pub italic: bool,
}

impl From<Polyline> for Shape {
    fn from(value: Polyline) -> Shape {
        Shape::Polyline(value)
    }
}

impl From<Polygon> for Shape {
    fn from(value: Polygon) -> Shape {
        Shape::Polygon(value)
    }
}

impl From<Circle> for Shape {
    fn from(value: Circle) -> Shape {
        Shape::Circle(value)
    }
}

impl From<Arc> for Shape {
    fn from(value: Arc) -> Shape {
        Shape::Arc(value)
    }
}

impl From<Text> for Shape {
    fn from(value: Text) -> Shape {
        Shape::Text(value)
    }
}

impl Text {
    /// The box the text covers, estimated: no font is known here, so a character is taken as 0.62 em wide
    /// (about a bold sans's average), the line from 0.2 em below the baseline to 0.8 em above it, and
    /// `height` as the em. Turned by `rotation` about the anchor; a turn that is not a multiple of a
    /// quarter gets the box of the circle the corners lie on.
    pub fn bounds(&self) -> (Point2, Point2) {
        let em = self.height.0.saturating_abs();
        let chars = i64::try_from(self.text.chars().count()).unwrap_or(i64::MAX);
        let width = em.saturating_mul(chars).saturating_mul(62) / 100;
        let (mut x0, mut x1) = match self.h_align {
            HAlign::Left => (0, width),
            HAlign::Center => (-(width / 2) - width % 2, width / 2 + width % 2),
            HAlign::Right => (-width, 0),
        };
        if self.mirrored {
            (x0, x1) = (-x1, -x0);
        }
        let (y0, y1) = match self.v_align {
            VAlign::Top => (-em, 0),
            VAlign::Middle => (-(em / 2) - em % 2, em / 2 + em % 2),
            VAlign::Baseline => (-(em / 5) - 1, em - em / 5),
            VAlign::Bottom => (0, em),
        };
        let a = self.anchor;
        let at = |x: i64, y: i64| Point2::new(Nm(a.x.0.saturating_add(x)), Nm(a.y.0.saturating_add(y)));
        let turn = self.rotation.0.rem_euclid(Angle::FULL_TURN.0);
        if turn % Angle::RIGHT.0 != 0 {
            let r = [x0.abs(), x1.abs()]
                .into_iter()
                .max()
                .unwrap_or(0)
                .saturating_add([y0.abs(), y1.abs()].into_iter().max().unwrap_or(0));
            return (at(-r, -r), at(r, r));
        }
        // Counterclockwise quarter turns: (x, y) -> (-y, x).
        let ((x0, x1), (y0, y1)) = match turn / Angle::RIGHT.0 {
            1 => ((-y1, -y0), (x0, x1)),
            2 => ((-x1, -x0), (-y1, -y0)),
            3 => ((y0, y1), (-x1, -x0)),
            _ => ((x0, x1), (y0, y1)),
        };
        (at(x0, y0), at(x1, y1))
    }
}
