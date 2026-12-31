//! Stackups: the ordered physical layers of a board (`docs/07-layout.typ`, "The stackup defines what
//! exists").

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::Nm;

use crate::layers::{Side, codes};

/// What a physical layer is made of and for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayerKind {
    Copper,
    /// Core or prepreg.
    Dielectric,
    Mask,
    Silk,
    /// Solder paste: printed through a stencil, not part of the finished board's thickness.
    Paste,
}

impl LayerKind {
    pub fn name(self) -> &'static str {
        match self {
            LayerKind::Copper => "copper",
            LayerKind::Dielectric => "dielectric",
            LayerKind::Mask => "mask",
            LayerKind::Silk => "silk",
            LayerKind::Paste => "paste",
        }
    }
}

/// What a copper layer carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CopperUse {
    Signal,
    Plane,
    Mixed,
}

impl CopperUse {
    pub fn name(self) -> &'static str {
        match self {
            CopperUse::Signal => "Signal",
            CopperUse::Plane => "Plane",
            CopperUse::Mixed => "Mixed",
        }
    }
}

/// Copper weight in thousandths of an ounce per square foot, so `0.5oz` and `1oz` are exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CopperWeight(pub u32);

impl CopperWeight {
    pub const HALF_OZ: CopperWeight = CopperWeight(500);
    pub const ONE_OZ: CopperWeight = CopperWeight(1000);
    pub const TWO_OZ: CopperWeight = CopperWeight(2000);
}

/// One physical layer of a stackup.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PhysicalLayer {
    /// Unique within the stackup (`L1`, `core`, `mask_top`).
    pub name: String,
    pub kind: LayerKind,
    /// `Fr4`, `Pp2116`, `Copper`, `Green`, ...; free text until materials are a library.
    pub material: String,
    pub thickness: Nm,
    /// Copper layers only.
    pub copper_weight: Option<CopperWeight>,
    /// Copper layers only.
    pub copper_use: Option<CopperUse>,
}

impl PhysicalLayer {
    pub fn new(name: impl Into<String>, kind: LayerKind, material: impl Into<String>, thickness: Nm) -> Self {
        PhysicalLayer {
            name: name.into(),
            kind,
            material: material.into(),
            thickness,
            copper_weight: None,
            copper_use: None,
        }
    }

    pub fn copper(
        name: impl Into<String>,
        weight: CopperWeight,
        copper_use: CopperUse,
        thickness: Nm,
    ) -> Self {
        PhysicalLayer {
            copper_weight: Some(weight),
            copper_use: Some(copper_use),
            ..PhysicalLayer::new(name, LayerKind::Copper, "Copper", thickness)
        }
    }

    pub fn dielectric(name: impl Into<String>, material: impl Into<String>, thickness: Nm) -> Self {
        PhysicalLayer::new(name, LayerKind::Dielectric, material, thickness)
    }
}

/// A board's physical layers, top to bottom, plus the custom roles it provides layers for (`Carbon`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Stackup {
    pub name: String,
    layers: Vec<PhysicalLayer>,
    custom: BTreeSet<String>,
}

const UM: i64 = 1_000;

impl Stackup {
    pub fn new(name: impl Into<String>) -> Stackup {
        Stackup {
            name: name.into(),
            ..Stackup::default()
        }
    }

    /// Appends a layer below the ones already there.
    pub fn with_layer(mut self, layer: PhysicalLayer) -> Stackup {
        self.layers.push(layer);
        self
    }

    pub fn push(&mut self, layer: PhysicalLayer) {
        self.layers.push(layer);
    }

    /// Appends paste, silk and `cover` (solder mask or coverlay) of one side, in physical order from the
    /// outside in (reversed on the bottom). The top side goes before the copper, the bottom side after it.
    pub fn push_outer(&mut self, side: Side, cover: PhysicalLayer) {
        let suffix = side.name();
        let mut layers = vec![
            PhysicalLayer::new(
                format!("paste_{suffix}"),
                LayerKind::Paste,
                "Sac305",
                Nm(120 * UM),
            ),
            PhysicalLayer::new(format!("silk_{suffix}"), LayerKind::Silk, "White", Nm(10 * UM)),
            cover,
        ];
        if side == Side::Bottom {
            layers.reverse();
        }
        self.layers.extend(layers);
    }

