//! What is known of the life of the parts at their manufacturers, from the supply data and from what the source quotes of
//! a datasheet (`market(..)`), and what a release asks of the data of its parts (spec section 10.8).

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::world::Date;
use zap_io::gerber::bom::{Markets, PartName};
use zap_lang::facts::release::{Definition, MarketState, Origin, Verification};
use zap_model::Path;
use zap_solvers::parts::{PartId, Source};
use zap_solvers::supply::{Lifecycle, Supply};

use crate::Build;

/// A part that can no longer be ordered from its manufacturer (error in a release, else warning).
pub const MARKET_OBSOLETE: Code = Code("market.obsolete");
/// A part the manufacturer will stop making, or does not want in new designs (warning).
pub const MARKET_NRND: Code = Code("market.nrnd");
/// Parts whose life nobody knows (information, in the verdict alone).
pub const MARKET_UNKNOWN: Code = Code("market.unknown");
/// Parts in a release whose data nobody has checked (error).
pub const RELEASE_UNVERIFIED: Code = Code("release.unverified");

/// What is known of the life of one part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Market {
    /// The worst that anybody says; never `Unknown`.
    pub state: Lifecycle,
    /// The last day an order is taken.
    pub until: Option<Date>,
    /// Who says so: a distributor, or the reason in the source.
    pub by: String,
}

impl Market {
    /// `active`, `last orders until 2027-03-01`.
    pub fn text(&self) -> String {
        match (self.state, &self.until) {
            (Lifecycle::Active, _) => "active".to_owned(),
            (Lifecycle::Nrnd, _) => "not recommended for new designs".to_owned(),
            (Lifecycle::LastTimeBuy, Some(day)) => format!("last orders until {day}"),
            (Lifecycle::LastTimeBuy, None) => "last orders".to_owned(),
            (Lifecycle::Obsolete, _) => "obsolete".to_owned(),
            (Lifecycle::Unknown, _) => "unknown".to_owned(),
        }
    }
}

/// What is known of the parts of a design, once it was asked.
#[derive(Debug, Default)]
pub(crate) struct Known {
    markets: BTreeMap<String, Market>,
    texts: Markets,
}

impl Build {
    /// What is known of the life of each part that is bought, by instance path.
    pub fn markets(&self) -> &BTreeMap<String, Market> {
        &self.known_markets().markets
    }

    /// [`Build::markets`] as the parts list has it.
    pub(crate) fn market_texts(&self) -> &Markets {
        &self.known_markets().texts
    }

    fn known_markets(&self) -> &Known {
        self.markets.get_or_init(|| {
            let mut markets = BTreeMap::new();
            // Offers of the snapshot the parts were chosen from; without a choice, of the newest.
            let newest;
            let supply: Option<&Supply> = match self.selection() {
                Some(Ok(selection)) => Some(&selection.supply),
                _ => {
                    newest = self.context_supply().map(|(supply, _)| supply);
                    newest.as_ref()
                }
            };
            for (path, part) in self.bought_parts() {
                if let Some(market) = self.market_of(&path, &part, supply) {
                    markets.insert(path.to_string(), market);
                }
            }
            let texts = markets.iter().map(|(path, m)| (path.clone(), m.text())).collect();
            Known { markets, texts }
        })
    }

    /// The fitted parts that have a number to buy them by.
    fn bought_parts(&self) -> Vec<(Path, PartName)> {
        let design = &self.elaborated().design;
        let parts = design.instances().iter().filter(|(path, i)| {
            design.is_fitted(path) && design.component(&i.def).is_some_and(|def| def.part)
        });
        parts
            .filter_map(|(path, _)| Some((path.clone(), self.bought(path)?)))
            .collect()
    }

