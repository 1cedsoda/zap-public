//! Identity across sources. Keys are normalized by versioned rules ([`NORMALIZE_VERSION`]); a key that is
//! known resolves to its identity, a near miss becomes a [`zs_store::Candidate`] with advice, never a silent
//! merge. Series grammars make intensional identities: one series names every member it admits.

mod grammar;
mod maker;
mod name;
mod normalize;
mod outline;
mod resolve;
mod sibling;

pub use grammar::{Grammar, GrammarError};
pub use maker::maker_package;
pub use name::{PackageName, Stated};
pub use normalize::{NORMALIZE_VERSION, base_mpn, manufacturer_slug, mpn};
pub use outline::{
    Family, Numbering, OUTLINE, Outline, PACKAGE_NAME, Resolved, family_words, known_outlines,
    migrate_package_key, resolve_name,
};
pub use resolve::{Resolution, mpn_key, resolve};
pub use sibling::sibling_rejections;

#[cfg(test)]
mod tests;
