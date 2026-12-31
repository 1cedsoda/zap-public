//! The currents of the board as the currents panel tells them, and drawn over the copper: what is lost on the way from
//! the source, or how dense the current is.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::SharedString;
use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_protocol::current::{ConductorInfo, CopperKind, CurrentPiece, LoadInfo, NetCurrentInfo};
use zap_scene::{Cap, Fill, Item, Layer, LayerId, LayerRole, Polygon, Polyline, Scene, Shape, Style};

use super::overlay;

/// From little to much, told apart without telling red from green (viridis).
pub const RAMP: [Rgba; 5] = [
    Rgba::opaque(68, 1, 84),
    Rgba::opaque(59, 82, 139),
    Rgba::opaque(33, 145, 140),
    Rgba::opaque(94, 201, 98),
    Rgba::opaque(253, 231, 37),
];
/// Of the pieces, how many in a hundred have a color of their own below the end of the ramp: a corner where the current
/// is far denser than anywhere else would leave all others one color.
const BELOW_END: usize = 98;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    Drop,
    Density,
}

impl Measure {
    fn of(self, piece: &CurrentPiece) -> i64 {
        match self {
            Measure::Drop => piece.drop_uv.max(0),
            Measure::Density => piece.density.max(0),
        }
    }

    pub fn title(self) -> SharedString {
        match self {
            Measure::Drop => t!("current-drop"),
            Measure::Density => t!("current-density"),
        }
    }

    /// A value of the measure with its unit.
    pub fn text(self, value: i64) -> SharedString {
        match self {
            Measure::Drop => volts(value),
            Measure::Density => density(value),
        }
    }
}

/// What is drawn over the copper.
#[derive(Clone, Debug, PartialEq)]
pub struct CurrentMap {
    pub measure: Measure,
    pub pieces: Rc<Vec<CurrentPiece>>,
    /// The value at the end of the ramp.
    pub end: i64,
    /// Some pieces have more than that.
    pub is_cut: bool,
}

impl CurrentMap {
    pub fn new(measure: Measure, pieces: Rc<Vec<CurrentPiece>>) -> CurrentMap {
        let mut nets: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
        for piece in pieces.iter() {
            nets.entry(&piece.net).or_default().push(measure.of(piece));
        }
        let last = nets.values().flatten().copied().max().unwrap_or(0);
        let below = |mut values: Vec<i64>| {
            values.sort_unstable();
            let at = (values.len() * BELOW_END).div_ceil(100).saturating_sub(1);
            values.get(at).copied()
        };
        let end = match measure {
            // A potential has no corners where it is far higher than beside them.
            Measure::Drop => last,
            // Of each net for itself: the thousands of cells of a plane would hide the tracks.
            Measure::Density => nets.into_values().filter_map(below).max().unwrap_or(0),
        };
        // A net that is almost all without current shows where there is some.
        let end = if end == 0 { last } else { end };
        CurrentMap {
            measure,
            pieces,
            end: end.max(1),
            is_cut: end < last,
        }
    }

    /// The color of a value.
    pub fn color(&self, value: i64) -> Rgba {
        let at = (value as f64 / self.end as f64).clamp(0.0, 1.0) * (RAMP.len() - 1) as f64;
        let low = (at as usize).min(RAMP.len() - 2);
        let part = at - low as f64;
        let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * part).round() as u8;
        let (a, b) = (RAMP[low], RAMP[low + 1]);
        Rgba::opaque(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b))
    }

    /// The values under the ramp: none, half and all of it.
    pub fn marks(&self) -> [SharedString; 3] {
        let end = self.measure.text(self.end);
        let end = if self.is_cut {
            format!("≥ {end}").into()
        } else {
            end
        };
        [self.measure.text(0), self.measure.text(self.end / 2), end]
    }

    /// Draws it over `scene`, on the copper layers it shows, the upper ones last.
    pub fn show(&self, scene: &mut Scene) {
        let mut items = Vec::new();
        // Right above the copper, so that the outlines and names of the parts stay in sight.
        let mut z = 0;
        for (_, layer) in scene.draw_order() {
            if layer.visible && layer.role == LayerRole::Copper {
                z = layer.z;
                let own = self.pieces.iter().filter(|p| p.layer == layer.name);
                items.extend(own.map(|p| self.item(p)));
            }
        }
        if items.is_empty() {
            return;
        }
        let highest = scene.layers.values().map(|l| l.elevation.0).max().unwrap_or(0);
        let elevation = Nm(highest.saturating_add(20_000));
        let id = scene.layers.keys().map(|id| id.0).max().unwrap_or(0);
        // Untranslated: the layer panel lists no overlay.
        let mut layer = Layer::new("currents", LayerRole::Drawing, RAMP[0], z);
        layer.elevation = elevation;
        layer.items = items.into();
        scene.layers.insert(LayerId(id.saturating_add(1)), layer);
    }

    fn item(&self, piece: &CurrentPiece) -> Item {
        let point = |[x, y]: [i64; 2]| Point2::new(Nm(x), Nm(y));
        let (a, b) = (point(piece.a_nm), point(piece.b_nm));
        let shape: Shape = match piece.width_nm {
            Some(width) => Polyline {
                points: vec![a, b],
                width: Nm(width),
                cap: Cap::Round,
                closed: false,
            }
            .into(),
            None => Polygon {
                outer: vec![a, Point2::new(b.x, a.y), b, Point2::new(a.x, b.y)].into(),
                holes: Vec::new(),
            }
            .into(),
        };
        Item::new(shape).with_style(Style {
            color: Some(overlay::with_alpha(self.color(self.measure.of(piece)), 235)),
            fill: Fill::Solid,
            ..Style::default()
        })
    }
}