    fn market_of(&self, path: &Path, part: &PartName, supply: Option<&Supply>) -> Option<Market> {
        let offered = supply.and_then(|s| s.lifecycle(&part.manufacturer, &part.mpn));
        let offered = offered.map(|(state, by)| Market {
            state,
            until: None,
            by: by.to_owned(),
        });
        let production = self.production();
        let today = production.and_then(|p| p.date).or_else(|| self.date());
        let stated = production.into_iter().flat_map(|p| &p.markets);
        let stated = stated.filter(|m| m.subject == *path).map(|m| {
            let (state, until) = match m.state {
                MarketState::Active => (Lifecycle::Active, None),
                MarketState::Nrnd => (Lifecycle::Nrnd, None),
                MarketState::Obsolete => (Lifecycle::Obsolete, None),
                MarketState::LastBuy(day) => match today.is_some_and(|today| day < today) {
                    true => (Lifecycle::Obsolete, Some(day)),
                    false => (Lifecycle::LastTimeBuy, Some(day)),
                },
            };
            Market {
                state,
                until,
                by: m.because.clone(),
            }
        });
        // Of two that say the same, the one that knows the day.
        stated.chain(offered).max_by_key(|m| (m.state, m.until.is_some()))
    }

    /// `market.obsolete` and `market.nrnd`, once for each part number.
    pub(crate) fn market_findings(&self) -> Vec<Diagnostic> {
        let design = &self.elaborated().design;
        let mut of: BTreeMap<PartName, (&Market, Vec<Path>)> = BTreeMap::new();
        for (path, part) in self.bought_parts() {
            let Some(market) = self.markets().get(&path.to_string()) else {
                continue;
            };
            let (worst, paths) = of.entry(part).or_insert((market, Vec::new()));
            if market.state > worst.state {
                *worst = market;
            }
            paths.push(path);
        }
        let is_release = self.production().is_some_and(|p| p.release);
        let finding =
            |(part, (market, paths)): (PartName, (&Market, Vec<Path>))| {
                let first = paths.first()?;
                let names: Vec<String> = paths.iter().map(|p| format!("`{p}`")).collect();
                let is = match market.state {
                    Lifecycle::Obsolete => "is obsolete".to_owned(),
                    Lifecycle::Nrnd => "is not recommended for new designs".to_owned(),
                    Lifecycle::LastTimeBuy => market.until.as_ref().map_or_else(
                        || "can be ordered for the last time".to_owned(),
                        |day| format!("can be ordered until {day} and no longer"),
                    ),
                    Lifecycle::Active | Lifecycle::Unknown => return None,
                };
                let message = format!("{part} {is} ({}): {}", market.by, names.join(", "));
                let at = design.instance(first).map_or(Span::DETACHED, |i| i.span);
                let found = match (market.state, is_release) {
                    (Lifecycle::Obsolete, true) => Diagnostic::error(MARKET_OBSOLETE, at, message),
                    (Lifecycle::Obsolete, false) => Diagnostic::warning(MARKET_OBSOLETE, at, message),
                    _ => Diagnostic::warning(MARKET_NRND, at, message),
                };
                Some(found.with_path(first.to_string()).with_hint(
                    "choose another part, or state a second source for it (`component .. for ..`)",
                ))
            };
        of.into_iter().filter_map(finding).collect()
    }

    /// `market.unknown`: the parts nobody says anything of, told once.
    pub(crate) fn unknown_markets(&self) -> Vec<Diagnostic> {
        let parts = self.bought_parts();
        let numbers: BTreeSet<&PartName> = parts.iter().map(|(_, part)| part).collect();
        let known = self.markets();
        let unknown: BTreeSet<String> = parts
            .iter()
            .filter(|(path, _)| !known.contains_key(&path.to_string()))
            .map(|(_, part)| part.to_string())
            .collect();
        if unknown.is_empty() {
            return Vec::new();
        }
        const SHOWN: usize = 5;
        let mut names: Vec<String> = unknown.iter().take(SHOWN).cloned().collect();
        if unknown.len() > SHOWN {
            names.push(format!("and {} more", unknown.len() - SHOWN));
        }
        let message = format!(
            "nobody says whether {} of {} parts are still made: {}",
            unknown.len(),
            numbers.len(),
            names.join(", ")
        );
        let root = self.elaborated().design.instance(&Path::root());
        let at = root.map_or(Span::DETACHED, |i| i.span);
        vec![Diagnostic::info(MARKET_UNKNOWN, at, message).with_hint(
            "the supply data does not say it; look at the manufacturer's page, and state what it says in the component: \
             `market(active, because: \"..\")`",
        )]
    }