    /// Declares that the board has a layer for the custom role `name` (`Carbon` print, `Stiffener`).
    pub fn with_custom_role(mut self, name: impl Into<String>) -> Stackup {
        self.custom.insert(name.into());
        self
    }

    pub fn layers(&self) -> &[PhysicalLayer] {
        &self.layers
    }

    pub fn layer(&self, index: usize) -> Option<&PhysicalLayer> {
        self.layers.get(index)
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.layers.iter().position(|l| l.name == name)
    }

    pub fn custom_roles(&self) -> &BTreeSet<String> {
        &self.custom
    }

    /// Indices of the layers of `kind`, top to bottom.
    pub fn of_kind(&self, kind: LayerKind) -> Vec<usize> {
        (0..self.layers.len())
            .filter(|i| self.layers[*i].kind == kind)
            .collect()
    }

    /// Indices of the copper layers, top to bottom.
    pub fn copper(&self) -> Vec<usize> {
        self.of_kind(LayerKind::Copper)
    }

    pub fn copper_count(&self) -> usize {
        self.copper().len()
    }

    /// The position of a copper layer among the copper layers, counted from the top (0-based).
    pub fn copper_position(&self, index: usize) -> Option<usize> {
        self.copper().iter().position(|i| *i == index)
    }

    /// Which side a non-copper layer belongs to: above the first copper layer is the top, below the last
    /// one the bottom. `None` for copper, dielectrics and anything between copper layers.
    pub fn side_of(&self, index: usize) -> Option<Side> {
        let layer = self.layers.get(index)?;
        if matches!(layer.kind, LayerKind::Copper | LayerKind::Dielectric) {
            return None;
        }
        let copper = self.copper();
        match (copper.first(), copper.last()) {
            (Some(first), _) if index < *first => Some(Side::Top),
            (_, Some(last)) if index > *last => Some(Side::Bottom),
            (None, None) => Some(if index < self.layers.len() / 2 {
                Side::Top
            } else {
                Side::Bottom
            }),
            _ => None,
        }
    }

    /// The outer copper layer on `side`, or the layer of another kind on that side; for paste, silk and mask
    /// the one closest to the copper if there are several.
    pub fn outer(&self, kind: LayerKind, side: Side) -> Option<usize> {
        if kind == LayerKind::Copper {
            let copper = self.copper();
            return match side {
                Side::Top => copper.first().copied(),
                Side::Bottom => copper.last().copied(),
            };
        }
        let mut on_side = self
            .of_kind(kind)
            .into_iter()
            .filter(|i| self.side_of(*i) == Some(side));
        match side {
            Side::Top => on_side.next_back(),
            Side::Bottom => on_side.next(),
        }
    }

    /// The finished board's thickness: every layer except paste.
    pub fn thickness(&self) -> Nm {
        Nm(self
            .layers
            .iter()
            .filter(|l| l.kind != LayerKind::Paste)
            .map(|l| l.thickness.0)
            .fold(0i64, i64::saturating_add))
    }

    /// The height of a layer's middle above the bottom face of the board, for 3D. Paste sits on the face of
    /// its side (it is not part of the board's thickness).
    pub fn elevation(&self, index: usize) -> Option<Nm> {
        let layer = self.layers.get(index)?;
        if layer.kind == LayerKind::Paste {
            return Some(match self.side_of(index) {
                Some(Side::Bottom) => Nm::ZERO,
                _ => self.thickness(),
            });
        }
        let below = self.layers[index + 1..]
            .iter()
            .filter(|l| l.kind != LayerKind::Paste)
            .map(|l| l.thickness.0)
            .fold(0i64, i64::saturating_add);
        Some(Nm(below.saturating_add(layer.thickness.0 / 2)))
    }

    /// The dielectric between two layers: the summed thickness of the dielectric layers strictly between.
    pub fn dielectric_between(&self, a: usize, b: usize) -> Nm {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        Nm(self
            .layers
            .iter()
            .enumerate()
            .filter(|(i, l)| *i > lo && *i < hi && l.kind == LayerKind::Dielectric)
            .map(|(_, l)| l.thickness.0)
            .fold(0i64, i64::saturating_add))
    }

