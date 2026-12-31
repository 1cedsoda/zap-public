//! The guest side of `extern module` and `extern fn` (spec section 6.7): writing a WebAssembly module in Rust.
//!
//! ```ignore
//! use zap_guest::{Fact, Fragment, Quantity, exports, record};
//!
//! record! {
//!     pub struct Pads { count: u32, pitch: Quantity }
//! }
//!
//! exports! {
//!     /// `extern module Comb(pads: Pads) -> [layout] from wasm(..) { port a: Net }`
//!     fn Comb(pads: Pads) -> Fragment {
//!         if pads.count == 0 {
//!             return Err("a comb needs a pad".to_owned());
//!         }
//!         Ok(Fragment::default().fact(Fact::new("Copper").field("net", "a")))
//!     }
//! }
//! ```
//!
//! The crate is a `cdylib` built with `cargo build --release --target wasm32-unknown-unknown`. The names and
//! parameters are those of the declaration in Zap; the host passes every parameter, defaults included. There is no
//! clock, no randomness, no file and no thread: `std` compiles, but what needs an operating system fails.
//! Elementary functions come from [`num::math`], so a native test gives the numbers of the module.

mod macros;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub mod runtime;

pub use zap_base::abi::{
    AbiError, Along, Cbor, Curve, Decode, Encode, Fact, Fragment, Int, Point3, Quantity, Region, Segment,
    Solid, VERSION, Variant, VariantData, record_fields,
};
pub use zap_base::num;

/// For the macros: the next of the values [`record_fields`] found.
#[doc(hidden)]
pub fn next_field<'a, T: Decode>(
    values: &mut impl Iterator<Item = &'a Cbor>,
    name: &str,
) -> Result<T, AbiError> {
    match values.next() {
        Some(value) => T::decode(value).map_err(|e| e.within(name)),
        None => Err(AbiError::mismatch(name.to_owned(), "a value", "none")),
    }
}

/// For the macros: the data of a variant with names.
#[doc(hidden)]
pub fn named_data<'a>(data: &'a VariantData, names: &[&str]) -> Result<Vec<&'a Cbor>, AbiError> {
    match data {
        VariantData::Named(fields) => record_fields(fields, names),
        _ => Err(AbiError::mismatch(String::new(), "data by name", "other data")),
    }
}

/// For the macros: the data of a variant without names.
#[doc(hidden)]
pub fn positional_data(data: &VariantData, len: usize) -> Result<&[Cbor], AbiError> {
    match data {
        VariantData::Positional(items) if items.len() == len => Ok(items),
        _ => Err(AbiError::mismatch(
            String::new(),
            "data by position",
            "other data",
        )),
    }
}

#[cfg(test)]
mod tests;
