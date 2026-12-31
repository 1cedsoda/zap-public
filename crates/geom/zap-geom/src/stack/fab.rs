//! What a fab's HDI, flex or rigid-flex process can make, as data. The limits of a board's features common to
//! every process (track, clearance, silkscreen, ...) are `crate::layers::FabProfile`'s.
//!
//! Every value carries the page it was read from; one without a source is an estimate and named by
//! [`StackFab::unverified`]. Something the fab does not offer, or does not mention, is `None`.

use std::borrow::Cow;

use zap_base::num::Nm;

use super::lamination::smallest;
use super::{BendUse, LayerStack, LegalSpan, Source, Span, StackKind, StiffenerMaterial, ViaKind};

const fn um(n: i64) -> Nm {
    Nm(n * 1_000)
}

/// A limit and where it comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit<T> {
    pub value: T,
    /// `None`: unverified.
    pub source: Option<Source>,
}

const fn from<T: Copy>(source: Source, value: T) -> Limit<T> {
    Limit {
        value,
        source: Some(source),
    }
}

const fn estimate<T: Copy>(value: T) -> Limit<T> {
    Limit { value, source: None }
}

/// The least and the greatest value, both allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub min: Nm,
    pub max: Nm,
}

impl Window {
    pub fn contains(&self, value: Nm) -> bool {
        self.min <= value && value <= self.max
    }
}

const fn window(min: Nm, max: Nm) -> Window {
    Window { min, max }
}

/// Mechanically drilled, plated holes of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrillLimits {
    pub drill: Limit<Window>,
    /// Copper around the hole.
    pub ring: Limit<Nm>,
    /// Depth over drill, in tenths (`160` is 16:1).
    pub aspect: Limit<u32>,
}

/// Laser-drilled holes through one dielectric.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MicroLimits {
    pub drill: Limit<Window>,
    pub ring: Limit<Nm>,
    /// Dielectric thickness over drill, in tenths.
    pub aspect: Limit<u32>,
    /// The dielectric thickness.
    pub depth: Limit<Window>,
    /// One on top of the other.
    pub stacked: Limit<bool>,
    /// Hole edge to hole edge of two microvias of one net that meet on a layer.
    pub stagger_gap: Limit<Nm>,
    /// All microvias of a board start from one of its faces.
    pub one_side: Limit<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdrillLimits {
    /// Of the via that is drilled out.
    pub drill: Limit<Window>,
    /// How much wider the second drill is than the first.
    pub oversize: Limit<Nm>,
    /// The least dielectric between the last connected layer and the next one, where the drill stops.
    pub target: Limit<Nm>,
    /// The barrel the fab leaves beyond the last connected layer: at least this,
    pub remainder: Limit<Nm>,
    /// and at least this share of the dielectric there, in thousandths.
    pub remainder_permille: Limit<u32>,
    /// Of the depth, plus or minus.
    pub tolerance: Limit<Nm>,
    /// The thinnest board.
    pub board: Limit<Nm>,
}

impl BackdrillLimits {
    /// The longest stub that can be left where the drill stops in a dielectric of `gap`.
    pub fn worst_stub(&self, gap: Nm) -> Nm {
        let share = i128::from(gap.0) * i128::from(self.remainder_permille.value) / 1000;
        let share = i64::try_from(share).unwrap_or(i64::MAX);
        Nm(self
            .remainder
            .value
            .0
            .max(share)
            .saturating_add(self.tolerance.value.0))
    }
}

/// The least inner radius over the thickness of the flexible part, in tenths, for one, two and more copper
/// layers; `None` where the fab advises against bending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BendRatios {
    pub one: Option<u32>,
    pub two: Option<u32>,
    pub more: Option<u32>,
}

impl BendRatios {
    pub fn of(&self, copper: usize) -> Option<u32> {
        match copper {
            0 | 1 => self.one,
            2 => self.two,
            _ => self.more,
        }
    }
}

