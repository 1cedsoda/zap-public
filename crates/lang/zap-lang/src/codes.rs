//! The codes the front end reports (spec section 17). Everything else is found later: by the query core, the
//! facts and the rules.

use zap_base::diag::Code;

macro_rules! codes {
    ($($name:ident = $text:literal),* $(,)?) => {
        $(pub const $name: Code = Code($text);)*
        /// Every code below; the `syntax.*` codes come from `zap_syntax`.
        pub const ALL: &[Code] = &[$($name),*];
    };
}

codes! {
    STMT_NO_EFFECT = "stmt.no_effect",
    STMT_CODE_ONLY = "stmt.code_only",
    NAME_UNRESOLVED = "name.unresolved",
    NAME_DUPLICATE = "name.duplicate",
    NAME_AMBIGUOUS = "name.ambiguous",
    NAME_IMPORT_CYCLE = "name.import_cycle",
    TYPE_MISMATCH = "type.mismatch",
    TYPE_UNKNOWN_MEMBER = "type.unknown_member",
    TYPE_UNKNOWN_FIELD = "type.unknown_field",
    TYPE_MISSING_FIELD = "type.missing_field",
    UNITS_UNKNOWN = "units.unknown",
    UNITS_AMBIGUOUS = "units.ambiguous",
    UNITS_MISMATCH = "units.mismatch",
    MATCH_NON_EXHAUSTIVE = "match.non_exhaustive",
    MATCH_UNREACHABLE = "match.unreachable",
    KIND_UNKNOWN = "kind.unknown",
    KIND_PROPERTY = "kind.property",
    KIND_FACET = "kind.facet",
    KIND_BODY = "kind.body",
    KIND_SUBJECT = "kind.subject",
    KIND_COMPONENT_CHILDREN = "kind.component_children",
    KIND_SIGNATURE = "kind.signature",
    ELAB_CYCLE = "elab.cycle",
    ELAB_ANONYMOUS_INSTANCE = "elab.anonymous_instance",
    ELAB_POSITIONAL_ARG = "elab.positional_arg",
    ELAB_UNKNOWN_ARG = "elab.unknown_arg",
    ELAB_MISSING_ARG = "elab.missing_arg",
    PARAM_PRESET = "param.preset",
    PURITY_OUTER_READ = "purity.outer_read",
    CONNECT_KIND_MISMATCH = "connect.kind_mismatch",
    CONNECT_NO_WAY = "connect.no_way",
    CONNECT_CHAIN_END = "connect.chain_end",
    MEANING_UNKNOWN = "meaning.unknown",
    FACET_FILE = "facet.file",
    FACET_NO_MODULE = "facet.no_module",
    EVAL_RECURSION = "eval.recursion",
    EXTERN_KERNEL = "extern.kernel",
    I18N_DUPLICATE_KEY = "i18n.duplicate_key",
    I18N_PLACEHOLDER = "i18n.placeholder",
    I18N_UNKNOWN_KEY = "i18n.unknown_key",
    I18N_UNTRANSLATED = "i18n.untranslated",
}

/// Whether the front end reports `code`, always and completely: a later phase never reports it again.
pub fn is_owned(code: &str) -> bool {
    code.starts_with("syntax.") || ALL.iter().any(|c| c.as_str() == code)
}
