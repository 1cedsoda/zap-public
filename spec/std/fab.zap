/// Fab targets: what one fab's standard process makes, as data.

use std::units::*
use std::layers::*

/// Who makes or assembles a board.
enum Provider { Jlcpcb, Pcbway, InHouse, Custom(name: String) }
/// The processes beyond through vias in one rigid stackup whose limits the kernel knows, with their sources: microvias,
/// blind and buried vias, backdrills, flexible parts.
enum FabProcess { standard, jlcpcb_hdi, jlcpcb_flex, eurocircuits_hdi_pool, oshpark_flex, multicb_rigid_flex }

/// One fab's process.
struct FabProfile {
  copper_layers: Int,
  board_thickness: Length,
  min_track: Length,
  /// Copper to copper: of different nets, and as the narrowest gap that is etched within one.
  min_clearance: Length,
  /// The smallest plated or non-plated hole.
  min_drill: Length,
  /// Copper ring around a plated pad hole.
  min_annular_ring: Length,
  min_via_drill: Length,
  /// Copper ring around a via hole.
  min_via_annular_ring: Length,
  /// Hole wall to hole wall.
  min_hole_to_hole: Length,
  /// Hole wall to hole wall between two vias of one net.
  min_via_hole_to_hole: Length,
  /// Copper of any net to the wall of a hole without copper. A profile that says nothing asks what JLCPCB and PCBWay do.
  min_hole_to_copper: Length = 0.2mm,
  /// Copper to the board outline.
  min_edge_clearance: Length,
  /// Solder mask opening beyond the copper (default of generated footprints).
  mask_expansion: Length,
  /// The narrowest solder mask dam between two openings that stays on the board.
  min_mask_sliver: Length,
  min_silk_width: Length,
  /// Silkscreen to a solder mask opening.
  min_silk_to_pad: Length,
  /// The narrowest gap in silkscreen that stays open. No fab here publishes one, so it is an estimate.
  min_silk_gap: Length = 0.1mm,
  /// Default track width.
  track: Length,
  /// Default clearance of routed tracks.
  clearance: Length,
  /// Default via drill and pad diameter.
  via_drill: Length,
  via_diameter: Length,
  process: FabProcess = standard,
  /// Whose limits these are. A stage of another maker cannot be checked against them.
  maker: Option<Provider> = None,
}

/// JLCPCB standard two-layer FR4, 1.6 mm, 1 oz (jlcpcb.com/capabilities/pcb-capabilities).
let JlcpcbStandard2L = FabProfile {
  maker: Jlcpcb,
  copper_layers: 2,
  board_thickness: 1.6mm,
  min_track: 0.1mm,
  min_clearance: 0.1mm,
  min_drill: 0.15mm,
  min_annular_ring: 0.18mm,
  min_via_drill: 0.15mm,
  min_via_annular_ring: 0.05mm,
  min_hole_to_hole: 0.45mm,
  min_via_hole_to_hole: 0.2mm,
  min_hole_to_copper: 0.2mm,
  min_edge_clearance: 0.2mm,
  mask_expansion: 0.05mm,
  min_mask_sliver: 0.1mm,
  min_silk_width: 0.15mm,
  min_silk_to_pad: 0.15mm,
  min_silk_gap: 0.1mm,
  track: 0.25mm,
  clearance: 0.2mm,
  via_drill: 0.3mm,
  via_diameter: 0.6mm,
}

/// JLCPCB standard four-layer FR4, 1.6 mm, 1 oz outer and 0.5 oz inner copper.
let JlcpcbStandard4L = FabProfile {
  maker: Jlcpcb,
  copper_layers: 4,
  board_thickness: 1.6mm,
  min_track: 0.09mm,
  min_clearance: 0.09mm,
  min_drill: 0.15mm,
  min_annular_ring: 0.2mm,
  min_via_drill: 0.15mm,
  min_via_annular_ring: 0.05mm,
  min_hole_to_hole: 0.45mm,
  min_via_hole_to_hole: 0.2mm,
  min_hole_to_copper: 0.2mm,
  min_edge_clearance: 0.2mm,
  mask_expansion: 0.05mm,
  min_mask_sliver: 0.1mm,
  min_silk_width: 0.15mm,
  min_silk_to_pad: 0.15mm,
  min_silk_gap: 0.1mm,
  track: 0.2mm,
  clearance: 0.15mm,
  via_drill: 0.3mm,
  via_diameter: 0.6mm,
}

