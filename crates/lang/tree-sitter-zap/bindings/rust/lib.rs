//! The tree-sitter grammar of Zap (language 0.4) for editors and tools outside this repository. Our own editor and the
//! language server read `zap_syntax`; `tests/corpus.rs` keeps both in step.

use tree_sitter_language::LanguageFn;

#[expect(unsafe_code, reason = "the generated parser is C")]
mod ffi {
    unsafe extern "C" {
        pub fn tree_sitter_zap() -> *const ();
    }
}

/// The language, for `tree_sitter::Parser::set_language`.
#[expect(unsafe_code, reason = "a language function that tree-sitter generated")]
pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(ffi::tree_sitter_zap) };

pub const NODE_TYPES: &str = include_str!("../../src/node-types.json");
pub const HIGHLIGHTS_QUERY: &str = include_str!("../../queries/highlights.scm");
pub const INDENTS_QUERY: &str = include_str!("../../queries/indents.scm");
pub const FOLDS_QUERY: &str = include_str!("../../queries/folds.scm");