const fn ratios(one: u32, two: u32, more: Option<u32>) -> BendRatios {
    BendRatios {
        one: Some(one),
        two: Some(two),
        more,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoverlayLimits {
    /// From an opening to copper that stays covered.
    pub clearance: Limit<Nm>,
    /// Between two openings.
    pub bridge: Limit<Nm>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Thicknesses {
    Listed(Cow<'static, [Nm]>),
    Between(Window),
}

impl Thicknesses {
    pub fn offers(&self, thickness: Nm) -> bool {
        match self {
            Thicknesses::Listed(list) => list.contains(&thickness),
            Thicknesses::Between(w) => w.contains(thickness),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StiffenerOption {
    pub material: StiffenerMaterial,
    pub thickness: Limit<Thicknesses>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlexLimits {
    /// Copper layers of the flexible part.
    pub layers: Limit<usize>,
    /// Flexible and rigid parts in one board.
    pub rigid_flex: Limit<bool>,
    /// Bent once, when installed.
    pub bend_static: Limit<BendRatios>,
    pub bend_dynamic: Limit<BendRatios>,
    /// From the bend to the edge of a hole or pad.
    pub hole_to_bend: Limit<Nm>,
    pub hole_to_bend_dynamic: Limit<Nm>,
    /// From the edge of a hole in the rigid part to the flexible part.
    pub hole_to_flex: Option<Limit<Nm>>,
    /// `None`: the board is covered with solder mask.
    pub coverlay: Option<CoverlayLimits>,
    /// Empty: none.
    pub stiffeners: Cow<'static, [StiffenerOption]>,
}

impl FlexLimits {
    /// From the edge of a hole or pad to a bend.
    pub fn hole_to(&self, usage: BendUse) -> Limit<Nm> {
        match usage {
            BendUse::Static => self.hole_to_bend,
            BendUse::Dynamic => self.hole_to_bend_dynamic,
        }
    }
}

/// One process of one fab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackFab {
    pub name: Cow<'static, str>,
    /// The numbers of copper layers of the whole board, inclusive.
    pub layers: Limit<(usize, usize)>,
    /// The finished board.
    pub thickness: Limit<Window>,
    /// Build-up steps after the first press (`n` in `n + N + n`).
    pub build_ups: Limit<usize>,
    /// Boards that are rigid, or have a rigid part.
    pub rigid: Limit<bool>,
    pub through: DrillLimits,
    /// Mechanical, to a depth from an outer layer: does not need a press of its own.
    pub blind: Option<DrillLimits>,
    /// Mechanical, through a piece that is pressed or a core.
    pub buried: Option<DrillLimits>,
    pub micro: Option<MicroLimits>,
    /// Hole edge to hole edge, one net.
    pub hole_gap_same_net: Limit<Nm>,
    pub hole_gap: Limit<Nm>,
    /// The drills of mechanical vias that can be filled and capped, for vias in pads.
    pub in_pad: Option<Limit<Window>>,
    pub backdrill: Option<BackdrillLimits>,
    pub flex: Option<FlexLimits>,
}

impl StackFab {
    /// The vias of a stackup this fab makes: those of its lamination ([`LayerStack::legal_spans`]) for which
    /// it has a process that can go that deep, and blind vias drilled to a depth.
    pub fn offered_spans(&self, stack: &LayerStack) -> Vec<LegalSpan> {
        let copper = stack.copper_count();
        let deep = |limits: &DrillLimits, span: Span| {
            within_aspect(stack.depth(span), limits.drill.value.max, limits.aspect.value)
        };
        let mut out: Vec<LegalSpan> = stack
            .legal_spans()
            .into_iter()
            .filter(|l| match l.kind {
                ViaKind::Through => deep(&self.through, l.span),
                ViaKind::Blind | ViaKind::Buried => self.buried.as_ref().is_some_and(|b| deep(b, l.span)),
                ViaKind::Micro => self.micro.as_ref().is_some_and(|m| {
                    let depth = stack.dielectric(l.span);
                    m.depth.value.contains(depth) && within_aspect(depth, m.drill.value.max, m.aspect.value)
                }),
            })
            .collect();
        if let Some(blind) = &self.blind {
            let step = stack.lamination.presses.len();
            for inner in 1..copper.saturating_sub(1) {
                for span in [Span::new(0, inner), Span::new(inner, copper - 1)] {
                    let known = out.iter().any(|l| l.span == span && l.kind == ViaKind::Blind);
                    if !known && deep(blind, span) {
                        out.push(LegalSpan {
                            span,
                            kind: ViaKind::Blind,
                            step,
                        });
                    }
                }
            }
        }
        out.sort_by_key(|l| (l.step, l.span, l.kind));
        out
    }

    /// [`LayerStack::smallest_span`] among [`StackFab::offered_spans`].
    pub fn smallest_span(
        &self,
        stack: &LayerStack,
        a: usize,
        b: usize,
        kinds: &[ViaKind],
    ) -> Option<LegalSpan> {
        smallest(&self.offered_spans(stack), a, b, kinds)
    }

    /// The process that makes this via, for its limits: a blind or buried via through a pressed piece is
    /// drilled like a buried one, any other blind via to a depth.
    pub(super) fn mechanical(&self, stack: &LayerStack, kind: ViaKind, span: Span) -> Option<&DrillLimits> {
        let pressed = stack
            .legal_spans()
            .iter()
            .any(|l| l.span == span && l.kind == kind);
        match kind {
            ViaKind::Through => Some(&self.through),
            ViaKind::Buried => self.buried.as_ref().filter(|_| pressed),
            ViaKind::Blind => match &self.buried {
                Some(b) if pressed => Some(b),
                _ => self.blind.as_ref(),
            },
            ViaKind::Micro => None,
        }
    }

    /// The drill and pad of a via of this process: `drill` and `pad` as far as they are within its limits.
    pub fn via_size(&self, stack: &LayerStack, kind: ViaKind, span: Span, drill: Nm, pad: Nm) -> (Nm, Nm) {
        let (window, ring) = match (kind, &self.micro) {
            (ViaKind::Micro, Some(m)) => (m.drill.value, m.ring.value),
            _ => match self.mechanical(stack, kind, span) {
                Some(d) => (d.drill.value, d.ring.value),
                None => return (drill, pad),
            },
        };
        let drill = drill.max(window.min).min(window.max);
        let least = Nm(drill.0.saturating_add(ring.0.saturating_mul(2)));
        // A laser drills small holes, and its pad is as small as the ring allows.
        let pad = if kind == ViaKind::Micro {
            least
        } else {
            pad.max(least)
        };
        (drill, pad)
    }

    pub fn makes(&self, kind: StackKind) -> bool {
        match kind {
            StackKind::Rigid => self.rigid.value,
            StackKind::Flex => self.flex.is_some(),
        }
    }

    /// The limits without a source, by name.
    pub fn unverified(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut see = |name: String, source: Option<Source>| {
            if source.is_none() {
                out.push(name);
            }
        };
        see("layers".to_owned(), self.layers.source);
        see("thickness".to_owned(), self.thickness.source);
        see("build_ups".to_owned(), self.build_ups.source);
        see("rigid".to_owned(), self.rigid.source);
        let drills = [
            ("through", Some(&self.through)),
            ("blind", self.blind.as_ref()),
            ("buried", self.buried.as_ref()),
        ];
        for (name, limits) in drills {
            if let Some(d) = limits {
                see(format!("{name}.drill"), d.drill.source);
                see(format!("{name}.ring"), d.ring.source);
                see(format!("{name}.aspect"), d.aspect.source);
            }
        }
        if let Some(m) = &self.micro {
            see("micro.drill".to_owned(), m.drill.source);
            see("micro.ring".to_owned(), m.ring.source);
            see("micro.aspect".to_owned(), m.aspect.source);
            see("micro.depth".to_owned(), m.depth.source);
            see("micro.stacked".to_owned(), m.stacked.source);
            see("micro.stagger_gap".to_owned(), m.stagger_gap.source);
            see("micro.one_side".to_owned(), m.one_side.source);
        }
        see("hole_gap_same_net".to_owned(), self.hole_gap_same_net.source);
        see("hole_gap".to_owned(), self.hole_gap.source);
        if let Some(p) = &self.in_pad {
            see("in_pad".to_owned(), p.source);
        }
        if let Some(b) = &self.backdrill {
            see("backdrill.drill".to_owned(), b.drill.source);
            see("backdrill.oversize".to_owned(), b.oversize.source);
            see("backdrill.target".to_owned(), b.target.source);
            see("backdrill.remainder".to_owned(), b.remainder.source);
            see(
                "backdrill.remainder_permille".to_owned(),
                b.remainder_permille.source,
            );
            see("backdrill.tolerance".to_owned(), b.tolerance.source);
            see("backdrill.board".to_owned(), b.board.source);
        }
        if let Some(f) = &self.flex {
            see("flex.layers".to_owned(), f.layers.source);
            see("flex.rigid_flex".to_owned(), f.rigid_flex.source);
            see("flex.bend_static".to_owned(), f.bend_static.source);
            see("flex.bend_dynamic".to_owned(), f.bend_dynamic.source);
            see("flex.hole_to_bend".to_owned(), f.hole_to_bend.source);
            see(
                "flex.hole_to_bend_dynamic".to_owned(),
                f.hole_to_bend_dynamic.source,
            );
            if let Some(h) = &f.hole_to_flex {
                see("flex.hole_to_flex".to_owned(), h.source);
            }
            if let Some(c) = &f.coverlay {
                see("flex.coverlay.clearance".to_owned(), c.clearance.source);
                see("flex.coverlay.bridge".to_owned(), c.bridge.source);
            }
            for s in f.stiffeners.iter() {
                see(
                    format!("flex.stiffeners.{}", s.material.name()),
                    s.thickness.source,
                );
            }
        }
        out
    }
}

/// Whether a hole of `drill` can be `depth` deep at an aspect ratio of `tenths / 10`.
pub(super) fn within_aspect(depth: Nm, drill: Nm, tenths: u32) -> bool {
    i128::from(depth.0) * 10 <= i128::from(drill.0) * i128::from(tenths)
}

/// The upper end of a window whose page states only a least value.
const NO_LIMIT: Nm = Nm(i64::MAX);
const READ: &str = "2026-12-24";

const JLC_HDI_PAGE: Source = Source {
    url: "https://jlcpcb.com/help/article/hdi-pcb-capabilities-faq",
    read: READ,
};
const JLC_PAGE: Source = Source {
    url: "https://jlcpcb.com/capabilities/pcb-capabilities",
    read: READ,
};
const JLC_FLEX_PAGE: Source = Source {
    url: "https://jlcpcb.com/capabilities/flex-pcb-capabilities",
    read: READ,
};
const JLC_BEND_PAGE: Source = Source {
    url: "https://jlcpcb.com/blog/flexible-pcb-bend-radius",
    read: READ,
};
const EURO_HDI_PAGE: Source = Source {
    url: "https://www.eurocircuits.com/technical-guidelines/hdi-pool-guidelines/designing-for-hdi-pool/",
    read: READ,
};
const EURO_HDI_FAQ: Source = Source {
    url: "https://www.eurocircuits.com/technical-guidelines/hdi-pool-guidelines/faq-hdi-pool/",
    read: READ,
};
/// The classification table of 03-04-2025, an image on [`EURO_HDI_PAGE`].
const EURO_CLASSES: Source = Source {
    url: "https://www.eurocircuits.com/content/uploads/2025/04/Classification-overview-simplified-Pooling-classes-03-April-2025.jpg",
    read: READ,
};
const OSH_FLEX_PAGE: Source = Source {
    url: "https://docs.oshpark.com/services/flex/",
    read: READ,
};
const MCB_BLIND_PAGE: Source = Source {
    url: "https://www.multi-circuit-boards.eu/en/pcb-design-aid/drills-throughplating/blind-via-buried-via.html",
    read: READ,
};
const MCB_IN_PAD_PAGE: Source = Source {
    url: "https://www.multi-circuit-boards.eu/en/pcb-design-aid/drills-throughplating/via-in-pad.html",
    read: READ,
};
const MCB_BACKDRILL_PAGE: Source = Source {
    url: "https://www.multi-circuit-boards.eu/en/pcb-design-aid/mechanics/backdrill.html",
    read: READ,
};
const MCB_HDI_PAGE: Source = Source {
    url: "https://www.multi-circuit-boards.eu/en/hdi-printed-circuit-boards.html",
    read: READ,
};
const MCB_FLEX_PAGE: Source = Source {
    url: "https://www.multi-circuit-boards.eu/en/pcb-design-aid/circuit-board-types/flex-and-rigid-flex-boards.html",
    read: READ,
};
const MCB_RIGID_FLEX_PAGE: Source = Source {
    url: "https://www.multi-circuit-boards.eu/en/pcb-design-aid/layer-buildup/rigid-flex-pcb.html",
    read: READ,
};

/// JLCPCB's HDI process, up to three build-up steps. Where its two lists differ (microvias to 0.125 mm in
/// the table, to 0.15 mm in the answers) the stricter counts. The smaller extremes the pages offer after a
/// review are left out.
pub static JLCPCB_HDI: StackFab = StackFab {
    name: Cow::Borrowed("JlcpcbHdi"),
    layers: from(JLC_HDI_PAGE, (4, 24)),
    thickness: from(JLC_HDI_PAGE, window(um(500), um(3_000))),
    build_ups: from(JLC_HDI_PAGE, 3),
    rigid: from(JLC_HDI_PAGE, true),
    through: DrillLimits {
        drill: from(JLC_PAGE, window(um(150), um(6_300))),
        ring: from(JLC_HDI_PAGE, um(50)),
        aspect: from(JLC_HDI_PAGE, 160),
    },
    blind: None,
    buried: Some(DrillLimits {
        drill: from(JLC_HDI_PAGE, window(um(150), um(550))),
        ring: from(JLC_HDI_PAGE, um(75)),
        aspect: from(JLC_HDI_PAGE, 160),
    }),
    micro: Some(MicroLimits {
        drill: from(JLC_HDI_PAGE, window(um(75), um(125))),
        ring: from(JLC_HDI_PAGE, um(75)),
        aspect: from(JLC_HDI_PAGE, 10),
        depth: from(JLC_HDI_PAGE, window(um(50), um(127))),
        stacked: from(JLC_HDI_PAGE, true),
        stagger_gap: from(JLC_HDI_PAGE, um(130)),
        one_side: from(JLC_HDI_PAGE, false),
    }),
    hole_gap_same_net: from(JLC_HDI_PAGE, um(130)),
    hole_gap: from(JLC_HDI_PAGE, um(240)),
    // The page fills and caps any via and names no range; the range of its buried vias stands in.
    in_pad: Some(estimate(window(um(150), um(550)))),
    backdrill: Some(BackdrillLimits {
        drill: from(JLC_PAGE, window(um(200), um(500))),
        oversize: from(JLC_PAGE, um(200)),
        target: from(JLC_PAGE, um(150)),
        remainder: from(JLC_PAGE, um(150)),
        remainder_permille: estimate(0),
        // Not stated; the usual tolerance of the two fabs that state one (PCBWay, Multi-CB).
        tolerance: estimate(um(100)),
        board: from(JLC_PAGE, um(800)),
    }),
    flex: None,
};

/// Eurocircuits' HDI pool: staggered 0.1 mm microvias `L1-L2` and `L2-L3` on one side of a board pressed
/// once, pattern class 8 and drill class D or E.
pub static EUROCIRCUITS_HDI_POOL: StackFab = StackFab {
    name: Cow::Borrowed("EurocircuitsHdiPool"),
    layers: from(EURO_HDI_FAQ, (6, 8)),
    // The greatest is that of drill class E, which the 0.1 mm holes below need; the page gives no least.
    thickness: estimate(window(um(1_000), um(1_600))),
    build_ups: from(EURO_HDI_PAGE, 0),
    rigid: from(EURO_HDI_PAGE, true),
    through: DrillLimits {
        drill: from(EURO_CLASSES, window(um(100), NO_LIMIT)),
        // Pads of class 8 are 0.35 mm wider than the hole on inner layers, 0.3 mm on outer ones.
        ring: from(EURO_CLASSES, um(175)),
        // 0.1 mm in 1.6 mm.
        aspect: from(EURO_CLASSES, 160),
    },
    blind: None,
    buried: None,
    micro: Some(MicroLimits {
        drill: from(EURO_CLASSES, window(um(100), um(100))),
        ring: from(EURO_CLASSES, um(65)),
        aspect: estimate(10),
        // The two dielectrics of the pool's build-up.
        depth: from(EURO_HDI_PAGE, window(um(70), um(100))),
        stacked: from(EURO_HDI_PAGE, false),
        stagger_gap: from(EURO_HDI_PAGE, um(10)),
        one_side: from(EURO_HDI_PAGE, true),
    }),
    hole_gap_same_net: estimate(um(250)),
    hole_gap: estimate(um(250)),
    in_pad: None,
    backdrill: None,
    flex: None,
};

const JLC_PI: [Nm; 5] = [um(100), um(150), um(200), um(225), um(250)];
const JLC_FR4: [Nm; 8] = [
    um(100),
    um(200),
    um(400),
    um(600),
    um(800),
    um(1_000),
    um(1_200),
    um(1_600),
];
const JLC_STEEL: [Nm; 3] = [um(100), um(200), um(300)];

/// JLCPCB's flexible boards of one, two or four layers. It makes no rigid-flex.
pub static JLCPCB_FLEX: StackFab = StackFab {
    name: Cow::Borrowed("JlcpcbFlex"),
    layers: from(JLC_FLEX_PAGE, (1, 4)),
    thickness: from(JLC_FLEX_PAGE, window(um(70), um(450))),
    build_ups: from(JLC_FLEX_PAGE, 0),
    rigid: from(JLC_FLEX_PAGE, false),
    through: DrillLimits {
        // The extreme for four layers; two layers go to 0.10 mm.
        drill: from(JLC_FLEX_PAGE, window(um(150), um(6_500))),
        ring: from(JLC_FLEX_PAGE, um(100)),
        aspect: estimate(100),
    },
    blind: None,
    buried: None,
    micro: None,
    hole_gap_same_net: estimate(um(200)),
    hole_gap: estimate(um(450)),
    in_pad: None,
    backdrill: None,
    flex: Some(FlexLimits {
        layers: from(JLC_FLEX_PAGE, 4),
        rigid_flex: from(JLC_FLEX_PAGE, false),
        bend_static: from(JLC_FLEX_PAGE, ratios(60, 100, Some(100))),
        // "10 to 15 times or more", and one or two layers only.
        bend_dynamic: from(JLC_FLEX_PAGE, ratios(150, 150, None)),
        hole_to_bend: from(JLC_BEND_PAGE, um(1_000)),
        hole_to_bend_dynamic: from(JLC_BEND_PAGE, um(1_500)),
        hole_to_flex: None,
        coverlay: Some(CoverlayLimits {
            clearance: from(JLC_FLEX_PAGE, um(150)),
            bridge: from(JLC_FLEX_PAGE, um(500)),
        }),
        stiffeners: Cow::Borrowed(&[
            StiffenerOption {
                material: StiffenerMaterial::Polyimide,
                thickness: Limit {
                    value: Thicknesses::Listed(Cow::Borrowed(&JLC_PI)),
                    source: Some(JLC_FLEX_PAGE),
                },
            },
            StiffenerOption {
                material: StiffenerMaterial::Fr4,
                thickness: Limit {
                    value: Thicknesses::Listed(Cow::Borrowed(&JLC_FR4)),
                    source: Some(JLC_FLEX_PAGE),
                },
            },
            StiffenerOption {
                material: StiffenerMaterial::Steel,
                thickness: Limit {
                    value: Thicknesses::Listed(Cow::Borrowed(&JLC_STEEL)),
                    source: Some(JLC_FLEX_PAGE),
                },
            },
        ]),
    }),
};

/// OSH Park's two-layer flexible board with solder mask. The bend ratios are the "aggressive" ones of its
/// page, which warrants none; the "conservative" ones for a static bend are 10:1 and 20:1.
pub static OSHPARK_FLEX: StackFab = StackFab {
    name: Cow::Borrowed("OshparkFlex"),
    layers: from(OSH_FLEX_PAGE, (2, 2)),
    // The page makes one stackup: 0.2022 mm without silkscreen, each sheet within its tolerance.
    thickness: from(OSH_FLEX_PAGE, window(um(180), um(225))),
    build_ups: from(OSH_FLEX_PAGE, 0),
    rigid: from(OSH_FLEX_PAGE, false),
    through: DrillLimits {
        // No greatest drill; wider holes are milled.
        drill: from(OSH_FLEX_PAGE, window(um(254), NO_LIMIT)),
        ring: from(OSH_FLEX_PAGE, um(127)),
        aspect: estimate(100),
    },
    blind: None,
    buried: None,
    micro: None,
    hole_gap_same_net: from(OSH_FLEX_PAGE, um(127)),
    hole_gap: from(OSH_FLEX_PAGE, um(127)),
    in_pad: None,
    backdrill: None,
    flex: Some(FlexLimits {
        layers: from(OSH_FLEX_PAGE, 2),
        rigid_flex: from(OSH_FLEX_PAGE, false),
        bend_static: from(OSH_FLEX_PAGE, ratios(60, 120, None)),
        bend_dynamic: from(OSH_FLEX_PAGE, ratios(100, 200, None)),
        hole_to_bend: estimate(um(1_000)),
        hole_to_bend_dynamic: estimate(um(1_500)),
        hole_to_flex: None,
        coverlay: None,
        stiffeners: Cow::Borrowed(&[]),
    }),
};

/// Multi Circuit Boards' HDI, flexible and rigid-flex boards, without its "special production" values.
pub static MULTICB_RIGID_FLEX: StackFab = StackFab {
    name: Cow::Borrowed("MulticbRigidFlex"),
    layers: estimate((1, 24)),
    thickness: estimate(window(um(90), um(3_200))),
    build_ups: estimate(2),
    rigid: from(MCB_RIGID_FLEX_PAGE, true),
    through: DrillLimits {
        drill: from(MCB_HDI_PAGE, window(um(200), NO_LIMIT)),
        ring: from(MCB_HDI_PAGE, um(100)),
        aspect: from(MCB_IN_PAD_PAGE, 120),
    },
    blind: Some(DrillLimits {
        drill: from(MCB_BLIND_PAGE, window(um(200), um(300))),
        ring: from(MCB_BLIND_PAGE, um(100)),
        aspect: from(MCB_BLIND_PAGE, 10),
    }),
    buried: Some(DrillLimits {
        drill: from(MCB_BLIND_PAGE, window(um(200), um(400))),
        ring: from(MCB_BLIND_PAGE, um(100)),
        aspect: from(MCB_BLIND_PAGE, 100),
    }),
    micro: Some(MicroLimits {
        drill: from(MCB_BLIND_PAGE, window(um(100), um(100))),
        ring: from(MCB_BLIND_PAGE, um(90)),
        aspect: from(MCB_BLIND_PAGE, 10),
        depth: from(MCB_BLIND_PAGE, window(Nm(1), um(100))),
        stacked: from(MCB_HDI_PAGE, true),
        stagger_gap: estimate(um(100)),
        one_side: estimate(false),
    }),
    hole_gap_same_net: estimate(um(250)),
    hole_gap: estimate(um(250)),
    in_pad: Some(from(MCB_IN_PAD_PAGE, window(um(200), um(500)))),
    backdrill: Some(BackdrillLimits {
        drill: from(MCB_BACKDRILL_PAGE, window(um(200), NO_LIMIT)),
        oversize: from(MCB_BACKDRILL_PAGE, um(200)),
        target: from(MCB_BACKDRILL_PAGE, um(250)),
        remainder: from(MCB_BACKDRILL_PAGE, um(125)),
        // The table gives 125, 150, 200, 250 µm for dielectrics of 250, 300, 400, 500 µm.
        remainder_permille: from(MCB_BACKDRILL_PAGE, 500),
        tolerance: from(MCB_BACKDRILL_PAGE, um(100)),
        board: estimate(um(800)),
    }),
    flex: Some(FlexLimits {
        layers: from(MCB_FLEX_PAGE, 10),
        rigid_flex: from(MCB_RIGID_FLEX_PAGE, true),
        bend_static: from(MCB_FLEX_PAGE, ratios(100, 100, Some(200))),
        bend_dynamic: from(MCB_FLEX_PAGE, ratios(1_000, 1_500, None)),
        // The page allows no via in the bend and gives no distance.
        hole_to_bend: estimate(um(1_000)),
        hole_to_bend_dynamic: estimate(um(1_500)),
        hole_to_flex: Some(from(MCB_FLEX_PAGE, um(1_000))),
        coverlay: Some(CoverlayLimits {
            clearance: from(MCB_FLEX_PAGE, um(200)),
            bridge: from(MCB_FLEX_PAGE, um(350)),
        }),
        stiffeners: Cow::Borrowed(&[
            StiffenerOption {
                material: StiffenerMaterial::Polyimide,
                thickness: Limit {
                    value: Thicknesses::Between(window(um(25), um(225))),
                    source: Some(MCB_FLEX_PAGE),
                },
            },
            StiffenerOption {
                material: StiffenerMaterial::Fr4,
                thickness: Limit {
                    value: Thicknesses::Between(window(um(75), um(3_200))),
                    source: Some(MCB_FLEX_PAGE),
                },
            },
        ]),
    }),
};

pub static PROFILES: [&StackFab; 5] = [
    &JLCPCB_HDI,
    &EUROCIRCUITS_HDI_POOL,
    &JLCPCB_FLEX,
    &OSHPARK_FLEX,
    &MULTICB_RIGID_FLEX,
];

/// The profile called `name`.
pub fn profile(name: &str) -> Option<&'static StackFab> {
    PROFILES.iter().copied().find(|p| p.name == name)
}
