//! Gerber X2 (RS-274X with attributes, Gerber Layer Format 2023.08) for one [`FabLayer`].
//!
//! Coordinates are `%FSLAX46Y46*%` in millimeters, so an integer coordinate is exactly a nanometer count
//! and nothing is rounded. Apertures carry `.AperFunction`; pads carry `.N` (net), `.P` (component, pad,
//! pin) and `.C` (component) object attributes. Objects are written in three passes: regions by
//! decreasing area, each followed by its holes in clear polarity (a later, smaller region inside a hole is
//! drawn after the hole is cleared, so islands survive), then strokes, then flashes, which no clear
//! polarity can reach.

use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};

use crate::gerber::Software;
use crate::gerber::aperture::{Aperture, MACROS};
use crate::gerber::fmt::{comment, gerber_field};
use crate::gerber::model::{AperFunction, FabLayer, Object, ObjectAttrs, PadShape};

#[cfg(test)]
mod tests;

/// The Gerber file of `layer`. Objects whose aperture overflows are skipped (the collector reports
/// geometry out of range before it gets here).
pub fn write(layer: &FabLayer, software: &Software) -> String {
    let mut w = Writer::default();
    w.header(layer, software);
    w.apertures(layer);
    w.objects(layer);
    w.out.push_str("M02*\n");
    w.out
}

#[derive(Default)]
struct Writer {
    out: String,
    dcodes: BTreeMap<(Aperture, Option<AperFunction>), u32>,
    attrs: ObjectAttrs,
}

fn key(object: &Object) -> Option<(Aperture, Option<AperFunction>)> {
    match object {
        Object::Flash(f) => Some((Aperture::of(f.shape, f.rotation)?, f.function)),
        Object::Stroke(s) => Some((Aperture::Circle(s.width), s.function)),
        Object::Region(_) => None,
    }
}

fn coord(p: Point2) -> String {
    format!("X{}Y{}", p.x.0, p.y.0)
}

/// Twice the area of a ring, for ordering only.
fn area2(points: &[Point2]) -> u128 {
    let n = points.len();
    let mut sum: i128 = 0;
    for i in 0..n {
        let (a, b) = (points[i], points[(i + 1) % n]);
        sum += i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0);
    }
    sum.unsigned_abs()
}