/// OSH Park standard two-layer (docs.oshpark.com/services/two-layer).
let OshparkStandard = FabProfile {
  maker: Custom(name: "OSH Park"),
  copper_layers: 2,
  board_thickness: 1.6mm,
  min_track: 0.1524mm,
  min_clearance: 0.1524mm,
  min_drill: 0.254mm,
  min_annular_ring: 0.127mm,
  min_via_drill: 0.254mm,
  min_via_annular_ring: 0.127mm,
  min_hole_to_hole: 0.127mm,
  min_via_hole_to_hole: 0.127mm,
  min_hole_to_copper: 0.127mm,
  min_edge_clearance: 0.381mm,
  mask_expansion: 0.0508mm,
  min_mask_sliver: 0.1016mm,
  min_silk_width: 0.127mm,
  min_silk_to_pad: 0.127mm,
  min_silk_gap: 0.1mm,
  track: 0.254mm,
  clearance: 0.2032mm,
  via_drill: 0.3mm,
  via_diameter: 0.6mm,
}

/// PCBWay standard two-layer (pcbway.com/capabilities.html).
let PcbwayStandard = FabProfile {
  maker: Pcbway,
  copper_layers: 2,
  board_thickness: 1.6mm,
  min_track: 0.1mm,
  min_clearance: 0.1mm,
  min_drill: 0.2mm,
  min_annular_ring: 0.15mm,
  min_via_drill: 0.2mm,
  min_via_annular_ring: 0.127mm,
  min_hole_to_hole: 0.4064mm,
  min_via_hole_to_hole: 0.2794mm,
  min_hole_to_copper: 0.2mm,
  min_edge_clearance: 0.25mm,
  mask_expansion: 0.05mm,
  min_mask_sliver: 0.1016mm,
  min_silk_width: 0.15mm,
  min_silk_to_pad: 0.15mm,
  min_silk_gap: 0.1mm,
  track: 0.25mm,
  clearance: 0.2mm,
  via_drill: 0.3mm,
  via_diameter: 0.6mm,
}

/// JLCPCB's HDI boards, six layers with one build-up step (jlcpcb.com/help/article/hdi-pcb-capabilities-faq).
let JlcpcbHdi = FabProfile {
  maker: Jlcpcb,
  copper_layers: 6,
  board_thickness: 1.6mm,
  min_track: 0.0762mm,
  min_clearance: 0.0762mm,
  min_drill: 0.15mm,
  min_annular_ring: 0.2mm,
  min_via_drill: 0.075mm,
  min_via_annular_ring: 0.05mm,
  min_hole_to_hole: 0.45mm,
  min_via_hole_to_hole: 0.13mm,
  min_hole_to_copper: 0.2mm,
  min_edge_clearance: 0.2mm,
  mask_expansion: 0.05mm,
  min_mask_sliver: 0.1mm,
  min_silk_width: 0.15mm,
  min_silk_to_pad: 0.15mm,
  min_silk_gap: 0.1mm,
  track: 0.15mm,
  clearance: 0.1mm,
  via_drill: 0.2mm,
  via_diameter: 0.4mm,
  process: jlcpcb_hdi,
}

/// Multi Circuit Boards' HDI and rigid-flex boards, here with six layers (multi-circuit-boards.eu).
let MulticbRigidFlex = FabProfile {
  maker: Custom(name: "Multi Circuit Boards"),
  copper_layers: 6,
  board_thickness: 1.6mm,
  min_track: 0.1mm,
  min_clearance: 0.1mm,
  min_drill: 0.2mm,
  min_annular_ring: 0.1mm,
  min_via_drill: 0.1mm,
  min_via_annular_ring: 0.09mm,
  min_hole_to_hole: 0.25mm,
  min_via_hole_to_hole: 0.1mm,
  min_hole_to_copper: 0.2mm,
  min_edge_clearance: 0.2mm,
  mask_expansion: 0.05mm,
  min_mask_sliver: 0.1mm,
  min_silk_width: 0.15mm,
  min_silk_to_pad: 0.15mm,
  min_silk_gap: 0.1mm,
  track: 0.15mm,
  clearance: 0.1mm,
  via_drill: 0.2mm,
  via_diameter: 0.4mm,
  process: multicb_rigid_flex,
}

// ---- assembly ------------------------------------------------------------------------------------------------------------