    /// What the part at `path` and its land pattern say of where they come from.
    pub fn origins(&self, path: &Path) -> Vec<&Origin> {
        let all = self.production().into_iter().flat_map(|p| &p.origins);
        all.filter(|o| o.subject == *path).collect()
    }

    /// `release.unverified`: the parts of a release whose data nobody has compared with a datasheet, or that came out of a
    /// library and were not looked at since, by component.
    pub(crate) fn verification_findings(&self) -> Vec<Diagnostic> {
        let Some(production) = self.production().filter(|p| p.release) else {
            return Vec::new();
        };
        let design = &self.elaborated().design;
        let mut of: BTreeMap<&str, Vec<&Path>> = BTreeMap::new();
        for (path, instance) in design.instances() {
            let is_open = PartId::of(design, path).is_some_and(|p| p.source == Source::Unverified);
            if is_open && design.is_fitted(path) {
                of.entry(instance.type_name()).or_default().push(path);
            }
        }
        let mut imported: BTreeMap<(&str, Definition), (&Origin, Vec<&Path>)> = BTreeMap::new();
        for origin in &production.origins {
            let path = &origin.subject;
            // What was read from a datasheet is confirmed fact by fact ([`crate::datasheet`]).
            let is_drafted =
                origin.source == crate::datasheet::facts::SOURCE && origin.of == Definition::Part;
            if origin.status == Verification::Imported
                && !is_drafted
                && design.is_fitted(path)
                && let Some(instance) = design.instance(path)
            {
                let key = (instance.type_name(), origin.of);
                imported.entry(key).or_insert((origin, Vec::new())).1.push(path);
            }
        }
        let taken_over = |((component, of), (origin, paths)): ((&str, Definition), (&Origin, Vec<&Path>))| {
            let first = paths.first()?;
            let names: Vec<String> = paths.iter().map(|p| format!("`{p}`")).collect();
            let component = component.rsplit("::").next().unwrap_or(component);
            let what = match of {
                Definition::Part => format!("`{component}`"),
                Definition::Package => format!("the land pattern of `{component}`"),
            };
            let message = format!(
                "{what} is taken from {} ({}) and nobody has checked it, and this context makes a release: {}",
                origin.source,
                origin.id,
                names.join(", ")
            );
            let at = design.instance(first).map_or(Span::DETACHED, |i| i.span);
            Some(
                Diagnostic::error(RELEASE_UNVERIFIED, at, message)
                    .with_path(first.to_string())
                    .with_label(origin.span, "taken over here")
                    .with_hint("compare it with the datasheet, then state who did and when: `status: verified { by: \"..\", on: .. }`"),
            )
        };
        let finding = |(component, paths): (&str, Vec<&Path>)| {
            let first = paths.first()?;
            let names: Vec<String> = paths.iter().map(|p| format!("`{p}`")).collect();
            let component = component.rsplit("::").next().unwrap_or(component);
            let message = format!(
                "nobody has compared `{component}` with its datasheet, and this context makes a release: {}",
                names.join(", ")
            );
            let at = design.instance(first).map_or(Span::DETACHED, |i| i.span);
            Some(
                Diagnostic::error(RELEASE_UNVERIFIED, at, message)
                    .with_path(first.to_string())
                    .with_hint("compare every value, then state `source: Datasheet` in its `part`"),
            )
        };
        let taken_over = imported.into_iter().filter_map(taken_over);
        taken_over.chain(of.into_iter().filter_map(finding)).collect()
    }
}