    /// Whether `a` and `b` are distinct layers of the same kind with no layer of that kind between them
    /// (the next copper layer, for copper).
    pub fn adjacent(&self, a: usize, b: usize) -> bool {
        let (Some(la), Some(lb)) = (self.layers.get(a), self.layers.get(b)) else {
            return false;
        };
        if a == b || la.kind != lb.kind {
            return false;
        }
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        !self.layers[lo + 1..hi].iter().any(|l| l.kind == la.kind)
    }

    /// Findings about the stackup itself: duplicate layer names, negative thicknesses.
    pub fn check(&self) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        for (i, layer) in self.layers.iter().enumerate() {
            if let Some(first) = seen.insert(&layer.name, i) {
                out.push(Diagnostic::error(
                    codes::DUPLICATE_LAYER,
                    Span::DETACHED,
                    format!(
                        "stackup `{}` has two layers named `{}` (positions {} and {})",
                        self.name, layer.name, first, i
                    ),
                ));
            }
            if layer.thickness.0 < 0 {
                out.push(Diagnostic::error(
                    codes::INVALID_THICKNESS,
                    Span::DETACHED,
                    format!(
                        "layer `{}` of stackup `{}` has a negative thickness",
                        layer.name, self.name
                    ),
                ));
            }
        }
        out
    }

    /// A 1.6 mm two-layer FR4 board: 1 oz copper on both sides, green mask, white silk.
    pub fn two_layer_fr4() -> Stackup {
        let outer = Nm(35 * UM);
        let mut s = Stackup::new("TwoLayerFr4");
        s.push_outer(Side::Top, solder_mask(Side::Top));
        s.push(PhysicalLayer::copper(
            "L1",
            CopperWeight::ONE_OZ,
            CopperUse::Signal,
            outer,
        ));
        s.push(PhysicalLayer::dielectric("core", "Fr4", Nm(1_470 * UM)));
        s.push(PhysicalLayer::copper(
            "L2",
            CopperWeight::ONE_OZ,
            CopperUse::Signal,
            outer,
        ));
        s.push_outer(Side::Bottom, solder_mask(Side::Bottom));
        s
    }

    /// The four-layer board of `docs/07-layout.typ`: signal, plane, plane, signal around a 1.2 mm FR4 core
    /// with 0.12 mm 2116 prepreg, about 1.6 mm in total.
    pub fn four_layer_fr4() -> Stackup {
        let outer = Nm(35 * UM);
        let inner = Nm(17_500);
        let mut s = Stackup::new("FourLayerFr4");
        s.push_outer(Side::Top, solder_mask(Side::Top));
        s.push(PhysicalLayer::copper(
            "L1",
            CopperWeight::ONE_OZ,
            CopperUse::Signal,
            outer,
        ));
        s.push(PhysicalLayer::dielectric("d1", "Pp2116", Nm(120 * UM)));
        s.push(PhysicalLayer::copper(
            "L2",
            CopperWeight::HALF_OZ,
            CopperUse::Plane,
            inner,
        ));
        s.push(PhysicalLayer::dielectric("core", "Fr4", Nm(1_200 * UM)));
        s.push(PhysicalLayer::copper(
            "L3",
            CopperWeight::HALF_OZ,
            CopperUse::Plane,
            inner,
        ));
        s.push(PhysicalLayer::dielectric("d2", "Pp2116", Nm(120 * UM)));
        s.push(PhysicalLayer::copper(
            "L4",
            CopperWeight::ONE_OZ,
            CopperUse::Signal,
            outer,
        ));
        s.push_outer(Side::Bottom, solder_mask(Side::Bottom));
        s
    }
}

/// The green solder mask of one side.
fn solder_mask(side: Side) -> PhysicalLayer {
    PhysicalLayer::new(
        format!("mask_{}", side.name()),
        LayerKind::Mask,
        "Green",
        Nm(20 * UM),
    )
}

#[cfg(test)]
mod tests;
