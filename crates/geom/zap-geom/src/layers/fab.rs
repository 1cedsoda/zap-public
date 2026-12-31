//! Fabrication targets (`docs/06-production.typ`, "Targets"): what one fab's standard process can
//! make, as data. A context selects one; its stackup,
//! default track width, clearance and via size feed layout and routing, its mask expansion and silk width
//! feed the land patterns, and its minimums are the limits of the design rule check (`zap_rules::drc`).
//!
//! `std/fab.zap` carries the same numbers as Zap values; a test keeps the two equal. Each profile lists the
//! fields that were checked against a published capability table ([`FabProfile::checked`]); every other
//! value is a conservative estimate, marked unverified in the documentation and in `zap drc`'s report.

use std::borrow::Cow;

use zap_base::num::Nm;

use crate::layers::Stackup;
use crate::stack::{self, StackFab, library};

#[cfg(test)]
mod tests;

const fn um(n: i64) -> Nm {
    Nm(n * 1_000)
}

/// One fab's standard process. Lengths are minimums unless the field says default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FabProfile {
    /// The name `zap.toml` and `std::fab` use.
    pub name: Cow<'static, str>,
    pub copper_layers: usize,
    pub board_thickness: Nm,
    pub min_track: Nm,
    /// Copper to copper: of different nets, and as the narrowest gap that is etched within one.
    pub min_clearance: Nm,
    /// The smallest plated or non-plated hole.
    pub min_drill: Nm,
    /// Copper ring around a plated pad hole.
    pub min_annular_ring: Nm,
    pub min_via_drill: Nm,
    /// Copper ring around a via hole.
    pub min_via_annular_ring: Nm,
    /// Hole wall to hole wall.
    pub min_hole_to_hole: Nm,
    /// Hole wall to hole wall between two vias of one net (fabs allow less there: no short to fear).
    pub min_via_hole_to_hole: Nm,
    /// Copper of any net to the wall of a hole without copper.
    pub min_hole_to_copper: Nm,
    /// Copper to the board outline.
    pub min_edge_clearance: Nm,
    /// The solder mask opening beyond the copper the fab expects (default for generated footprints).
    pub mask_expansion: Nm,
    /// The narrowest strip of solder mask (dam) between two openings that stays on the board.
    pub min_mask_sliver: Nm,
    pub min_silk_width: Nm,
    /// Silkscreen to a solder mask opening; the fab clips silk that comes closer.
    pub min_silk_to_pad: Nm,
    /// The narrowest gap in silkscreen that stays open. None of the fabs here publishes one: an estimate everywhere.
    /// A gap that closes costs legibility and no board, so it is not among [`FabProfile::LIMITS`].
    pub min_silk_gap: Nm,
    /// Default track width when a track names none and the net's current asks for no more.
    pub track: Nm,
    /// Default clearance of routed tracks.
    pub clearance: Nm,
    /// Default via drill and pad diameter of routed vias.
    pub via_drill: Nm,
    pub via_diameter: Nm,
    /// What the process makes beyond through vias in one rigid stackup: its own vias, flexible parts.
    pub process: Option<Cow<'static, StackFab>>,
    /// Whose limits these are: a variant of `std::fab::Provider`, or the name of a `Custom` one. `None` where a project
    /// states a profile without it.
    pub maker: Option<Cow<'static, str>>,
    /// The fields above that were checked against the fab's published capabilities (by field name).
    pub checked: &'static [&'static str],
}

impl FabProfile {
    /// The profile's stackup: FR4 of [`FabProfile::board_thickness`] with one ounce outer copper. Widths for an impedance
    /// are computed with it, so with four layers it is the one JLCPCB makes unless another is ordered.
    pub fn stackup(&self) -> Stackup {
        if self.copper_layers >= 6
            && let Some(hdi) = library::hdi(1, self.copper_layers - 2, self.board_thickness)
        {
            hdi.stackup().clone()
        } else if self.copper_layers >= 4 {
            library::jlc04161h_7628().stackup().clone()
        } else {
            Stackup::two_layer_fr4()
        }
    }

    /// Whether `field` was checked against the fab's published table.
    pub fn is_checked(&self, field: &str) -> bool {
        self.checked.contains(&field)
    }

