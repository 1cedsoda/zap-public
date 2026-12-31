//! How a via is made.

use crate::layers::Side;
use zap_base::num::Nm;

use super::Span;
pub use zap_model::{Fill, Tent, ViaKind};

/// Drills the plating out of the end of a through via that carries no signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Backdrill {
    /// The face the second drill enters.
    pub from: Side,
    /// The copper position nearest to that face that stays connected.
    pub to: usize,
    /// The longest barrel that may stay beyond `to`.
    pub stub: Nm,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ViaStyle {
    pub kind: ViaKind,
    pub span: Span,
    pub drill: Nm,
    /// The pad's diameter on the layers it joins.
    pub diameter: Nm,
    pub fill: Fill,
    pub tent: Tent,
    /// The via lies in a pad a part is soldered to.
    pub in_pad: bool,
    /// At most one per face.
    pub backdrill: Vec<Backdrill>,
}

impl ViaStyle {
    /// A via without fill, tented, outside pads.
    pub fn new(kind: ViaKind, span: Span, drill: Nm, diameter: Nm) -> ViaStyle {
        ViaStyle {
            kind,
            span,
            drill,
            diameter,
            fill: Fill::None,
            tent: Tent::default(),
            in_pad: false,
            backdrill: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_fill(mut self, fill: Fill) -> ViaStyle {
        self.fill = fill;
        self
    }

    /// In a pad, filled and capped.
    #[must_use]
    pub fn in_pad(mut self) -> ViaStyle {
        self.in_pad = true;
        self.fill = Fill::Capped;
        self
    }

    #[must_use]
    pub fn with_backdrill(mut self, backdrill: Backdrill) -> ViaStyle {
        self.backdrill.push(backdrill);
        self
    }

    pub fn ring(&self) -> Nm {
        Nm(self.diameter.0.saturating_sub(self.drill.0) / 2)
    }

    /// The copper positions still joined after backdrilling; `None` if the drills meet.
    pub fn connected(&self) -> Option<Span> {
        let mut span = self.span;
        for b in &self.backdrill {
            match b.from {
                Side::Top => span.top = span.top.max(b.to),
                Side::Bottom => span.bottom = span.bottom.min(b.to),
            }
        }
        (span.top < span.bottom).then_some(span)
    }
}
