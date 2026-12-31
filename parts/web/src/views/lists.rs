use std::collections::BTreeMap;

use serde::Serialize;
use zs_bom::{BomLine, Candidate, Doubt, Match, OrderCost, Status, Warning};
use zs_derive::Answer;
use zs_engine::Engine;
use zs_engine::view::{ListView, MentionView, OfferState};
use zs_model::{ArtifactKind, Hash, Id};

use super::answer::explain;

/// What a list can be priced in; the rates of the European Central Bank cover these.
pub const CURRENCIES: [&str; 6] = ["USD", "EUR", "GBP", "CHF", "JPY", "CNY"];

/// Matches a person confirmed: row of the list to part, as the database keeps them.
pub type Picks = BTreeMap<String, String>;

/// The same as the engine takes them.
pub fn picked(picks: &Picks) -> zs_engine::Picks {
    picks
        .iter()
        .filter_map(|(row, part)| Some((row.parse().ok()?, Id(part.clone()))))
        .collect()
}

#[derive(Debug, Serialize)]
pub struct ListLines {
    pub lines: Vec<ListLine>,
    /// Rows that name no part, with their text.
    pub skipped: Vec<(u64, String)>,
}

#[derive(Debug, Serialize)]
pub struct ListLine {
    pub row: u64,
    pub designators: Vec<String>,
    /// Pieces per board.
    pub quantity: u64,
    /// What the list asks for: the part number, else a distributor's number, else the value.
    pub asked: String,
    pub asked_manufacturer: Option<String>,
    pub description: Option<String>,
    pub state: LineState,
    pub part: Option<ListPart>,
    /// Proposals to choose from, for a probable match.
    pub candidates: Vec<ListPart>,
    pub doubt: Option<Doubt>,
    pub warnings: Vec<Warning>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineState {
    Exact,
    /// A person chose the part.
    Confirmed,
    Probable,
    None,
    /// The number is named in a datasheet and nowhere else.
    Mention,
    NotPopulated,
}

#[derive(Debug, Serialize)]
pub struct ListPart {
    pub id: String,
    pub mpn: String,
    pub manufacturer: String,
    pub package: Option<String>,
    pub symbol: ModelState,
    pub footprint: ModelState,
    pub body: ModelState,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModelState {
    Available,
    Missing,
    Impossible { reason: String },
}

#[derive(Debug, Serialize)]
pub struct ListPricing {
    pub boards: u64,
    pub currency: String,
    pub total: f64,
    pub orders: Vec<OrderCost>,
    pub lines: Vec<LinePrice>,
    pub unanswered: Vec<UnansweredLine>,
    /// Where the exchange rates come from and of which day they are, if a price was converted.
    pub rate_source: Option<String>,
    pub rate_date: Option<String>,
}

/// A distributor that lists a part and gave no answer about it.
#[derive(Debug, Serialize)]
pub struct UnansweredLine {
    pub mpn: String,
    pub distributor: String,
    pub timed_out: bool,
    pub reason: Option<String>,
}
/// What to buy for a row. Rows with the same part are bought together and priced at the first of them.
#[derive(Debug, Serialize)]
pub struct LinePrice {
    pub row: u64,
    pub needed: u64,
    pub buys: Vec<LineBuy>,
    pub bought_with_row: Option<u64>,
    pub missing: u64,
    pub sources: Vec<String>,
    pub single_source: bool,
}

#[derive(Debug, Serialize)]
pub struct LineBuy {
    pub distributor: String,
    pub sku: String,
    pub quantity: u64,
    pub unit_price: f64,
    pub total: f64,
}

impl ListLines {
    pub fn new(text: &str, picks: &Picks, engine: &Engine) -> ListLines {
        let (lines, skipped) = engine.match_list(text, &picked(picks));
        let lines = lines
            .into_iter()
            .map(|(line, found)| {
                let asked = asked(&line);
                let by_hand = picks.contains_key(&line.row.to_string());
                let (state, part, candidates, doubt) = match found {
                    _ if line.dnp => (LineState::NotPopulated, None, vec![], None),
                    Match::Exact { part } => {
                        let state = if by_hand {
                            LineState::Confirmed
                        } else {
                            LineState::Exact
                        };
                        (state, Some(ListPart::new(&part, engine)), vec![], None)
                    }
                    Match::Probable { parts, doubt } => {
                        let parts = parts.iter().map(|part| ListPart::new(part, engine)).collect();
                        (LineState::Probable, None, parts, Some(doubt))
                    }
                    Match::None if engine.find_mentions(&asked).iter().any(MentionView::is_plausible) => {
                        (LineState::Mention, None, vec![], None)
                    }
                    Match::None => (LineState::None, None, vec![], None),
                };
                ListLine {
                    row: line.row,
                    designators: line.designators,
                    quantity: line.quantity,
                    asked,
                    asked_manufacturer: line.manufacturer,
                    description: line.description,
                    state,
                    part,
                    candidates,
                    doubt,
                    warnings: line.warnings,
                }
            })
            .collect();
        ListLines { lines, skipped }
    }
}

fn asked(line: &BomLine) -> String {
    line.mpn
        .clone()
        .or_else(|| line.skus.first().map(|(_, sku)| sku.clone()))
        .or_else(|| line.value.clone())
        .or_else(|| line.description.clone())
        .unwrap_or_default()
}

impl ListPart {
    fn new(part: &Candidate, engine: &Engine) -> ListPart {
        let id = Id(part.part.clone());
        let hit = engine.part_hit(&id);
        let state = |made: Option<&Hash>, kind: ArtifactKind| match made {
            Some(_) => ModelState::Available,
            None => match engine.cached(&id, kind) {
                Some(Answer::Impossible { reasons }) => ModelState::Impossible {
                    reason: explain(kind.name(), &reasons, engine.pin_proposal(&id).is_some()).summary,
                },
                _ => ModelState::Missing,
            },
        };
        let hit = hit.as_ref();
        ListPart {
            id: part.part.clone(),
            mpn: part.mpn.clone(),
            manufacturer: part.manufacturer.clone(),
            package: hit.and_then(|hit| hit.package.clone()),
            symbol: state(hit.and_then(|hit| hit.symbol.as_ref()), ArtifactKind::Symbol),
            footprint: state(hit.and_then(|hit| hit.footprint.as_ref()), ArtifactKind::Footprint),
            body: state(hit.and_then(|hit| hit.body.as_ref()), ArtifactKind::Body),
        }
    }
}

impl ListPricing {
    pub fn new(view: ListView, engine: &Engine) -> ListPricing {
        let priced = view.priced;
        let unanswered = view
            .unanswered
            .into_iter()
            .map(|(id, answer)| UnansweredLine {
                mpn: priced
                    .lines
                    .iter()
                    .filter_map(|line| line.matched.best())
                    .find(|part| part.part == id.0)
                    .map(|part| part.mpn.clone())
                    .or_else(|| engine.part_hit(&id).map(|hit| hit.mpn))
                    .unwrap_or_default(),
                distributor: answer.distributor,
                timed_out: answer.state == OfferState::TimedOut,
                reason: answer.reason,
            })
            .collect();
        let part_of = |i: usize| priced.lines[i].matched.best().map(|part| part.part.as_str());
        let lines = priced
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.status == Status::Wanted)
            .map(|(i, line)| {
                let first = (0..i).find(|j| priced.lines[*j].status == Status::Wanted && part_of(*j) == part_of(i));
                LinePrice {
                    row: line.line.row,
                    needed: line.needed,
                    buys: priced
                        .best
                        .buys
                        .iter()
                        .filter(|buy| buy.line == i)
                        .map(|buy| LineBuy {
                            distributor: buy.connection.clone(),
                            sku: buy.sku.clone(),
                            quantity: buy.quote.quantity,
                            unit_price: buy.quote.unit_price,
                            total: buy.total,
                        })
                        .collect(),
                    bought_with_row: first.map(|j| priced.lines[j].line.row),
                    missing: priced
                        .best
                        .shortages
                        .iter()
                        .find(|s| s.line == i)
                        .map_or(0, |s| s.missing),
                    sources: line.sources.clone(),
                    single_source: line.single_source,
                }
            })
            .collect();
        ListPricing {
            boards: priced.boards,
            currency: priced.currency,
            total: priced.best.total,
            orders: priced.best.orders,
            lines,
            unanswered,
            rate_source: view.rate_source,
            rate_date: view.rate_date,
        }
    }
}