    /// The limits by field name that keep a board from being right while nobody has checked them; `mask_expansion` is
    /// none, but what land patterns get.
    pub const LIMITS: [&'static str; 13] = [
        "min_track",
        "min_clearance",
        "min_drill",
        "min_annular_ring",
        "min_via_drill",
        "min_via_annular_ring",
        "min_hole_to_hole",
        "min_via_hole_to_hole",
        "min_hole_to_copper",
        "min_edge_clearance",
        "min_mask_sliver",
        "min_silk_width",
        "min_silk_to_pad",
    ];

    /// The limits nobody compared with what the fab publishes, those of its [`FabProfile::process`] included.
    pub fn unverified(&self) -> Vec<String> {
        let own = Self::LIMITS.iter().filter(|f| !self.is_checked(f));
        let process = self.process.iter().flat_map(|p| p.unverified());
        own.map(|f| (*f).to_owned()).chain(process).collect()
    }

    /// The copper-to-silkscreen gap that keeps silk [`FabProfile::min_silk_to_pad`] from the mask openings.
    pub fn silk_clearance(&self) -> Nm {
        Nm(self.min_silk_to_pad.0 + self.mask_expansion.0)
    }
}

/// JLCPCB standard two-layer FR4, 1.6 mm, 1 oz, from JLCPCB's PCB capabilities page
/// (<https://jlcpcb.com/capabilities/pcb-capabilities>, read 2026-12-16): trace and space 0.10 mm, drill
/// and via hole 0.15 mm with a 0.25 mm via pad, PTH annular ring 0.18 mm (the absolute minimum for two
/// layers at 1 oz; 0.25 mm recommended), pad hole to hole 0.45 mm (vias 0.2 mm; one field, so the larger),
/// 0.2 mm copper to a routed edge, 0.10 mm mask bridge, 0.15 mm silk width and pad to silk. The page allows
/// a 1:1 mask opening; the 0.05 mm expansion is kept as margin and not from the page. "NPTH to Track" is 0.2 mm (read
/// 2026-12-29); the page has it for every board, so the other profiles of JLCPCB have it as well.
pub static JLCPCB_STANDARD_2L: FabProfile = FabProfile {
    maker: Some(Cow::Borrowed("Jlcpcb")),
    name: Cow::Borrowed("JlcpcbStandard2L"),
    copper_layers: 2,
    board_thickness: um(1_600),
    min_track: um(100),
    min_clearance: um(100),
    min_drill: um(150),
    min_annular_ring: um(180),
    min_via_drill: um(150),
    min_via_annular_ring: um(50),
    min_hole_to_hole: um(450),
    min_via_hole_to_hole: um(200),
    min_hole_to_copper: um(200),
    min_edge_clearance: um(200),
    mask_expansion: um(50),
    min_mask_sliver: um(100),
    min_silk_width: um(150),
    min_silk_to_pad: um(150),
    min_silk_gap: um(100),
    track: um(250),
    clearance: um(200),
    via_drill: um(300),
    via_diameter: um(600),
    process: None,
    checked: &[
        "min_track",
        "min_clearance",
        "min_drill",
        "min_annular_ring",
        "min_via_drill",
        "min_via_annular_ring",
        "min_hole_to_hole",
        "min_via_hole_to_hole",
        "min_hole_to_copper",
        "min_edge_clearance",
        "min_mask_sliver",
        "min_silk_width",
        "min_silk_to_pad",
    ],
};

/// JLCPCB standard four-layer FR4, 1.6 mm, 1 oz outer and 0.5 oz inner copper (same page as
/// [`JLCPCB_STANDARD_2L`]): trace and space 0.09 mm, 0.15 mm drill and via hole, 0.20 mm PTH annular ring;
/// the other limits as for two layers.
pub static JLCPCB_STANDARD_4L: FabProfile = FabProfile {
    maker: Some(Cow::Borrowed("Jlcpcb")),
    name: Cow::Borrowed("JlcpcbStandard4L"),
    copper_layers: 4,
    board_thickness: um(1_600),
    min_track: um(90),
    min_clearance: um(90),
    min_drill: um(150),
    min_annular_ring: um(200),
    min_via_drill: um(150),
    min_via_annular_ring: um(50),
    min_hole_to_hole: um(450),
    min_via_hole_to_hole: um(200),
    min_hole_to_copper: um(200),
    min_edge_clearance: um(200),
    mask_expansion: um(50),
    min_mask_sliver: um(100),
    min_silk_width: um(150),
    min_silk_to_pad: um(150),
    min_silk_gap: um(100),
    track: um(200),
    clearance: um(150),
    via_drill: um(300),
    via_diameter: um(600),
    process: None,
    checked: &[
        "min_track",
        "min_clearance",
        "min_drill",
        "min_annular_ring",
        "min_via_drill",
        "min_via_annular_ring",
        "min_hole_to_hole",
        "min_via_hole_to_hole",
        "min_hole_to_copper",
        "min_edge_clearance",
        "min_mask_sliver",
        "min_silk_width",
        "min_silk_to_pad",
    ],
};

