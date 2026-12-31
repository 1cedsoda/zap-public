//! The codes of the facts of std (spec section 17): what is wrong with a layout, a drawing or an annotation.

use zap_base::diag::Code;

macro_rules! codes {
    ($($name:ident = $text:literal),* $(,)?) => {
        $(pub const $name: Code = Code($text);)*
        pub const ALL: &[Code] = &[$($name),*];
    };
}

codes! {
    FACT_DUPLICATE = "fact.duplicate",
    FACT_CONFLICT = "fact.conflict",
    LAYOUT_NO_BOARD = "layout.no_board",
    LAYOUT_REGION_OVERLAP = "layout.region_overlap",
    LAYOUT_KEEPOUT = "layout.keepout",
    LAYOUT_TRACK_PATH = "layout.track_path",
    LAYOUT_TUNE = "layout.tune",
    LAYOUT_GENERATED = "layout.generated",
    LAYOUT_TRACK_NET = "layout.track_net",
    LAYOUT_MIRROR = "layout.mirror",
    LAYOUT_RELATION = "layout.relation",
    LAYOUT_ROOM = "layout.room",
    LAYOUT_AREA = "layout.area",
    LAYOUT_LAYER = "layout.layer",
    LAYOUT_DIMENSION = "layout.dimension",
    LAYOUT_MIRROR_PAD = "layout.mirror_pad",
    SI_NO_PATH = "si.no_path",
    LAYER_ROLE = "layer.role",
    LAYER_REGION = "layer.region",
    FAB_STACKUP = "fab.stackup",
    // Reported by `zap_geom::stack` under the same names.
    STACK_LAMINATION = "stack.lamination",
    STACK_LAYER_MAP = "stack.layer_map",
    STACK_FLEX_CORE = "stack.flex_core",
    BEND_REGION = "bend.region",
    BEND_RADIUS = "bend.radius",
    BEND_CYCLE = "bend.cycle",
    BEND_KEEPOUT = "bend.keepout",
    BEND_UNKNOWN = "bend.unknown",
    PACKAGE_PAD = "package.pad",
    PACKAGE_PAD_UNNAMED = "package.pad_unnamed",
    PACKAGE_STATEMENT = "package.statement",
    SYMBOL_PIN = "symbol.pin",
    SCH_INVALID = "sch.invalid",
    SCH_WIRE_NET = "sch.wire_net",
    SCH_LABEL_AMBIGUOUS = "sch.label_ambiguous",
    RELEASE_MATURITY = "release.maturity",
    RELEASE_UNSTATED = "release.unstated",
    QUOTE_NO_QUANTITY = "quote.no_quantity",
    STAGE_UNASSIGNED = "stage.unassigned",
    STAGE_DOUBLE = "stage.double",
    STAGE_TARGET = "stage.target",
    STAGE_SERVICE = "stage.service",
    WAIVE_UNUSED = "waive.unused",
    WAIVE_EXPIRED = "waive.expired",
    MECH_UNPLACED = "mech.unplaced",
}
