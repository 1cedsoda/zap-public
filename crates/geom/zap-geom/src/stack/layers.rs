//! A stackup with the materials of its sheets and the order it is pressed in.

use crate::layers::{CopperUse, CopperWeight, LayerKind, PhysicalLayer, Side, Stackup};
use zap_base::num::Nm;

use super::{Lamination, Material, Span, library};

/// What a dielectric layer is in the press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SheetKind {
    /// Cured, copper on both faces. The only sheet that is solid before a press.
    Core,
    /// A core of polyimide that stays flexible.
    FlexCore,
    Prepreg,
    /// The dielectric of a build-up layer, thin enough for a laser.
    BuildUp,
    /// The adhesive sheet between flexible cores.
    Bondply,
    /// The polyimide cover of an outer flexible layer.
    Coverlay,
    /// Solder mask.
    Mask,
}

impl SheetKind {
    pub fn is_core(self) -> bool {
        matches!(self, SheetKind::Core | SheetKind::FlexCore)
    }
}

/// What a dielectric or covering layer of a stackup is made of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sheet {
    /// The index in the [`Stackup`].
    pub layer: usize,
    pub kind: SheetKind,
    pub material: Material,
    /// Of the thickness, plus or minus, in thousandths; `None` where nobody states it.
    pub tolerance_permille: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StackKind {
    Rigid,
    Flex,
}

/// See the module documentation. The layers themselves are those of the [`Stackup`], so what draws, exports
/// and binds a board takes [`LayerStack::stackup`] as it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayerStack {
    pub kind: StackKind,
    pub lamination: Lamination,
    stackup: Stackup,
    sheets: Vec<Sheet>,
}

impl LayerStack {
    /// A stackup of which only names and thicknesses are known: a dielectric whose material is a prepreg by
    /// name (`Pp...`) is one, every other a core; everything goes into one press.
    pub fn of(stackup: Stackup) -> LayerStack {
        let sheets = stackup
            .layers()
            .iter()
            .enumerate()
            .filter_map(|(layer, l)| {
                let kind = match l.kind {
                    LayerKind::Dielectric if l.material.starts_with("Pp") => SheetKind::Prepreg,
                    LayerKind::Dielectric => SheetKind::Core,
                    LayerKind::Mask => SheetKind::Mask,
                    _ => return None,
                };
                Some(Sheet {
                    layer,
                    kind,
                    material: library::material(&l.material)
                        .unwrap_or_else(|| Material::new(l.material.clone(), Vec::new(), None)),
                    tolerance_permille: None,
                })
            })
            .collect();
        let copper = stackup.copper_count();
        let mut out = LayerStack {
            kind: StackKind::Rigid,
            lamination: Lamination::default(),
            stackup,
            sheets,
        };
        out.lamination = out.without_idle_presses(Lamination::single(copper));
        out
    }

    pub fn stackup(&self) -> &Stackup {
        &self.stackup
    }

    pub fn name(&self) -> &str {
        &self.stackup.name
    }

    /// Top to bottom.
    pub fn sheets(&self) -> &[Sheet] {
        &self.sheets
    }

    /// The sheet of a stackup layer.
    pub fn sheet(&self, layer: usize) -> Option<&Sheet> {
        self.sheets.iter().find(|s| s.layer == layer)
    }

    pub fn copper_count(&self) -> usize {
        self.stackup.copper_count()
    }

    /// The name of the copper layer at a position (`L1`).
    pub fn copper_name(&self, position: usize) -> String {
        self.stackup
            .copper()
            .get(position)
            .and_then(|i| self.stackup.layer(*i))
            .map_or_else(|| format!("copper layer {}", position + 1), |l| l.name.clone())
    }

    /// `L1-L2`.
    pub fn span_name(&self, span: Span) -> String {
        format!("{}-{}", self.copper_name(span.top), self.copper_name(span.bottom))
    }

    /// The span as layer indices of the [`Stackup`].
    pub fn stackup_span(&self, span: Span) -> Option<(usize, usize)> {
        let copper = self.stackup.copper();
        Some((*copper.get(span.top)?, *copper.get(span.bottom)?))
    }

    /// The sheets between the copper at `position` and the next one.
    pub fn gap(&self, position: usize) -> Vec<&Sheet> {
        let Some((a, b)) = self.stackup_span(Span::new(position, position + 1)) else {
            return Vec::new();
        };
        self.sheets
            .iter()
            .filter(|s| a < s.layer && s.layer < b)
            .collect()
    }

    /// The positions whose gap to the next copper is one core. A core between other sheets has lost its
    /// copper and is only a spacer.
    pub(super) fn cores(&self) -> Vec<usize> {
        (0..self.copper_count().saturating_sub(1))
            .filter(|i| matches!(self.gap(*i).as_slice(), [s] if s.kind.is_core()))
            .collect()
    }