/// OSH Park two-layer prototype service, from its service page
/// (<https://docs.oshpark.com/services/two-layer/>, read 2026-12-16): 6 mil trace and space, 10 mil drill,
/// 5 mil annular ring, 15 mil edge keepout, 4 mil mask web, 5 mil silk line, 5 mil between holes, 63 mil
/// board. It states no silk-to-pad distance or mask expansion (3 mil mask alignment). Copper to hole is 5 mil by its design
/// rules for KiCad (<https://docs.oshpark.com/design-tools/kicad/kicad-design-rules/>, read 2026-12-29).
pub static OSHPARK_STANDARD: FabProfile = FabProfile {
    maker: Some(Cow::Borrowed("OSH Park")),
    name: Cow::Borrowed("OshparkStandard"),
    copper_layers: 2,
    board_thickness: um(1_600),
    min_track: Nm(152_400),
    min_clearance: Nm(152_400),
    min_drill: Nm(254_000),
    min_annular_ring: Nm(127_000),
    min_via_drill: Nm(254_000),
    min_via_annular_ring: Nm(127_000),
    min_hole_to_hole: Nm(127_000),
    min_via_hole_to_hole: Nm(127_000),
    min_hole_to_copper: Nm(127_000),
    min_edge_clearance: Nm(381_000),
    mask_expansion: Nm(50_800),
    min_mask_sliver: Nm(101_600),
    min_silk_width: Nm(127_000),
    min_silk_to_pad: Nm(127_000),
    min_silk_gap: um(100),
    track: Nm(254_000),
    clearance: Nm(203_200),
    via_drill: um(300),
    via_diameter: um(600),
    process: None,
    checked: &[
        "min_track",
        "min_clearance",
        "min_drill",
        "min_annular_ring",
        "min_via_drill",
        "min_via_annular_ring",
        "min_hole_to_hole",
        "min_hole_to_copper",
        "min_edge_clearance",
        "min_mask_sliver",
        "min_silk_width",
    ],
};

/// PCBWay standard two-layer, from its capabilities page (<https://www.pcbway.com/capabilities.html>, read
/// 2026-12-16): 4 mil trace and space, 0.2 mm drill at the standard price (0.15 mm costs extra), 0.15 mm
/// annular ring, 5 mil via ring, 16 mil between component holes and 11 mil between vias (read 2026-12-28),
/// 0.25 mm line to a milled edge, mask opening 2 mil per side (the 0.05 mm expansion), 4 mil mask bridge, 0.15 mm legend width. It
/// states no silk-to-pad distance. A hole without copper keeps 0.2 mm from a trace by its help page on that distance
/// (<https://www.pcbway.com/helpcenter/Engineering_Questions/the_spacing_from_hole_to_trace.html>, read 2026-12-29).
pub static PCBWAY_STANDARD: FabProfile = FabProfile {
    maker: Some(Cow::Borrowed("Pcbway")),
    name: Cow::Borrowed("PcbwayStandard"),
    copper_layers: 2,
    board_thickness: um(1_600),
    min_track: um(100),
    min_clearance: um(100),
    min_drill: um(200),
    min_annular_ring: um(150),
    min_via_drill: um(200),
    min_via_annular_ring: Nm(127_000),
    min_hole_to_hole: Nm(406_400),
    min_via_hole_to_hole: Nm(279_400),
    min_hole_to_copper: um(200),
    min_edge_clearance: um(250),
    mask_expansion: um(50),
    min_mask_sliver: Nm(101_600),
    min_silk_width: um(150),
    min_silk_to_pad: um(150),
    min_silk_gap: um(100),
    track: um(250),
    clearance: um(200),
    via_drill: um(300),
    via_diameter: um(600),
    process: None,
    checked: &[
        "min_track",
        "min_clearance",
        "min_drill",
        "min_annular_ring",
        "min_via_drill",
        "min_via_annular_ring",
        "min_hole_to_hole",
        "min_via_hole_to_hole",
        "min_hole_to_copper",
        "min_edge_clearance",
        "min_mask_sliver",
        "min_silk_width",
    ],
};

