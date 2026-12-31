//! The dependencies of a project as pinned storage (docs/19, "Dependency management"): `zap.lock/packages.toml` with
//! the commit and the content hash of every package, and where the locked content is found: in `vendor/` of the
//! project, else in the cache of the machine. Pure over [`Disk`]; who fetches and writes is the application.
//!
//! - [`PackagePins`]: the pin file, and its merge under Git.
//! - [`Shelf`]: finds a locked package and verifies all of it before anything of it is read.
//! - [`resolve`]: makes the pins anew (`zap deps update`) or fetches what they name (`zap deps fetch`).

mod pins;
mod resolve;
mod shelf;
#[cfg(test)]
mod tests;

pub use pins::{PACKAGES_FILE, PackagePin, PackagePins, PinsError, PinsErrorKind, StdPin};
pub use resolve::{Failure, Mode, Resolved, resolve};
pub use shelf::{PackageCache, Shelf, VENDOR_DIR, read_package, read_stored};

pub(crate) use resolve::std_pin;
pub(crate) use shelf::{Ask, Held, Supply};
