//! The Rust front end of Zap: a typed builder that writes a design as Zap source and compiles it with the
//! same query core as `zap check` ([`crate::query`]), and the planned API of compiled code
//! components (`docs/03-language.typ`, "Two tiers" and "Every component is a pure function").
//!
//! The SDK is no second elaborator. It never applies a statement, builds a network or
//! resolves a field: it spells statements ([`Q`], [`Req`], [`Pref`], [`Rel`]) and definitions as Zap, so a
//! design built in Rust and the same design written by hand compile to the same result, with the same
//! diagnostics, and every rule of the language (overrides, rounds, guards, origins) applies to both.
//!
//! # Overview
//!
//! ```text
//! quantities   kohm(10).tol(pct(1)), volt(3).to(volt(5.5)), at_most(mamp(500)), qty(10, "kOhm")
//! statements   Req (a value with an optional reason: .because(..)), Pref (prefer ..)
//! kinds        Kind::voltage().nonnegative().defaults_to(mvolt(300))
//! definitions  interface("Power").net("vcc").field(..), part("R").pin("a").param(..), block("Div").body(..)
//! relations    Rel::sum / difference / linear / product / quotient / scale / monomial / min / max / le / ge
//! bodies       Fragment::new().inst(..).connect(..).must(..).relate(..)       (trait Statements)
//! designs      DesignBuilder::new("Top").component(..).inst(..) -> source() / resolve()
//! code         Params + ComponentFn<P> = fn(P) -> Result<Fragment>; Statements::place runs one
//! ```
//!
//! Paths are text in the form paths print (`div.r_hi.value`, `led[3].a`, `ch[A].d`) or
//! [`zap_model::Path`] values, relative to the body the statement is in.
//! [`DesignBuilder::source`] writes the module; [`DesignBuilder::resolve`] compiles it with the standard
//! library modules it imports and returns a [`Resolved`] design: the compiler's result, narrowed values by
//! path ([`Resolved::interval`], [`Resolved::field`] with every bound and origin), the diagnostics
//! ([`Resolved::render`] shows them against the generated source).
//!
//! # Errors and diagnostics
//!
//! [`SdkError`] is misuse of the API: a path that does not parse, an unknown unit, a parameter a code
//! component cannot read. Builders stay fluent and report the first misuse when the source is written. A
//! mistake in the design itself is a [`zap_base::diag::Diagnostic`] of the result, as for written source.
//!
//! # Code components
//!
//! A code component is a pure function from typed parameters to a fragment: [`ComponentFn<P>`] with
//! `P: `[`Params`]. The parameters cross the boundary in plain form ([`ParamValues`]); [`run`] converts them
//! there and back, as the WebAssembly host will, so a component sees nothing but its declaration.
//! [`Statements::place`] runs it and writes its declaration with the fragment as a component of its own.

mod def;
mod design;
mod error;
mod fragment;
mod path;
mod quantity;
mod relation;
mod statement;

pub use def::{ComponentBuilder, InterfaceBuilder, array, block, iface, interface, keyed, net, part};
pub use design::{DESIGN_FILE, DesignBuilder, Resolved};
pub use error::SdkError;
pub use fragment::{
    ComponentFn, Fragment, ParamValues, Params, Statements, param_int, param_q, param_value, run,
};
pub use path::{PathArg, atom, key, path};
pub use quantity::{IntoNumber, Number, Q, Ratio, any, at_least, at_most, num, one_of, pct, ppm, qty, ratio};
pub use relation::Rel;
pub use statement::{Kind, Pref, Req};

/// Unit helpers (`kohm(10)`, `mamp(500)`), kept out of the crate root so they do not collide with names in
/// user code; [`prelude`] re-exports them.
pub mod units {
    pub use crate::sdk::quantity::{
        amp, farad, ghz, henry, hz, kelvin, khz, kohm, kvolt, mamp, megohm, meter, mh, mhz, milliohm, mm, ms,
        mvolt, mwatt, namp, nf, nh, ns, ohm, pf, sec, uamp, uf, uh, um, us, uvolt, uwatt, volt, watt,
    };
}

/// Everything a design or a code component needs, in one import.
pub mod prelude {
    pub use crate::sdk::units::*;
    pub use crate::sdk::{
        ComponentBuilder, ComponentFn, DesignBuilder, Fragment, InterfaceBuilder, IntoNumber, Kind,
        ParamValues, Params, PathArg, Pref, Q, Ratio, Rel, Req, Resolved, SdkError, Statements, any, array,
        at_least, at_most, atom, block, iface, interface, key, keyed, net, num, one_of, param_int, param_q,
        param_value, part, path, pct, ppm, qty, ratio, run,
    };
    pub use zap_base::units::Dim;
    pub use zap_model::field::{OriginKind, ValueSet};
    pub use zap_model::{Key, Path, PortType};
}
