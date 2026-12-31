/// Facts about a design that no single facet owns: purposes, obligations, waivers, notes, tasks, designators.
/// Their facet is `any`, so they are allowed in every file of a module.

use std::units::*
use std::i18n::Text

fact(any) struct Purpose { part: Instance, meaning: Meaning }
fact(any) struct Obligation { subject: Subject, by: Meaning }
fact(any) struct Waiver {
  code: String, at: Option<Set<Subject>>, within: Option<Region>, min: Option<Length>, because: String,
  by: Option<String>, until: Option<Date>,
}
fact(any) struct Note { at: Subject, text: Text }
fact(any) struct Todo { at: Subject, text: Text, who: Option<String>, due: Option<Date> }
fact(any) struct Designation { part: Instance, text: String, role: Role }
fact(any) struct Maturity { state: MaturityState, subject: Option<Instance> }
fact(any) struct Market { state: MarketState, subject: Option<Instance>, because: String }
fact(any) struct Provenance {
  source: String, id: String, url: String, licence: String, fetched: Date, hash: String, status: Verification,
  subject: Option<Instance>,
}
  fact(any) struct PartLimits { known: Knowledge, subject: Option<Instance> }
fact(any) struct Allowance { subject: Instance, class: ChangeClass }

enum Role { print, assembly }
/// What may change against the release named by `Context.base`, from least to most.
enum ChangeClass { Frozen, Sourcing, Value, Geometry, Structural }
/// How far a part or a design of ours is.
enum MaturityState { draft, released, obsolete }
/// What the manufacturer says of the future of a part. `nrnd` is "not recommended for new designs", `last_buy` the last day
/// an order is taken.
enum MarketState { active, nrnd, last_buy(Date), obsolete }
/// How far the data of a part was checked: taken over as it was, its pins and pads compared with each other by a program,
/// or compared with the datasheet by a person.
enum Verification { imported, checked, verified { by: String, on: Date } }
/// Where the limits of a part come from, that is what its pins bear and need: nobody stated them, or they stand in a
/// catalogue or in the datasheet, with the place there.
enum Knowledge { unknown, catalogue(String), datasheet(String) }

/// States what `part` is for. The purpose's arguments are checked against the part's connections.
fn purpose(part: Instance, key meaning: Meaning) -> Purpose { Purpose { part, meaning } }

/// The subject needs a part or a meaning that satisfies `by` (used in the body of a meaning).
fn needs(subject: Subject, key by: Meaning) -> Obligation { Obligation { subject, by } }

/// Suppresses the findings of `code` at or below `at` (without it: in the whole instance), with a reason.
fn waive(
  code: String, key at: Option<Set<Subject>> = None, within: Option<Region> = None, min: Option<Length> = None,
  because: String, by: Option<String> = None, until: Option<Date> = None,
) -> Waiver {
  Waiver { code, at, within, min, because, by, until }
}

fn note(at: Subject, text: Text) -> Note { Note { at, text } }
fn todo(at: Subject, text: Text, who: Option<String> = None, due: Option<Date> = None) -> Todo {
  Todo { at, text, who, due }
}

/// Fixes one designator while this module is the numbering scope.
fn designate(part: Instance, text: String, key role: Role = print) -> Designation { Designation { part, text, role } }

/// How far `at` is, without it the module or component that states it. A context with `release: true` takes nothing that is
/// a draft or obsolete.
fn maturity(state: MaturityState, key at: Option<Instance> = None) -> Maturity { Maturity { state, subject: at } }

/// What the manufacturer says of the part in its datasheet or a notice, which `because` names. The supply data may know
/// more; the worse of the two counts.
fn market(state: MarketState, key at: Option<Instance> = None, because: String) -> Market {
  Market { state, subject: at, because }
}

/// Where the definition that states it was taken from: the library `source` and the name `id` in it, its address, its
/// licence, the day, and the SHA-256 of the file it was made from. In a component it is about the part, in a `package` or
/// `symbol` module about that. A release takes nothing that is `imported`.
fn provenance(
  key source: String, id: String, url: String, licence: String, fetched: Date, hash: String,
  status: Verification = imported, at: Option<Instance> = None,
) -> Provenance {
  Provenance { source, id, url, licence, fetched, hash, status, subject: at }
}

/// Where the limits of the part `at`, without it of the component that states it, come from. The limits themselves are its
/// `require` and `provide`. A supply pin of which they say nothing is told, and no release takes it.
fn limits(known: Knowledge, key at: Option<Instance> = None) -> PartLimits { PartLimits { known, subject: at } }
/// Narrows what may change below `subject`; the strictest class that applies wins.
fn allow(subject: Instance, class: ChangeClass) -> Allowance { Allowance { subject, class } }