/// What a package is for the distance to the parts around it: two-terminal parts by the length of the nearest chip, the
/// others by the family in the name of their footprint. Connectors and modules are in none.
enum PackageClass { chip_0201, chip_0402, chip_0603, chip_0805, chip_1206, sot, sop, qfp, qfn, bga }
/// The least distance between a part of one of the classes `of` and one of the classes `to`.
struct PartGap { of: [PackageClass], to: [PackageClass], gap: Length }
/// A page of the provider that states a limit, and the day it was read.
struct LimitSource { url: String, read: Date }

/// What one assembly service takes. `sources` names the page of each limit by its field; one that is not named there is an
/// estimate that nobody compared with the provider.
struct AssemblyService {
  name: String,
  by: Provider,
  /// Parts on both sides of the board.
  double_sided: Bool,
  /// Panels with V-scores.
  v_scores: Bool,
  /// The numbers of copper layers; empty where every one is taken.
  copper_layers: [Int],
  min_thickness: Option<Length>,
  max_thickness: Option<Length>,
  /// Both sides of a board that is assembled alone.
  min_side: Length,
  /// The shorter and the longer side of a board.
  max_short: Length,
  max_long: Length,
  min_boards: Int,
  max_boards: Option<Int>,
  /// Leads from centre to centre.
  min_pitch: Length,
  /// Balls of an area array from centre to centre.
  min_ball_pitch: Length,
  /// The length of the smallest two-terminal part: 1 mm for an 0402.
  min_chip: Length,
  /// How many each assembled side needs on the board or on the rails around it.
  fiducials: Int,
  /// From the centre of a fiducial.
  fiducial_to_edge: Length,
  part_gaps: [PartGap],
  /// Body and lands to the edge of a board without rails.
  part_to_edge: Length,
  /// Body and lands to where a board is broken out of its panel.
  part_to_break: Length,
  copper_to_break: Length,
  /// The thinnest stencil that costs nothing more.
  stencil: Length,
  /// The area of an opening by that of its walls, below which paste stays in the stencil.
  min_area_ratio: Ratio,
  sources: {String: LimitSource},
}

let JlcpcbAssemblyPage = LimitSource { url: "https://jlcpcb.com/capabilities/pcb-assembly-capabilities", read: 2026-12-28 }
let JlcpcbSpacingPage = LimitSource { url: "https://jlcpcb.com/help/article/minimum-spacing-for-smd-components", read: 2026-12-28 }
let JlcpcbRailPage = LimitSource {
  url: "https://jlcpcb.com/help/article/how-to-add-edge-rails-fiducials-for-pcb-assembly-order", read: 2026-12-28,
}
let JlcpcbVCutPage = LimitSource { url: "https://jlcpcb.com/blog/v-cut-panelization-standards", read: 2026-12-28 }
let JlcpcbStencilPage = LimitSource { url: "https://jlcpcb.com/capabilities/pcb-stencil-manufacturing", read: 2026-12-28 }
let PcbwayAssemblyPage = LimitSource { url: "https://www.pcbway.com/assembly-capabilities.html", read: 2026-12-28 }

// ---- panels --------------------------------------------------------------------------------------------------------------

/// Where a fab reads the V-scores: as marked lines in the file of the board outline, or in a file of their own.
enum ScoreLayer { with_outline, own }

/// How a fab takes a panel somebody else drew. `sources` names the page of each limit by its field; one that is not named
/// there is an estimate that nobody compared with the fab.
struct PanelRules {
  name: String,
  by: Provider,
  /// The height of a rail the machines hold the panel at.
  rail: Length,
  /// From the centre of a fiducial.
  fiducial_to_edge: Length,
  /// The diameter of a tooling hole.
  tooling: Length,
  /// The longest side of a panel the solver chooses the array of. A larger one bends in the oven.
  side: Length,
  /// The routed gap between two boards that tabs connect.
  gap: Length,
  /// The width of a tab with holes.
  tab: Length,
  /// The most between two tabs along one edge.
  tab_spacing: Length,
  /// The holes of one row, their diameter, and what stays between two of them from wall to wall.
  bites: Int,
  bite_drill: Length,
  bite_gap: Length,
  /// How far the holes reach into the board. What stays of them stands out from its edge after breaking.
  bite_into: Length,
  /// Both sides of a panel with V-scores.
  score_min_side: Length,
  /// Both sides of a panel that is scored in both directions.
  score_max_side: Length,
  score_min_thickness: Length,
  /// Between two parallel scores.
  score_spacing: Length,
  /// The most scores in one direction.
  max_scores: Int,
  score_layer: ScoreLayer,
  sources: {String: LimitSource},
}

