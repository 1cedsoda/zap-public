//! Stable content hash for hashed references.

#[cfg(test)]
mod tests;
pub use zap_base::num::hash::fnv1a64;

/// The content of a hashed reference for `output`: `hash:` and 16 lower-case hex digits.
pub fn hash_ref(output: &str) -> String {
    format!("hash:{:016x}", fnv1a64(output.as_bytes()))
}
