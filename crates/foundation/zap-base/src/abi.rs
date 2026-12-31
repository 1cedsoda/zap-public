//! The values that cross the boundary to a WebAssembly module (spec section 6.7, ABI version 1): the host encodes the
//! arguments and decodes the result, the guest (`zap-guest`) does the reverse, both with this code.
//!
//! - [`Cbor`]: the data model, with the one encoding of each value ([`Cbor::to_bytes`]) and a reader that accepts only
//!   that encoding ([`Cbor::from_bytes`]). So equal values are equal bytes, and a result can be compared by its hash.
//! - [`Encode`] and [`Decode`]: the encoding of the plain types. It does not describe itself: `[lo, hi]` is an
//!   approximate number or a point, depending on the type the reader expects.
//! - [`Curve`], [`Region`], [`Solid`]: geometry as plain data; [`Fragment`]: what a module returns.
//!
//! Reading never trusts its input: a malformed text is an [`AbiError`], and memory use is bounded by its length.

mod cbor;
mod error;
mod fragment;
mod geometry;
mod value;

pub use cbor::{Cbor, Int, MAX_DEPTH};
pub use error::{AbiError, AbiErrorKind};
pub use fragment::{Fact, Fragment};
pub use geometry::{Along, Curve, Point3, Region, Segment, Solid};
pub use value::{Decode, Encode, Quantity, Variant, VariantData, record_fields};

/// The version `zap_abi_version` returns.
pub const VERSION: i32 = 1;
/// The export that names the version, `() -> i32`.
pub const VERSION_EXPORT: &str = "zap_abi_version";
/// The export of the memory that input and output are copied to and from.
pub const MEMORY_EXPORT: &str = "memory";
/// The module both imports belong to.
pub const IMPORT_MODULE: &str = "zap_abi";
/// `(ptr: i32) -> ()`: copies the input to `ptr`.
pub const READ_INPUT: &str = "read_input";
/// `(ptr: i32, len: i32) -> ()`: takes the output; called once.
pub const WRITE_OUTPUT: &str = "write_output";
/// The result of a function whose output is the encoded value.
pub const OK: i32 = 0;
/// The result of a function whose output is a UTF-8 message about what is wrong.
pub const FAILED: i32 = 1;

#[cfg(test)]
mod tests;
