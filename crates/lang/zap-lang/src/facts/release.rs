//! What a release asks of the design (spec section 10.8), and what the design says of the market of its parts.

use std::collections::{BTreeMap, BTreeSet};

use super::super::program::Space;
use super::super::query::facts::Fact;
use super::super::query::fragment::Finding;
use super::super::query::value::Value;
use super::model;
use super::read::Read;
use super::shape::given;
use super::{Lowered, codes};
use zap_base::diag::{Severity, Span};
use zap_base::world::Date;
use zap_model::Path;

/// What a manufacturer says of the future of a part, as `std::design::MarketState`, from good to bad.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarketState {
    Active,
    Nrnd,
    /// The last day an order is taken.
    LastBuy(Date),
    Obsolete,
}

/// A `market(state, because: ..)` in force.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Market {
    pub subject: Path,
    pub state: MarketState,
    pub because: String,
    pub span: Span,
}

/// How far the data of a definition was checked, as `std::design::Verification`, from least to most.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verification {
    Imported,
    Checked,
    Verified { by: String, on: Date },
}

/// Where the limits of a part come from, as `std::design::Knowledge`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Knowledge {
    Unknown,
    /// The catalogue and the place in it.
    Catalogue(String),
    /// The place in the datasheet.
    Datasheet(String),
}

impl Knowledge {
    /// The word of the source for it.
    pub fn word(&self) -> &'static str {
        match self {
            Knowledge::Unknown => "unknown",
            Knowledge::Catalogue(_) => "catalogue",
            Knowledge::Datasheet(_) => "datasheet",
        }
    }

    pub fn source(&self) -> Option<&str> {
        match self {
            Knowledge::Unknown => None,
            Knowledge::Catalogue(source) | Knowledge::Datasheet(source) => {
                Some(source.as_str()).filter(|s| !s.is_empty())
            }
        }
    }

    /// From nothing to the datasheet.
    pub fn rank(&self) -> u8 {
        match self {
            Knowledge::Unknown => 0,
            Knowledge::Catalogue(_) => 1,
            Knowledge::Datasheet(_) => 2,
        }
    }
}

/// A `limits(..)` in force.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The part.
    pub subject: Path,
    pub known: Knowledge,
    pub span: Span,
}
/// What an [`Origin`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Definition {
    Part,
    /// The `package` module that the part names.
    Package,
}

/// A `provenance(..)` in force.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The part.
    pub subject: Path,
    pub of: Definition,
    pub source: String,
    pub id: String,
    pub url: String,
    pub licence: String,
    pub fetched: Date,
    pub hash: String,
    pub status: Verification,
    pub span: Span,
}

