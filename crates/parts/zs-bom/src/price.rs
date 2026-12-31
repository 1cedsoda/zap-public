//! Price a parts list for a number of boards and find the cheapest way to order it.

use crate::matching::{Candidate, Match};
use crate::parse::BomLine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zs_connect::Offer;
use zs_supply::fx::{RateTable, convert};
use zs_supply::price::{Quote, available, quote};

pub trait Offers {
    fn offers(&self, part: &Candidate) -> Vec<Offer>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CadKind {
    Symbol,
    Footprint,
    Model3d,
}

impl CadKind {
    pub const ALL: [CadKind; 3] = [CadKind::Symbol, CadKind::Footprint, CadKind::Model3d];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CadState {
    Available,
    /// Not there yet; asking for it may make it.
    Missing,
    /// It was tried and cannot be made from what is known.
    Impossible {
        reason: String,
    },
}

pub trait CadModels {
    fn state(&self, part: &Candidate, kind: CadKind) -> CadState;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cad {
    pub kind: CadKind,
    pub state: CadState,
}

/// What one order at a distributor costs besides the parts, in the list's currency. Given by the caller:
/// shipping depends on the buyer's country and contract.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderRule {
    pub shipping: f64,
    /// Parts below this total are still charged with this total.
    pub minimum: f64,
}

pub struct Options<'a> {
    pub boards: u64,
    pub currency: &'a str,
    pub rates: Option<&'a RateTable>,
    /// By connection; one that is not listed costs nothing extra.
    pub orders: BTreeMap<String, OrderRule>,
    /// Buy probable matches too. Off by default: a wrong part in the total helps nobody.
    pub include_probable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Buy {
    /// Index of the first line that needs the part; lines with the same part are bought together.
    pub line: usize,
    pub part: Candidate,
    pub connection: String,
    pub sku: String,
    pub quote: Quote,
    /// In the list's currency.
    pub total: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrderCost {
    pub connection: String,
    pub parts: f64,
    pub shipping: f64,
    /// Paid on top to reach the distributor's minimum.
    pub minimum_surcharge: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shortage {
    pub line: usize,
    pub part: Candidate,
    pub needed: u64,
    pub missing: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Split {
    pub orders: Vec<OrderCost>,
    pub buys: Vec<Buy>,
    pub shortages: Vec<Shortage>,
    pub total: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Priced, or short: see the split's shortages.
    Wanted,
    NotPopulated,
    /// Only a probable match, and those are not bought.
    NeedsConfirmation,
    NotFound,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PricedLine {
    pub line: BomLine,
    pub matched: Match,
    pub status: Status,
    /// Pieces for all boards.
    pub needed: u64,
    /// Distributors with a price for the part, whatever their stock.
    pub sources: Vec<String>,
    /// Exactly one distributor sells it.
    pub single_source: bool,
    pub cad: Vec<Cad>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PricedList {
    pub boards: u64,
    pub currency: String,
    /// The date of the exchange rates, if any price was converted.
    pub rate_date: Option<String>,
    pub lines: Vec<PricedLine>,
    pub best: Split,
    /// The best single order, to judge what splitting saves.
    pub one_order: Option<Split>,
}

struct Demand {
    line: usize,
    part: Candidate,
    needed: u64,
    offers: Vec<Offer>,
}

/// Above this many distributors the subsets are not enumerated any more (2^12 is instant).
const ENUMERATE: usize = 12;

pub fn price(
    lines: Vec<(BomLine, Match)>,
    offers: &dyn Offers,
    cad: &dyn CadModels,
    options: &Options,
) -> PricedList {
    let mut demands: Vec<Demand> = Vec::new();
    let mut rate_date = None;
    let mut out: Vec<PricedLine> = Vec::new();
    // By line: the demand it belongs to.
    let mut belongs: Vec<Option<usize>> = Vec::new();
    for (index, (line, matched)) in lines.into_iter().enumerate() {
        let status = match &matched {
            _ if line.dnp => Status::NotPopulated,
            Match::None => Status::NotFound,
            Match::Probable { .. } if !options.include_probable => Status::NeedsConfirmation,
            _ => Status::Wanted,
        };
        let needed = line.quantity.saturating_mul(options.boards);
        let part = matched.best().cloned();
        let mut demand = None;
        if let Some(part) = part.as_ref().filter(|_| status == Status::Wanted && needed > 0) {
            // One order of 200 is cheaper than two of 100, and a minimum counts once.
            let at = demands.iter().position(|d| d.part.part == part.part);
            let at = at.unwrap_or_else(|| {
                demands.push(Demand {
                    line: index,
                    part: part.clone(),
                    needed: 0,
                    offers: comparable(offers.offers(part), options, &mut rate_date),
                });
                demands.len() - 1
            });
            demands[at].needed = demands[at].needed.saturating_add(needed);
            demand = Some(at);
        }
        belongs.push(demand);
        out.push(PricedLine {
            cad: part.as_ref().map_or_else(Vec::new, |p| {
                CadKind::ALL
                    .iter()
                    .map(|kind| Cad {
                        kind: *kind,
                        state: cad.state(p, *kind),
                    })
                    .collect()
            }),
            line,
            matched,
            status,
            needed,
            sources: vec![],
            single_source: false,
        });
    }
    for (line, demand) in out.iter_mut().zip(&belongs) {
        let Some(d) = demand.map(|i| &demands[i]) else {
            continue;
        };
        let names: BTreeSet<&String> = d.offers.iter().map(|o| &o.connection).collect();
        line.sources = names.into_iter().cloned().collect();
        line.single_source = line.sources.len() == 1;
    }
    let sellers: Vec<String> = demands
        .iter()
        .flat_map(|d| d.offers.iter().map(|o| o.connection.clone()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let one_order = sellers
        .iter()
        .map(|s| split(&demands, &[s.as_str()].into(), options))
        .reduce(better);
    PricedList {
        boards: options.boards,
        currency: options.currency.to_owned(),
        rate_date,
        lines: out,
        best: best(&demands, &sellers, options),
        one_order,
    }
}

/// Offers with a price in a currency we can convert; their prices stay in their own.
fn comparable(offers: Vec<Offer>, options: &Options, date: &mut Option<String>) -> Vec<Offer> {
    offers
        .into_iter()
        .filter(|o| quote(o, 1).is_some())
        .filter(|o| {
            let c = convert(1.0, &o.currency, options.currency, options.rates);
            if let Some(d) = c.as_ref().and_then(|c| c.rate_date) {
                *date = Some(d.to_string());
            }
            c.is_some()
        })
        .collect()
}

/// Fewer missing pieces first, then the lower total.
fn better(a: Split, b: Split) -> Split {
    let missing = |s: &Split| s.shortages.iter().map(|x| x.missing).sum::<u64>();
    let (ma, mb) = (missing(&a), missing(&b));
    if mb < ma || (mb == ma && b.total < a.total) {
        b
    } else {
        a
    }
}

/// For a fixed set of distributors the cheapest offer per part is also the cheapest order, since shipping
/// is paid either way; so trying the sets finds the optimum. Minimum order values are the exception:
/// moving a part to lift another order over its minimum is not tried.
fn best(demands: &[Demand], sellers: &[String], options: &Options) -> Split {
    let all: BTreeSet<&str> = sellers.iter().map(String::as_str).collect();
    if sellers.len() <= ENUMERATE {
        return (1_u32..1 << sellers.len())
            .map(|mask| {
                let set = sellers
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .map(|(_, s)| s.as_str())
                    .collect();
                split(demands, &set, options)
            })
            .reduce(better)
            .unwrap_or_else(|| split(demands, &all, options));
    }
    // Too many to enumerate: drop the distributor whose absence helps most, until none does.
    let mut set = all;
    let mut current = split(demands, &set, options);
    loop {
        let next = set
            .iter()
            .map(|drop| {
                let mut s = set.clone();
                s.remove(drop);
                (split(demands, &s, options), s)
            })
            .reduce(|a, b| {
                if better(a.0.clone(), b.0.clone()) == a.0 {
                    a
                } else {
                    b
                }
            });
        match next {
            Some((s, smaller)) if better(current.clone(), s.clone()) != current => {
                current = s;
                set = smaller;
            }
            _ => return current,
        }
    }
}

fn split(demands: &[Demand], sellers: &BTreeSet<&str>, options: &Options) -> Split {
    let mut out = Split::default();
    for d in demands {
        let missing = fill(d, sellers, options, &mut out.buys);
        if missing > 0 {
            out.shortages.push(Shortage {
                line: d.line,
                part: d.part.clone(),
                needed: d.needed,
                missing,
            });
        }
    }
    let mut parts: BTreeMap<&str, f64> = BTreeMap::new();
    for b in &out.buys {
        *parts.entry(&b.connection).or_default() += b.total;
    }
    out.orders = parts
        .into_iter()
        .map(|(connection, parts)| {
            let rule = options.orders.get(connection).cloned().unwrap_or_default();
            OrderCost {
                connection: connection.to_owned(),
                parts,
                shipping: rule.shipping,
                minimum_surcharge: (rule.minimum - parts).max(0.0),
            }
        })
        .collect();
    out.total = out
        .orders
        .iter()
        .map(|o| o.parts + o.shipping + o.minimum_surcharge)
        .sum();
    out
}

/// Buy one part from these distributors; returns the pieces nobody has. One offer that covers it is
/// preferred to several that do not.
fn fill(d: &Demand, sellers: &BTreeSet<&str>, options: &Options, buys: &mut Vec<Buy>) -> u64 {
    let buy = |o: &Offer, quote: Quote| -> Option<Buy> {
        let total = convert(quote.total, &o.currency, options.currency, options.rates)?.amount;
        Some(Buy {
            line: d.line,
            part: d.part.clone(),
            connection: o.connection.clone(),
            sku: o.sku.clone(),
            quote,
            total,
        })
    };
    let open: Vec<&Offer> = d
        .offers
        .iter()
        .filter(|o| sellers.contains(o.connection.as_str()))
        .collect();
    let whole = open
        .iter()
        .filter_map(|o| buy(o, quote(o, d.needed).filter(|q| q.in_stock)?))
        .min_by(|a, b| a.total.total_cmp(&b.total));
    if let Some(b) = whole {
        buys.push(b);
        return 0;
    }
    let mut missing = d.needed;
    // Cut tape and reel of one distributor can be the same pieces, so each distributor is used once.
    let mut used: BTreeSet<&str> = BTreeSet::new();
    while missing > 0 {
        let next = open
            .iter()
            .filter(|o| !used.contains(o.connection.as_str()))
            .filter_map(|o| {
                // The last part of the demand may be rounded up; everything before it is what is there.
                let q = quote(o, missing)
                    .filter(|q| q.in_stock)
                    .or_else(|| quote(o, available(o, missing)).filter(|q| q.in_stock))?;
                Some((*o, buy(o, q)?))
            })
            .max_by(|(_, a), (_, b)| {
                let gives = |x: &Buy| x.quote.quantity.min(missing);
                let each = |x: &Buy| x.total / x.quote.quantity as f64;
                gives(a).cmp(&gives(b)).then(each(b).total_cmp(&each(a)))
            });
        let Some((offer, b)) = next else { break };
        used.insert(&offer.connection);
        missing = missing.saturating_sub(b.quote.quantity);
        buys.push(b);
    }
    missing
}