impl Writer {
    fn line(&mut self, text: &str) {
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn header(&mut self, layer: &FabLayer, software: &Software) {
        self.line(&format!(
            "%TF.GenerationSoftware,{},{},{}*%",
            gerber_field(&software.vendor),
            gerber_field(&software.application),
            gerber_field(&software.version)
        ));
        self.line("%TF.SameCoordinates,Original*%");
        self.line(&format!("%TF.FileFunction,{}*%", layer.function.file_function()));
        self.line(&format!("%TF.FilePolarity,{}*%", layer.function.polarity()));
        self.line("%TF.Part,Single*%");
        self.line("%FSLAX46Y46*%");
        self.line(&format!("G04 Layer {}*", comment(&layer.name)));
        self.line("%MOMM*%");
        self.line("%LPD*%");
        self.line("G01*");
    }

    fn apertures(&mut self, layer: &FabLayer) {
        let keys: Vec<(Aperture, Option<AperFunction>)> = layer.objects.iter().filter_map(key).collect();
        // D-codes in first-use order, so a layer reads top to bottom like its objects.
        let mut next = 10;
        let mut order = Vec::new();
        for k in keys {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.dcodes.entry(k) {
                slot.insert(next);
                order.push((k, next));
                next += 1;
            }
        }
        for (name, body) in MACROS {
            if order.iter().any(|((a, _), _)| a.macro_name() == Some(name)) {
                self.line(&format!("%AM{name}*\n{body}%"));
            }
        }
        if order.is_empty() {
            return;
        }
        self.line("G04 Aperture list*");
        let mut function = None;
        for ((aperture, f), code) in order {
            if f != function {
                match f {
                    Some(f) => self.line(&format!("%TA.AperFunction,{}*%", f.attribute())),
                    None => self.line("%TD.AperFunction*%"),
                }
                function = f;
            }
            self.line(&format!("%ADD{code}{}*%", aperture.definition()));
        }
        if function.is_some() {
            self.line("%TD.AperFunction*%");
        }
    }

    /// Makes `attrs` the current object attributes.
    fn set_attrs(&mut self, attrs: &ObjectAttrs) {
        if *attrs == self.attrs {
            return;
        }
        // Named deletes: `%TD*%` would also drop the current `.AperFunction` that regions take.
        for (set, name) in [
            (self.attrs.component.is_some(), "C"),
            (self.attrs.pin.is_some(), "P"),
            (self.attrs.net.is_some(), "N"),
        ] {
            if set {
                self.line(&format!("%TD.{name}*%"));
            }
        }
        if let Some(c) = &attrs.component {
            self.line(&format!("%TO.C,{}*%", gerber_field(c)));
        }
        if let Some(p) = &attrs.pin {
            let mut text = format!("%TO.P,{},{}", gerber_field(&p.reference), gerber_field(&p.pad));
            if let Some(pin) = &p.pin {
                text.push(',');
                text.push_str(&gerber_field(pin));
            }
            text.push_str("*%");
            self.line(&text);
        }
        if let Some(net) = &attrs.net {
            let net = if net.is_empty() {
                "N/C".to_owned()
            } else {
                gerber_field(net)
            };
            self.line(&format!("%TO.N,{net}*%"));
        }
        self.attrs = attrs.clone();
    }

    fn select(&mut self, object: &Object, current: &mut Option<u32>) -> bool {
        let Some(code) = key(object).and_then(|k| self.dcodes.get(&k).copied()) else {
            return false;
        };
        if *current != Some(code) {
            self.line(&format!("D{code}*"));
            *current = Some(code);
        }
        true
    }

    fn objects(&mut self, layer: &FabLayer) {
        let mut regions: Vec<_> = layer
            .objects
            .iter()
            .filter_map(|o| match o {
                Object::Region(r) if r.outer.len() >= 3 => Some(r),
                _ => None,
            })
            .collect();
        // Stable: equal areas keep their input order.
        regions.sort_by_key(|r| std::cmp::Reverse(area2(&r.outer)));
        let mut function = None;
        for region in regions {
            if region.function != function {
                match region.function {
                    Some(f) => self.line(&format!("%TA.AperFunction,{}*%", f.attribute())),
                    None => self.line("%TD.AperFunction*%"),
                }
                function = region.function;
            }
            self.set_attrs(&region.attrs);
            self.contour(&region.outer);
            let holes: Vec<&Vec<Point2>> = region.holes.iter().filter(|h| h.len() >= 3).collect();
            if !holes.is_empty() {
                self.line("%LPC*%");
                for hole in holes {
                    self.contour(hole);
                }
                self.line("%LPD*%");
            }
        }
        if function.is_some() {
            self.line("%TD.AperFunction*%");
        }
        let mut current = None;
        for object in &layer.objects {
            let Object::Stroke(stroke) = object else { continue };
            let Some(first) = stroke.points.first() else {
                continue;
            };
            if !self.select(object, &mut current) {
                continue;
            }
            self.set_attrs(&stroke.attrs);
            if stroke.points.len() == 1 {
                self.line(&format!("{}D03*", coord(*first)));
                continue;
            }
            self.line(&format!("{}D02*", coord(*first)));
            for p in &stroke.points[1..] {
                self.line(&format!("{}D01*", coord(*p)));
            }
            if stroke.closed && stroke.points.len() > 2 {
                self.line(&format!("{}D01*", coord(*first)));
            }
        }
        for object in &layer.objects {
            let Object::Flash(flash) = object else { continue };
            if !self.select(object, &mut current) {
                continue;
            }
            self.set_attrs(&flash.attrs);
            self.line(&format!("{}D03*", coord(flash.at)));
        }
        self.set_attrs(&ObjectAttrs::default());
    }

    fn contour(&mut self, ring: &[Point2]) {
        let Some(first) = ring.first() else { return };
        self.line("G36*");
        self.line(&format!("{}D02*", coord(*first)));
        for p in &ring[1..] {
            self.line(&format!("{}D01*", coord(*p)));
        }
        self.line(&format!("{}D01*", coord(*first)));
        self.line("G37*");
    }
}

/// The shape of a pad grown by `expansion` per side (shrunk when negative), as [`zap_geom::footprint::Pad::outline`]
/// grows it: rectangles stay sharp, rounded corners grow with the shape. `None` when nothing is left.
pub fn grown(shape: PadShape, expansion: Nm) -> Option<PadShape> {
    let e = expansion.0;
    let grow = |v: Nm| Nm(v.0 + 2 * e);
    let positive = |w: Nm, h: Nm| w.0 > 0 && h.0 > 0;
    match shape {
        PadShape::Circle { diameter } => {
            let d = grow(diameter);
            (d.0 > 0).then_some(PadShape::Circle { diameter: d })
        }
        PadShape::Rect { w, h } => {
            let (w, h) = (grow(w), grow(h));
            positive(w, h).then_some(PadShape::Rect { w, h })
        }
        PadShape::Obround { w, h } => {
            let (w, h) = (grow(w), grow(h));
            positive(w, h).then_some(PadShape::Obround { w, h })
        }
        PadShape::RoundRect { w, h, r } => {
            let (w, h) = (grow(w), grow(h));
            positive(w, h).then(|| PadShape::RoundRect {
                w,
                h,
                r: Nm((r.0 + e).clamp(0, w.0.min(h.0) / 2)),
            })
        }
    }
}