/// The instance a fact is about: the one it names, else the one that states it.
fn subject(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Option<usize> {
    match given(fact.value.field("subject")) {
        Some(named) => read.instance(at, named),
        None => Some(at),
    }
}

pub(super) fn markets(read: &Read<'_, '_>) -> Vec<Market> {
    let all = read.facts("design", "Market").filter_map(|(at, fact)| {
        let state = match read.data(fact.value.field("state")?)? {
            ("active", _) => MarketState::Active,
            ("nrnd", _) => MarketState::Nrnd,
            ("obsolete", _) => MarketState::Obsolete,
            ("last_buy", data) => match data.first()?.1.plain() {
                Value::Date(text) => MarketState::LastBuy(Date::parse(text).ok()?),
                _ => return None,
            },
            _ => return None,
        };
        Some(Market {
            subject: read.path_of(subject(read, at, fact)?),
            state,
            because: given(fact.value.field("because"))
                .and_then(model::text)
                .unwrap_or_default(),
            span: fact.loc.span(read.w.program),
        })
    });
    all.collect()
}

pub(super) fn limits(read: &Read<'_, '_>) -> Vec<Limits> {
    let all = read.facts("design", "PartLimits").filter_map(|(at, fact)| {
        let (word, data) = read.data(fact.value.field("known")?)?;
        let source = || data.first().and_then(|(_, v)| model::text(v)).unwrap_or_default();
        let known = match word {
            "unknown" => Knowledge::Unknown,
            "catalogue" => Knowledge::Catalogue(source()),
            "datasheet" => Knowledge::Datasheet(source()),
            _ => return None,
        };
        Some(Limits {
            subject: read.path_of(subject(read, at, fact)?),
            known,
            span: fact.loc.span(read.w.program),
        })
    });
    all.collect()
}
fn origin(read: &Read<'_, '_>, subject: Path, of: Definition, fact: &Fact) -> Option<Origin> {
    let word = |name| fact.value.field(name).and_then(model::text);
    let day = |text: String| Date::parse(&text).ok();
    let status = match read.data(fact.value.field("status")?)? {
        ("imported", _) => Verification::Imported,
        ("checked", _) => Verification::Checked,
        ("verified", data) => {
            let part = |name| {
                let found = data.iter().find(|(n, _)| n.as_deref() == Some(name));
                found.and_then(|(_, v)| model::text(v))
            };
            Verification::Verified {
                by: part("by")?,
                on: day(part("on")?)?,
            }
        }
        _ => return None,
    };
    Some(Origin {
        subject,
        of,
        source: word("source")?,
        id: word("id")?,
        url: word("url")?,
        licence: word("licence")?,
        fetched: day(word("fetched")?)?,
        hash: word("hash")?,
        status,
        span: fact.loc.span(read.w.program),
    })
}

/// What parts and their `package` modules say of where they come from, by part.
pub(super) fn origins(read: &Read<'_, '_>) -> Vec<Origin> {
    let stated = read.facts("design", "Provenance").filter_map(|(at, fact)| {
        let subject = read.path_of(subject(read, at, fact)?);
        origin(read, subject, Definition::Part, fact)
    });
    let mut all: Vec<Origin> = stated.collect();
    if let Some(def) = read.w.program.std_def("design", Space::Value, "Provenance") {
        for at in 0..read.design.instances.len() {
            let Some(pattern) = super::mech::pattern(read, at) else {
                continue;
            };
            let facts = pattern.facts.iter().filter(|fact| fact.value.def == def);
            all.extend(facts.filter_map(|fact| origin(read, read.path_of(at), Definition::Package, fact)));
        }
    }
    all.sort_by(|a, b| (&a.subject, a.of).cmp(&(&b.subject, b.of)));
    all
}

/// `release.maturity` and `release.unstated` of a context with `release: true`.
pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let released = given(read.design.context.value("release"));
    if !matches!(released, Some(Value::Bool(true))) {
        return;
    }
    let stated_by = read.design.context.field("release").and_then(|f| f.loc);
    let is_fitted = |at: usize| read.design.instances.get(at).is_some_and(|i| i.fitted);
    let mut said: BTreeSet<usize> = BTreeSet::new();
    for (at, fact) in read.facts("design", "Maturity") {
        let Some(of) = subject(read, at, fact) else {
            continue;
        };
        said.insert(of);
        let state = fact.value.field("state").and_then(|v| read.variant(v));
        let is = match state {
            Some("draft") => "a draft",
            Some("obsolete") => "obsolete",
            _ => continue,
        };
        if !is_fitted(of) {
            continue;
        }
        let path = read.path_of(of);
        let name = match path.is_root() {
            true => "the design".to_owned(),
            false => format!("`{path}`"),
        };
        let mut finding = Finding::error(
            codes::RELEASE_MATURITY,
            fact.loc,
            format!("{name} is {is}, and this context makes a release"),
        )
        .with_hint("finish and check it, then state `maturity(released)`; or take another part");
        if let Some(loc) = stated_by {
            finding = finding.with_label(loc, "the release");
        }
        out.found(read, of, finding);
    }
    // One word about a component or a design is enough, whichever of its instances it is about.
    let mut open: BTreeMap<&str, bool> = BTreeMap::new();
    for (at, instance) in read.design.instances.iter().enumerate() {
        let of = instance.fragment.module;
        let is_ours = !read.w.program.is_std(read.w.program.def(of).file);
        if is_ours && instance.fitted && (at == 0 || read.is_component(at)) {
            *open.entry(read.w.name(of)).or_default() |= said.contains(&at);
        }
    }
    let open: Vec<String> = open
        .iter()
        .filter(|(_, is_said)| !**is_said)
        .map(|(name, _)| format!("`{name}`"))
        .collect();
    if let Some(loc) = stated_by.filter(|_| !open.is_empty()) {
        let message = format!("nobody says whether these are released: {}", open.join(", "));
        let finding = Finding::error(codes::RELEASE_UNSTATED, loc, message).with_severity(Severity::Info);
        out.found(
            read,
            0,
            finding.with_hint("state `maturity(released)` or `maturity(draft)` in each"),
        );
    }
}