let JlcpcbPcbPage = LimitSource { url: "https://jlcpcb.com/capabilities/pcb-capabilities", read: 2026-12-28 }
let JlcpcbPanelPage = LimitSource { url: "https://jlcpcb.com/help/article/pcb-panelization", read: 2026-12-28 }
let JlcpcbBitePage = LimitSource { url: "https://jlcpcb.com/blog/mouse-bite-panelization-guide", read: 2026-12-28 }
let PcbwayPanelPage = LimitSource { url: "https://www.pcbway.com/pcb_prototype/PCB_Panel_creation.html", read: 2026-12-28 }
let PcbwayPcbPage = LimitSource { url: "https://www.pcbway.com/capabilities.html", read: 2026-12-28 }

let JlcpcbPanel = PanelRules {
  name: "JLCPCB panel",
  by: Jlcpcb,
  rail: 5mm,
  fiducial_to_edge: 3.85mm,
  tooling: 2mm,
  side: 250mm,
  gap: 2mm,
  tab: 5mm,
  tab_spacing: 60mm,
  bites: 5,
  bite_drill: 0.6mm,
  bite_gap: 0.35mm,
  bite_into: 0.1mm,
  score_min_side: 70mm,
  score_max_side: 475mm,
  score_min_thickness: 0.6mm,
  score_spacing: 2mm,
  max_scores: 25,
  score_layer: with_outline,
  sources: {
    "rail": JlcpcbPcbPage,
    "fiducial_to_edge": JlcpcbPcbPage,
    "tooling": JlcpcbPcbPage,
    "side": JlcpcbBitePage,
    "gap": JlcpcbPcbPage,
    "tab": JlcpcbPcbPage,
    "tab_spacing": JlcpcbBitePage,
    "bites": JlcpcbBitePage,
    "bite_drill": JlcpcbBitePage,
    "bite_gap": JlcpcbBitePage,
    "score_min_side": JlcpcbPanelPage,
    "score_max_side": JlcpcbPanelPage,
    "score_min_thickness": JlcpcbPcbPage,
    "score_spacing": JlcpcbPanelPage,
    "max_scores": JlcpcbPanelPage,
    "score_layer": JlcpcbVCutPage,
  },
}

/// PCBWay states neither the place of the tooling holes nor the file of the scores in words.
let PcbwayPanel = JlcpcbPanel with {
  name: "PCBWay panel",
  by: Pcbway,
  gap: 1.6mm,
  score_min_side: 100mm,
  max_scores: 20,
  score_layer: own,
  sources: {
    "rail": PcbwayPanelPage,
    "gap": PcbwayPanelPage,
    "bites": PcbwayPanelPage,
    "bite_drill": PcbwayPanelPage,
    "bite_gap": PcbwayPanelPage,
    "score_min_thickness": PcbwayPanelPage,
    "max_scores": PcbwayPcbPage,
  },
}

/// The distances JLCPCB recommends, for both of its services.
let JlcpcbPartGaps = [
  PartGap { of: [bga], to: [bga], gap: 2mm },
  PartGap { of: [bga], to: [qfn, qfp], gap: 1.5mm },
  PartGap { of: [bga], to: [chip_0201, chip_0402, chip_0603, chip_0805, chip_1206, sot, sop], gap: 1mm },
  PartGap { of: [qfn], to: [chip_0201, chip_0402, chip_0603, chip_0805, chip_1206, sot, sop, qfp, qfn], gap: 1mm },
  PartGap { of: [qfp], to: [qfp, sop], gap: 1.25mm },
  PartGap { of: [qfp], to: [sot], gap: 1mm },
  PartGap { of: [qfp], to: [chip_0201, chip_0402, chip_0603, chip_0805, chip_1206], gap: 0.5mm },
  PartGap { of: [sop], to: [sop], gap: 0.5mm },
  PartGap { of: [sop], to: [chip_0201, chip_0402, chip_0603, chip_0805, chip_1206, sot], gap: 0.4mm },
  PartGap { of: [sot], to: [sot], gap: 0.4mm },
  PartGap { of: [sot], to: [chip_0201, chip_0402, chip_0603, chip_0805, chip_1206], gap: 0.2mm },
  PartGap { of: [chip_1206], to: [chip_1206], gap: 0.35mm },
  PartGap { of: [chip_1206], to: [chip_0201, chip_0402, chip_0603, chip_0805], gap: 0.25mm },
  PartGap { of: [chip_0603, chip_0805], to: [chip_0201, chip_0402, chip_0603, chip_0805], gap: 0.18mm },
  PartGap { of: [chip_0201, chip_0402], to: [chip_0201, chip_0402], gap: 0.15mm },
]

