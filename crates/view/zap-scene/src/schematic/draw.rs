//! Scene primitives in sheet coordinates (integer nanometers, y up) and the decorations shared by symbols
//! and nets: rounded outlines, traces with rounded corners, net labels and rail symbols.
//!
//! The look: strokes end flat (butt caps), so a trace meets a pin or another trace with a clean edge;
//! where a trace or an outline turns it turns on a small arc, never on a sharp corner. Text reads along the
//! direction it leaves a pin in: horizontal for left and right, vertical for top and bottom.

use std::collections::BTreeMap;

use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::schematic::{
    AxisRun, Metrics, Xf, Xy, add, chord, cos_pi, half_cell, label_extent, length, normalized, point,
    rounded_outline, scale, sorted_arms, text_width, trimmed, turn_points, unit,
};
use zap_model::schematic::LabelKind;

use crate::schematic::style;
use crate::{
    Cap, Circle, Fill, HAlign, Item, LayerId, PickId, Polygon, Polyline, Shape, Source, SourceId, Style,
    Text, VAlign,
};

mod items;
mod label;
mod painter;
mod trace;
mod twist;

pub(super) use items::{
    area, dot, filled, line, outline, polyline, ring, rotated_text, rounded_box, text, text_away,
};
pub(super) use label::label;
pub(super) use painter::{Painter, backdrop, glow_of};
pub(super) use trace::{Cut, Nest, crossings, cut_segments, lay_over, nest, traces};
pub(super) use twist::{Twist, twist};