/// Three digits that count, without zeros behind them.
fn digits(value: f64) -> String {
    let places = match value.abs() {
        v if v >= 100.0 => 0,
        v if v >= 10.0 => 1,
        _ => 2,
    };
    let text = format!("{value:.places$}");
    match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => text,
    }
}

/// Microamperes as people say them: `5 A`, `800 mA`.
pub fn amperes(ua: i64) -> SharedString {
    scaled(ua, "A")
}

/// Microvolts: `36.9 mV`.
pub fn volts(uv: i64) -> SharedString {
    scaled(uv, "V")
}

fn scaled(micro: i64, unit: &str) -> SharedString {
    let value = micro as f64;
    match micro.unsigned_abs() {
        0 => format!("0 {unit}"),
        1..1_000 => format!("{} µ{unit}", digits(value)),
        1_000..1_000_000 => format!("{} m{unit}", digits(value / 1e3)),
        _ => format!("{} {unit}", digits(value / 1e6)),
    }
    .into()
}

/// Milliamperes per square millimetre: `71.4 A/mm²`.
pub fn density(of: i64) -> SharedString {
    format!("{} A/mm²", digits(of as f64 / 1e3)).into()
}

/// Millikelvin: `16.8 K`.
pub fn kelvin(mk: i64) -> SharedString {
    format!("{} K", digits(mk as f64 / 1e3)).into()
}

/// The load that loses most, one without copper first.
pub fn worst(net: &NetCurrentInfo) -> Option<&LoadInfo> {
    net.loads.first()
}

/// `Track on L1, 0.5 mm: 600 mA, 34.3 A/mm², 1.9 K`.
pub fn conductor(c: &ConductorInfo) -> SharedString {
    let width = digits(c.width_nm as f64 / 1e6);
    let layer = c.layer.clone().unwrap_or_default();
    let what = match c.kind {
        CopperKind::Track => t!("current-track", layer = layer, width = width),
        CopperKind::Neck => t!("current-neck", layer = layer, width = width),
        CopperKind::Via => t!("current-via", width = width),
    };
    let (amperes, density, rise) = (amperes(c.current_ua), density(c.density), kelvin(c.rise_mk));
    format!("{what}: {amperes}, {density}, {rise}").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(drop_uv: i64, density: i64) -> CurrentPiece {
        CurrentPiece {
            layer: "L1".to_owned(),
            b_nm: [1_000_000, 0],
            width_nm: Some(200_000),
            drop_uv,
            density,
            ..CurrentPiece::default()
        }
    }

    #[test]
    fn amounts_have_three_digits_and_a_unit() {
        assert_eq!(amperes(5_000_000), "5 A");
        assert_eq!(amperes(800_000), "800 mA");
        assert_eq!(volts(36_943), "36.9 mV");
        assert_eq!(volts(40), "40 µV");
        assert_eq!(volts(0), "0 V");
        assert_eq!(density(71_429), "71.4 A/mm²");
        assert_eq!(kelvin(16_800), "16.8 K");
    }

    #[test]
    fn a_hot_corner_does_not_take_the_colors_from_the_rest() {
        let mut pieces: Vec<CurrentPiece> = (1..=100).map(|i| piece(i, 10)).collect();
        pieces.push(piece(50, 1_000_000));
        let map = CurrentMap::new(Measure::Density, Rc::new(pieces));
        assert_eq!((map.end, map.is_cut), (10, true));
        assert_eq!(map.marks()[2], "≥ 0.01 A/mm²");
        assert_eq!(map.color(0), RAMP[0]);
        assert_eq!(map.color(1_000_000), RAMP[4]);
    }

    #[test]
    fn only_the_copper_that_is_shown_is_drawn_over() {
        let mut scene = Scene::new(Rgba::WHITE);
        let mut copper = Layer::new("L1", LayerRole::Copper, Rgba::WHITE, 1);
        let map = CurrentMap::new(Measure::Drop, Rc::new(vec![piece(1, 1), piece(5, 1)]));
        scene.layers.insert(LayerId(1), copper.clone());
        map.show(&mut scene);
        assert_eq!(scene.layers.len(), 2);
        copper.visible = false;
        scene.layers.clear();
        scene.layers.insert(LayerId(1), copper);
        map.show(&mut scene);
        assert_eq!(scene.layers.len(), 1);
    }
}