/// JLCPCB's economic assembly: one side, small series, no rails.
let JlcpcbEconomicAssembly = AssemblyService {
  name: "JLCPCB economic assembly",
  by: Jlcpcb,
  double_sided: false,
  v_scores: false,
  copper_layers: [2, 4, 6],
  min_thickness: 0.8mm,
  max_thickness: 1.6mm,
  min_side: 10mm,
  max_short: 470mm,
  max_long: 500mm,
  min_boards: 2,
  max_boards: 50,
  min_pitch: 0.4mm,
  min_ball_pitch: 0.5mm,
  min_chip: 1mm,
  fiducials: 0,
  fiducial_to_edge: 3.85mm,
  part_gaps: JlcpcbPartGaps,
  part_to_edge: 0.5mm,
  part_to_break: 1mm,
  copper_to_break: 0.4mm,
  stencil: 0.1mm,
  min_area_ratio: 0.66,
  sources: {
    "double_sided": JlcpcbAssemblyPage,
    "v_scores": JlcpcbPanelPage,
    "copper_layers": JlcpcbAssemblyPage,
    "min_thickness": JlcpcbAssemblyPage,
    "max_thickness": JlcpcbAssemblyPage,
    "min_side": JlcpcbAssemblyPage,
    "max_short": JlcpcbAssemblyPage,
    "max_long": JlcpcbAssemblyPage,
    "min_boards": JlcpcbAssemblyPage,
    "max_boards": JlcpcbAssemblyPage,
    "min_pitch": JlcpcbAssemblyPage,
    "min_ball_pitch": JlcpcbAssemblyPage,
    "min_chip": JlcpcbAssemblyPage,
    "fiducials": JlcpcbRailPage,
    "fiducial_to_edge": JlcpcbVCutPage,
    "part_gaps": JlcpcbSpacingPage,
    "part_to_break": JlcpcbVCutPage,
    "copper_to_break": JlcpcbVCutPage,
    "stencil": JlcpcbStencilPage,
  },
}

/// JLCPCB's standard assembly: both sides and any number, on a board or panel of at least 70 mm with rails and fiducials.
let JlcpcbStandardAssembly = JlcpcbEconomicAssembly with {
  name: "JLCPCB standard assembly",
  double_sided: true,
  v_scores: true,
  copper_layers: [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32],
  min_thickness: None,
  max_thickness: None,
  min_side: 70mm,
  max_short: 460mm,
  max_boards: 80000,
  min_pitch: 0.35mm,
  min_ball_pitch: 0.3mm,
  min_chip: 0.4mm,
  fiducials: 3,
}

/// PCBWay's assembly. It publishes no distances between parts and asks for the board before it says more.
let PcbwayAssembly = AssemblyService {
  name: "PCBWay assembly",
  by: Pcbway,
  double_sided: true,
  v_scores: true,
  copper_layers: [],
  min_thickness: None,
  max_thickness: None,
  min_side: 10mm,
  max_short: 250mm,
  max_long: 500mm,
  min_boards: 5,
  max_boards: None,
  min_pitch: 0.25mm,
  min_ball_pitch: 0.3mm,
  min_chip: 0.4mm,
  fiducials: 0,
  fiducial_to_edge: 3.85mm,
  part_gaps: [],
  part_to_edge: 0.5mm,
  part_to_break: 1mm,
  copper_to_break: 0.4mm,
  stencil: 0.1mm,
  min_area_ratio: 0.66,
  sources: {
    "double_sided": PcbwayAssemblyPage,
    "min_side": PcbwayAssemblyPage,
    "max_short": PcbwayAssemblyPage,
    "max_long": PcbwayAssemblyPage,
    "min_boards": PcbwayAssemblyPage,
    "min_pitch": PcbwayAssemblyPage,
    "min_ball_pitch": PcbwayAssemblyPage,
    "min_chip": PcbwayAssemblyPage,
    "copper_to_break": LimitSource { url: "https://www.pcbway.com/pcb_prototype/PCB_Panel_creation.html", read: 2026-12-28 },
    "stencil": LimitSource { url: "https://www.pcbway.com/pcb_prototype/SMT_stencil_and_Laser_Stencil.html", read: 2026-12-28 },
  },
}
