//! Supply (`docs/06-production.typ`, `docs/05-parts.typ`): what the market offers for a part, frozen
//! as a dated snapshot in the project, and the lock file that pins each instance's part against it. Pure:
//! no I/O, no clock; files come and go as text, the date is an argument.
//!
//! ```text
//! snapshot  Snapshot::from_json / to_json     supply/<date>.json: part number → offers
//! layers    Supply::layered(vec![Layer ..])   the snapshots of a context's `supply`, first layer first
//! import    import::jlcpcb_private / shelf    a CSV somebody has as the snapshot of a layer
//! port      SupplySource, fetch(..)           distributor adapters live outside (`zap::cli`: JLCPCB)
//! pinned    SelectSolver                      zap.lock/select: part, values, package, footprint, offer per item
//! check     check(&design, &lock, ..)         `lock.stale`, `lock.violated` diagnostics
//!           moved_stale(&design, pinned)       `moved.stale`: a `moved` nothing needs; keys follow moves
//! merge     merge(base, ours, theirs)         `parts.toml` of two branches; conflicts stay open for `zap lock`
//! bom       priced(&lock, &supply, boards)    MPN, SKU, unit and extended price per line
//! select    Demand, Selector, resolve          whole-design selection, verified drop-in alternates
//! ```
//!
//! The compiler never fetches: `zap supply fetch` runs the adapters and writes a snapshot, `zap lock` reads
//! the newest snapshot and writes `zap.lock`, and everything downstream reads the lock.

pub mod bom;
pub mod error;
pub mod import;
pub mod layers;
pub mod lock;
pub mod merge;
pub mod pinned;
pub mod select;
pub mod snapshot;
pub mod source;
pub mod wanted;

pub use bom::{PRICED_CSV_HEADER, PricedLine, priced, priced_apart, priced_csv, supply_of, totals};
pub use error::SupplyError;
pub use layers::{Draw, Layer, LayerKind, LayerName, OfferId, SUPPLY_DIR, Supply, Taken};
pub use lock::{
    LOCK_VERSION, Lock, LockSupply, Locked, LockedAlternate, LockedOffer, LockedPart, PartOrigin, STALE,
    Substitute, UNRATED, VIOLATED, check, moved_stale,
};
pub use select::{
    Assigned, Assignment, Breakdown, Change, ChangeClass, Choice, Demand, Greedy, Line, LineCandidate,
    Narrowed, Profile, Purchase, Ranked, Resolved, SelectInput, Selector, Verifier,
};
pub use snapshot::{
    Lifecycle, Offer, PriceBreak, SNAPSHOT_VERSION, Snapshot, mpn_matches, same_manufacturer,
};
pub use source::{FetchReport, SnapshotSource, SupplySource, fetch};
/// Prices are exact decimals.
pub use zap_base::num::Decimal;
