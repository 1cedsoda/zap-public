//! Parts (`docs/05-parts.typ`): what identifies a manufacturer part, families that generate the
//! parts of a manufacturer series from its numbering scheme, the E series they are made in, and the
//! selection of candidates that satisfy an instance's requirement. Pure: no I/O, deterministic.
//!
//! ```text
//! part        PartId::of(&design, &path)          a curated part's `part: PartId` (std::parts)
//! series      Series::E96.values(min, max)        IEC 60063 preferred numbers
//! family      Family::read(text)                  passives as data: sizes, grades, ratings, MPN scheme
//! series      `series/*.toml`                     the files of it, those that ship and those of a project
//! requirement Requirement::of(&design, &path)     an instance's narrowed fields, package and choices
//! select      select(&Catalog::standard(), &req)  candidates within the requirement, cheapest first
//! ```
//!
//! Curated ICs are Zap components in `std::parts` with their part, pin-to-pad map and specs; the pin map
//! is read by the board (`zap_geom::footprint::PinMap`).

pub mod eseries;
pub mod family;
pub mod part;
pub mod select;
pub mod series;

pub use eseries::Series;
pub use family::{Candidate, Dielectric, Family};
pub use part::{PADS_PARAM, PART_PARAM, PartId, Source};
pub use select::{Catalog, Check, Kind, OtherPackage, Requirement, Selection, Way, package_key, select};