/// JLCPCB's HDI process with one build-up step on a six-layer board of 1.6 mm: 3 mil trace and space
/// (<https://jlcpcb.com/help/article/hdi-pcb-capabilities-faq>, read 2026-12-24), the other limits as for
/// [`JLCPCB_STANDARD_4L`].
pub static JLCPCB_HDI: FabProfile = FabProfile {
    maker: Some(Cow::Borrowed("Jlcpcb")),
    name: Cow::Borrowed("JlcpcbHdi"),
    copper_layers: 6,
    board_thickness: um(1_600),
    min_track: Nm(76_200),
    min_clearance: Nm(76_200),
    min_drill: um(150),
    min_annular_ring: um(200),
    min_via_drill: um(75),
    min_via_annular_ring: um(50),
    min_hole_to_hole: um(450),
    min_via_hole_to_hole: um(130),
    min_hole_to_copper: um(200),
    min_edge_clearance: um(200),
    mask_expansion: um(50),
    min_mask_sliver: um(100),
    min_silk_width: um(150),
    min_silk_to_pad: um(150),
    min_silk_gap: um(100),
    track: um(150),
    clearance: um(100),
    via_drill: um(200),
    via_diameter: um(400),
    process: Some(Cow::Borrowed(&stack::JLCPCB_HDI)),
    checked: &[
        "min_track",
        "min_clearance",
        "min_drill",
        "min_annular_ring",
        "min_via_drill",
        "min_via_annular_ring",
        "min_hole_to_hole",
        "min_via_hole_to_hole",
        "min_hole_to_copper",
        "min_edge_clearance",
        "min_mask_sliver",
        "min_silk_width",
        "min_silk_to_pad",
    ],
};

/// Multi Circuit Boards' HDI, flexible and rigid-flex boards, here as six layers: trace and space and ring 0.1 mm
/// (<https://www.multi-circuit-boards.eu/en/hdi-printed-circuit-boards.html>), copper to contour 0.2 mm (its page on
/// flexible boards), both read 2026-12-24. The rest is not from a page.
pub static MULTICB_RIGID_FLEX: FabProfile = FabProfile {
    maker: Some(Cow::Borrowed("Multi Circuit Boards")),
    name: Cow::Borrowed("MulticbRigidFlex"),
    copper_layers: 6,
    board_thickness: um(1_600),
    min_track: um(100),
    min_clearance: um(100),
    min_drill: um(200),
    min_annular_ring: um(100),
    min_via_drill: um(100),
    min_via_annular_ring: um(90),
    min_hole_to_hole: um(250),
    min_via_hole_to_hole: um(100),
    min_hole_to_copper: um(200),
    min_edge_clearance: um(200),
    mask_expansion: um(50),
    min_mask_sliver: um(100),
    min_silk_width: um(150),
    min_silk_to_pad: um(150),
    min_silk_gap: um(100),
    track: um(150),
    clearance: um(100),
    via_drill: um(200),
    via_diameter: um(400),
    process: Some(Cow::Borrowed(&stack::MULTICB_RIGID_FLEX)),
    checked: &[
        "min_track",
        "min_clearance",
        "min_via_drill",
        "min_via_annular_ring",
        "min_edge_clearance",
    ],
};

/// Every profile, by name.
pub static PROFILES: [&FabProfile; 6] = [
    &JLCPCB_STANDARD_2L,
    &JLCPCB_STANDARD_4L,
    &OSHPARK_STANDARD,
    &PCBWAY_STANDARD,
    &JLCPCB_HDI,
    &MULTICB_RIGID_FLEX,
];

/// The profile called `name` (as in `zap.toml`).
pub fn profile(name: &str) -> Option<&'static FabProfile> {
    PROFILES.iter().copied().find(|p| p.name == name)
}

/// The standard service of `maker`, the one of the fewest layers: what a stage gets that states no profile.
pub fn standard_of(maker: &str) -> Option<&'static FabProfile> {
    PROFILES
        .iter()
        .copied()
        .find(|p| p.maker.as_deref() == Some(maker))
}
/// The names of every profile, for hints.
pub fn names() -> Vec<&'static str> {
    PROFILES.iter().map(|p| &*p.name).collect()
}