    /// The dielectric between the ends of a span.
    pub fn dielectric(&self, span: Span) -> Nm {
        self.stackup_span(span)
            .map_or(Nm::ZERO, |(a, b)| self.stackup.dielectric_between(a, b))
    }

    /// The depth of a plated hole: the copper and dielectric from the top of the span's upper layer to the
    /// bottom of its lower one.
    pub fn depth(&self, span: Span) -> Nm {
        let Some((a, b)) = self.stackup_span(span) else {
            return Nm::ZERO;
        };
        Nm(self
            .stackup
            .layers()
            .get(a..=b)
            .unwrap_or_default()
            .iter()
            .fold(0, |sum, l| l.thickness.0.saturating_add(sum)))
    }

    /// The finished thickness without the silkscreen, which bends and presses do not see.
    pub fn body_thickness(&self) -> Nm {
        Nm(self
            .stackup
            .layers()
            .iter()
            .filter(|l| !matches!(l.kind, LayerKind::Paste | LayerKind::Silk))
            .fold(0, |sum, l| l.thickness.0.saturating_add(sum)))
    }

    /// Drops the presses that make a piece that is already a core (the middle of a board built around one).
    fn without_idle_presses(&self, mut lamination: Lamination) -> Lamination {
        let cores = self.cores();
        lamination
            .presses
            .retain(|p| p.bottom != p.top + 1 || !cores.contains(&p.top));
        lamination
    }
}

/// Builds a [`LayerStack`] from the top down. Copper is named `L1`, `L2`, ..., dielectrics `d1`, `d2`, ....
#[derive(Clone, Debug)]
pub struct StackBuilder {
    kind: StackKind,
    stackup: Stackup,
    sheets: Vec<Sheet>,
    dielectrics: usize,
}

impl StackBuilder {
    pub fn new(name: impl Into<String>, kind: StackKind) -> StackBuilder {
        StackBuilder {
            kind,
            stackup: Stackup::new(name),
            sheets: Vec::new(),
            dielectrics: 0,
        }
    }

    /// Paste, silk and a cover (mask or coverlay) on the side that is being built: the top before the first
    /// copper, else the bottom.
    #[must_use]
    pub fn cover(mut self, kind: SheetKind, material: Material, thickness: Nm) -> StackBuilder {
        let side = if self.stackup.copper_count() == 0 {
            Side::Top
        } else {
            Side::Bottom
        };
        let name = format!("mask_{}", side.name());
        let layer = PhysicalLayer::new(name.clone(), LayerKind::Mask, material.name.clone(), thickness);
        self.stackup.push_outer(side, layer);
        if let Some(layer) = self.stackup.index_of(&name) {
            self.sheets.push(Sheet {
                layer,
                kind,
                material,
                tolerance_permille: None,
            });
        }
        self
    }

    #[must_use]
    pub fn copper(mut self, weight: CopperWeight, copper_use: CopperUse, thickness: Nm) -> StackBuilder {
        let name = format!("L{}", self.stackup.copper_count() + 1);
        self.stackup
            .push(PhysicalLayer::copper(name, weight, copper_use, thickness));
        self
    }

    #[must_use]
    pub fn sheet(mut self, kind: SheetKind, material: Material, thickness: Nm) -> StackBuilder {
        self.dielectrics += 1;
        let name = format!("d{}", self.dielectrics);
        self.sheets.push(Sheet {
            layer: self.stackup.layers().len(),
            kind,
            material: material.clone(),
            tolerance_permille: None,
        });
        self.stackup
            .push(PhysicalLayer::dielectric(name, material.name, thickness));
        self
    }

    /// The thickness tolerance of the sheet added last.
    #[must_use]
    pub fn tolerance(mut self, permille: u16) -> StackBuilder {
        if let Some(sheet) = self.sheets.last_mut() {
            sheet.tolerance_permille = Some(permille);
        }
        self
    }

    /// Everything in one press.
    pub fn pressed_once(self) -> LayerStack {
        self.sequential(0)
    }

    /// `build_up` layers per side added one by one.
    pub fn sequential(self, build_up: usize) -> LayerStack {
        let lamination = Lamination::sequential(self.stackup.copper_count(), build_up);
        let mut out = self.laminated(Lamination::default());
        out.lamination = out.without_idle_presses(lamination);
        out
    }

    /// With the presses as given; [`LayerStack::lamination_faults`] says whether they work.
    pub fn laminated(self, lamination: Lamination) -> LayerStack {
        LayerStack {
            kind: self.kind,
            lamination,
            stackup: self.stackup,
            sheets: self.sheets,
        }
    }
}
