//! The codes of the query core (spec section 17): what is wrong with values, structure, connections and fields.

use zap_base::diag::Code;

macro_rules! codes {
    ($($name:ident = $text:literal),* $(,)?) => {
        $(pub const $name: Code = Code($text);)*
        pub const ALL: &[Code] = &[$($name),*];
    };
}

codes! {
    BROADCAST_KEYS = "type.broadcast_keys",
    DUPLICATE_KEY = "collection.duplicate_key",
    INDEX_OUT_OF_RANGE = "collection.index_out_of_range",
    UNKNOWN_KEY = "collection.unknown_key",
    UNITS_NO_RATE = "units.no_rate",
    RANGE_INVALID = "range.invalid",
    RANGE_NO_NOMINAL = "range.no_nominal",
    FIELD_EMPTY = "field.empty",
    FIELD_PREFER_OUTSIDE = "field.prefer_outside",
    PHASE_TOO_LATE = "phase.too_late",
    PHASE_UNSETTLED = "phase.unsettled",
    SETTLE_UNCONVERGED = "settle.unconverged",
    ASSERT_FAILED = "assert.failed",
    ASSERT_UNDECIDED = "assert.undecided",
    GUARD_UNDECIDED = "guard.undecided",
    AMBIENT_UNBOUND = "ambient.unbound",
    NET_MERGED = "net.merged",
    CONNECT_KIND_MISMATCH = "connect.kind_mismatch",
    CONNECT_UNMATCHED = "connect.unmatched",
    CONNECT_NO_WAY = "connect.no_way",
    CONNECT_CHAIN_END = "connect.chain_end",
    NOT_EXACT = "type.not_exact",
    GEOM_INVALID = "geom.invalid",
    GEOM_ROUNDED = "geom.rounded",
    SOLVE_CONFLICT = "solve.conflict",
    SOLVE_NO_CONVERGENCE = "solve.no_convergence",
    SOLVE_UNSUPPORTED = "solve.unsupported",
    SOLVE_INVALID_RESULT = "solve.invalid_result",
    IMPORT_MISSING = "import.missing",
        IMPORT_UNREADABLE = "import.unreadable",
        IMPORT_INCOMPLETE = "import.incomplete",

    CONNECT_NC_CONNECTED = "connect.nc_connected",
    CONNECT_PORT_UNUSED = "connect.port_unused",
    CONNECT_REST_HIDES = "connect.rest_hides",
    MEANING_EXCLUSIVE = "meaning.exclusive",
    MEANING_PAIRING = "meaning.pairing",
    ASSIGN_UNSATISFIABLE = "assign.unsatisfiable",
    ASSIGN_NOT_OFFERED = "assign.not_offered",
    GEN_DUPLICATE_PATH = "gen.duplicate_path",
    NODE_MISSING = "node.missing",
    EVAL_BUDGET = "eval.budget",
    WASM_MISSING = "wasm.missing",
    WASM_UNTRUSTED = "wasm.untrusted",
    WASM_IMPORT = "wasm.import",
    WASM_ERROR = "wasm.error",
    WASM_HOST = "wasm.host",
    PATCH_NO_TARGET = "patch.no_target",
    DEFAULT_AMBIGUOUS = "default.ambiguous",
    OVERRIDE_PORTS = "override.ports",
    OVERRIDE_DUPLICATE = "override.duplicate",
    LIBRARY_PINS = "library.pins",
    SUBSTITUTE_FIT = "substitute.fit",
    OVERRIDE_OUT = "override.out",
    OVERRIDE_DISCONNECT = "override.disconnect",
    SEALED_PATCH = "sealed.patch",
    TRANSFORM_UNMATCHED = "transform.unmatched",
    TRANSFORM_OVERLAP = "transform.overlap",
    MOVED_INVALID = "moved.invalid",
}
