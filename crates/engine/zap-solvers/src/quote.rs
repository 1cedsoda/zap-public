//! What a build costs (docs 19, "Quotes"; spec section 10.4): per number of boards, the stages of a context priced by
//! their providers, as ranges. A quote is an explicit solver on the contract of [`crate::solver`]: it is made when
//! somebody asks, pinned with the hash of what it was made from, and stale when that changes.
//!
//! ```text
//! QuoteRequest   one stage for one number of boards: the board, the work, the parts to buy, what is sent there
//! QuoteData      what providers charge: dated price lists ([`list::PriceList`])
//! QuoteProvider  the port: request + data → lines; `Rules`, `Jlcpcb`, `Pcbway`, `InHouse`
//! QuoteLine      a thing that is paid for: quantity used and ordered, range, source and rule
//! Quote          the lines of one number of boards; totals are interval sums
//! ```
//!
//! A line without a price says why, and the total is then without it: nothing is guessed silently. Pure, like all of
//! this crate: price lists and offers are dated snapshots, never fetched here.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use zap_base::num::Nm;
use zap_base::world::Date;

pub mod fees;
pub mod list;
pub mod money;
pub mod providers;
pub mod solver;
#[cfg(test)]
mod tests;

pub use list::{PriceList, QuoteError, published};
pub use money::{Money, Range};
pub use solver::{QuoteInput, QuoteSolver};

use list::short;

/// How long the prices of an offer are taken for good, from the date of its snapshot.
pub const OFFER_DAYS: u32 = 30;

/// What is done in a stage, as `std::production::Stage` has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Fab,
    Smt,
    Tht,
    Hand,
    Test,
    Ship,
}

/// The finish of the copper, as far as price lists tell them apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finish {
    /// The design states none.
    Open,
    Stated(String),
}

/// What the price of a bare board depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct BoardFacts {
    pub width: Nm,
    pub height: Nm,
    pub thickness: Nm,
    pub layers: u32,
    pub finish: Finish,
    /// The thickest outer copper.
    pub copper: Nm,
    /// The narrowest hole.
    pub hole: Option<Nm>,
    /// It has parts that bend.
    pub flexible: bool,
}

/// The boards come on a panel that the customer draws: the numbers of the order count panels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnPanel {
    /// How many different ones.
    pub designs: u64,
    /// How many in all, on one panel.
    pub boards: u64,
    /// They come apart at V-scores.
    pub scored: bool,
}
/// What one board takes to assemble in a stage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assembled {
    /// The stage states JLCPCB's standard service, which the board alone does not ask for.
    pub standard: bool,
    /// The sides with parts on them.
    pub sides: u32,
    pub smd_parts: u64,
    pub tht_parts: u64,
    pub unique_parts: u64,
    /// The part numbers that are only soldered by hand or wave.
    pub unique_tht: u64,
    pub smt_joints: u64,
    pub tht_joints: u64,
    /// Parts with a fine pitch or with joints under the body, which providers count apart.
    pub fine_parts: u64,
    /// Those of them whose joints nobody sees.
    pub hidden_parts: u64,
}

impl Assembled {
    pub fn joints(&self) -> u64 {
        self.smt_joints + self.tht_joints
    }

    pub fn parts(&self) -> u64 {
        self.smd_parts + self.tht_parts
    }
}

/// A part to buy for the whole order.
#[derive(Clone, Debug, PartialEq)]
pub struct Purchase {
    pub part: String,
    /// `JLCPCB C60490`; empty without an offer.
    pub offer: String,
    pub needed: u64,
    pub on_hand: u64,
    /// With minimum quantity and reel.
    pub ordered: u64,
    /// For all of `ordered`; `None` with the reason.
    pub price: Result<Range, String>,
    /// The class in the library of the provider (`extended`), where the offer says one.
    pub class: Option<String>,
    /// The day of the snapshot.
    pub date: Option<Date>,
    /// `false` where the offer had fewer pieces than needed.
    pub in_stock: bool,
}

/// Something others send to the provider before it can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inbound {
    /// The boards, made elsewhere.
    Boards(String),
    /// Parts that are bought or on a shelf elsewhere.
    Parts,
}

/// The rules of a `quote` module, evaluated for a request.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleSheet {
    pub setup: Range,
    pub per_board: Range,
    pub per_part: Range,
    pub per_unique_part: Range,
    pub per_joint: Range,
    pub stencil: Range,
    pub minimum: Range,
}

/// One stage for one number of boards.
#[derive(Clone, Debug, PartialEq)]
pub struct QuoteRequest {
    /// `smt`, and `smt-2` for the second of a kind.
    pub stage: String,
    pub work: Work,
    /// `Jlcpcb`, `InHouse`, or the name of another one; where to for [`Work::Ship`].
    pub by: String,
    /// The boards that are wanted.
    pub quantity: u64,
    pub board: BoardFacts,
    /// `None` for boards that are made one by one, or on a panel of the provider.
    pub panel: Option<OnPanel>,
    pub assembled: Assembled,
    /// What the context says its own work costs.
    pub per_joint: Range,
    /// The rules of a provider that has a `quote` module; `None` for others, and where one has no value.
    pub rules: Option<RuleSheet>,
    /// The provider is one that a `quote` module has to be for.
    pub custom: bool,
    pub purchases: Vec<Purchase>,
    pub inbound: Vec<Inbound>,
    /// Who sends it, for [`Work::Ship`].
    pub from: Option<String>,
}

impl QuoteRequest {
    /// The designs on the panel besides the first.
    fn further_designs(&self) -> u64 {
        self.panel.as_ref().map_or(0, |p| p.designs.saturating_sub(1))
    }
    pub fn width_mm(&self) -> f64 {
        self.board.width.0 as f64 / 1e6
    }

    pub fn height_mm(&self) -> f64 {
        self.board.height.0 as f64 / 1e6
    }

    /// The weight of `boards` with their box, without parts.
    pub fn weight_kg(&self, boards: u64) -> f64 {
        /// FR-4 with its copper, kg per dm³.
        const DENSITY: f64 = 1.95;
        const BOX_KG: f64 = 0.1;
        let dm3 = self.width_mm() * self.height_mm() * (self.board.thickness.0 as f64 / 1e6) / 1e6;
        dm3 * DENSITY * boards as f64 + BOX_KG
    }
}

/// What providers charge.
#[derive(Clone, Copy, Debug)]
pub struct QuoteData<'a> {
    pub lists: &'a [PriceList],
}

impl<'a> QuoteData<'a> {
    pub fn list(&self, provider: &str) -> Option<&'a PriceList> {
        self.lists.iter().find(|l| l.provider == provider)
    }
}

/// Who prices the work of a stage. The parts it buys and the ways between providers are the same for all of them and are
/// added by [`lines`].
pub trait QuoteProvider {
    fn quote(&self, request: &QuoteRequest, data: &QuoteData<'_>) -> Vec<QuoteLine>;
}

/// One thing that is paid for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteLine {
    /// The boards the quote is for.
    pub boards: u64,
    /// The place among the lines of the quote.
    pub at: u32,
    pub stage: String,
    pub by: String,
    pub item: String,
    /// What is used.
    pub qty: u64,
    /// What is ordered for it: minimum quantities and multiples.
    pub ordered: u64,
    /// For all of `ordered`; none where nobody knows the price, which `missing` tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<Range>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
    /// Where the price is from, with its date.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// How it is computed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rule: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumes: Vec<String>,
    /// Why the price was not compared with real quotes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unverified: Option<String>,
    /// What about the design makes it expensive, and what would not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<String>,
}

impl QuoteLine {
    pub fn priced(item: impl Into<String>, qty: u64, ordered: u64, price: Range) -> QuoteLine {
        QuoteLine {
            item: item.into(),
            qty,
            ordered,
            price: Some(price),
            ..QuoteLine::default()
        }
    }

    /// Paid once per order.
    pub fn once(item: impl Into<String>, price: Range) -> QuoteLine {
        QuoteLine::priced(item, 1, 1, price)
    }

    pub fn missing(item: impl Into<String>, qty: u64, why: impl Into<String>) -> QuoteLine {
        QuoteLine {
            item: item.into(),
            qty,
            ordered: qty,
            missing: Some(why.into()),
            ..QuoteLine::default()
        }
    }

    pub fn by_rule(self, rule: impl Into<String>) -> QuoteLine {
        QuoteLine {
            rule: rule.into(),
            ..self
        }
    }

    pub fn from_list(self, list: &PriceList, page: &str) -> QuoteLine {
        QuoteLine {
            source: list.read_from(page),
            valid_until: list.valid_until().map(|d| d.to_string()),
            ..self
        }
    }

    pub fn assuming(mut self, what: impl Into<String>) -> QuoteLine {
        self.assumes.push(what.into());
        self
    }

    pub fn unverified(self, why: impl Into<String>) -> QuoteLine {
        QuoteLine {
            unverified: Some(why.into()),
            ..self
        }
    }

    pub fn advised(self, advice: impl Into<String>) -> QuoteLine {
        QuoteLine {
            advice: Some(advice.into()),
            ..self
        }
    }

    pub fn leftover(&self) -> u64 {
        self.ordered.saturating_sub(self.qty)
    }

    /// The price of one piece.
    pub fn unit(&self) -> Option<Range> {
        self.price.map(|p| p.each(self.ordered))
    }
}

/// What one number of boards costs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quote {
    pub boards: u64,
    pub lines: Vec<QuoteLine>,
}

impl Quote {
    /// The sum of the lines with a price.
    pub fn total(&self) -> Range {
        self.lines.iter().filter_map(|l| l.price).sum()
    }

    pub fn per_board(&self) -> Range {
        self.total().each(self.boards)
    }

    /// Of the lines of one stage.
    pub fn stage_total(&self, stage: &str) -> Range {
        let own = self.lines.iter().filter(|l| l.stage == stage);
        own.filter_map(|l| l.price).sum()
    }

    /// The stages in their order.
    pub fn stages(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for line in &self.lines {
            if !out.contains(&line.stage.as_str()) {
                out.push(&line.stage);
            }
        }
        out
    }

    /// The lines without a price: the total is without them.
    pub fn missing(&self) -> impl Iterator<Item = (&QuoteLine, &str)> {
        let all = self.lines.iter();
        all.filter_map(|l| Some((l, l.missing.as_deref()?)))
    }

    pub fn assumptions(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if !self.lines.iter().any(|l| l.stage == SHIP) {
            out.push("shipping to you, duties and taxes are not in it".to_owned());
        }
        for what in self.lines.iter().flat_map(|l| &l.assumes) {
            if !out.contains(what) {
                out.push(what.clone());
            }
        }
        out
    }

    /// The lines whose rule was not compared with real quotes, with the reason.
    pub fn unverified(&self) -> impl Iterator<Item = (&QuoteLine, &str)> {
        let all = self.lines.iter();
        all.filter_map(|l| Some((l, l.unverified.as_deref()?)))
    }

    /// What makes it expensive, dearest first.
    pub fn advice(&self) -> Vec<&QuoteLine> {
        let mut out: Vec<&QuoteLine> = self.lines.iter().filter(|l| l.advice.is_some()).collect();
        out.sort_by_key(|l| (std::cmp::Reverse(l.price.map(Range::max)), l.at));
        out
    }

    /// The last day all of its prices are taken for good.
    pub fn valid_until(&self) -> Option<Date> {
        let days = self.lines.iter().filter_map(|l| l.valid_until.as_deref());
        days.filter_map(|d| Date::parse(d).ok()).min()
    }
}

/// The name of the stage that brings the boards to who ordered them.
pub const SHIP: &str = "ship";

/// The lines of one stage: the work, the parts it buys, and what is sent to it.
pub fn lines(request: &QuoteRequest, data: &QuoteData<'_>) -> Vec<QuoteLine> {
    let mut out = match request.work {
        Work::Ship => vec![shipped(request, data)],
        _ => providers::of(request).quote(request, data),
    };
    out.extend(request.purchases.iter().filter_map(bought));
    out.extend(request.inbound.iter().map(|what| sent(request, what, data)));
    for line in &mut out {
        line.boards = request.quantity;
        line.stage.clone_from(&request.stage);
        line.by.clone_from(&request.by);
    }
    out
}

/// `None` for a part that shelves have enough of: it costs nothing.
fn bought(part: &Purchase) -> Option<QuoteLine> {
    let buy = part.needed.saturating_sub(part.on_hand);
    if buy == 0 {
        return None;
    }
    let mut line = match &part.price {
        Ok(price) => QuoteLine::priced(&part.part, buy, part.ordered, *price),
        Err(why) => QuoteLine::missing(&part.part, buy, why),
    };
    // Untranslated: a panel shows only sources that are addresses.
    line.source = match part.date {
        Some(date) => format!("{}, offers of {date}", part.offer),
        None => part.offer.clone(),
    };
    line.valid_until = part
        .date
        .and_then(|d| d.after_days(OFFER_DAYS))
        .map(|d| d.to_string());
    if part.price.is_ok() {
        line.rule = match (part.on_hand, line.leftover()) {
            (0, 0) => String::new(),
            (0, left) => format!("minimum order, {left} left over"),
            (own, 0) => format!("{own} more from the shelf"),
            (own, left) => format!("{own} more from the shelf; minimum order, {left} left over"),
        };
        line.assumes
            .push("no spare parts for what the feeders lose".to_owned());
    }
    if !part.in_stock {
        line.unverified = Some("the offer had fewer pieces in stock than needed".to_owned());
    }
    // A minimum quantity that costs more than the parts themselves is worth a look.
    if line.ordered > buy.saturating_mul(3) && line.price.is_some_and(|p| p.max() > Money::usd(5.0)) {
        line.advice = Some(format!(
            "{} pieces have to be ordered for {buy}: a part with a smaller minimum order costs less",
            line.ordered
        ));
    }
    Some(line)
}

fn freight(line: &str, kg: f64, list: Option<&PriceList>, by: &str) -> QuoteLine {
    let Some(list) = list else {
        return QuoteLine::missing(
            line,
            1,
            format!("no price list says what `{by}` pays for shipping"),
        );
    };
    let Some(price) = list.shipping.price(kg) else {
        return QuoteLine::missing(line, 1, format!("the shipping table ends below {} kg", short(kg)));
    };
    QuoteLine::once(line, price)
        .by_rule(format!("express, {} kg", short(kg)))
        .from_list(list, &list.sources.shipping)
        .unverified(
            "freight changes with place and day: the table is of express parcels to the United States",
        )
}

fn shipped(request: &QuoteRequest, data: &QuoteData<'_>) -> QuoteLine {
    let from = request.from.as_deref().unwrap_or_default();
    let line = format!("{} boards to {}", request.quantity, request.by);
    freight(&line, request.weight_kg(request.quantity), data.list(from), from)
        .assuming("the weight of the boards without their parts")
        .assuming("duties and taxes are not in it")
}

fn sent(request: &QuoteRequest, what: &Inbound, data: &QuoteData<'_>) -> QuoteLine {
    // The provider that sends has the table; parts come from distributors nobody has one of, so the receiver's stands
    // for the same way.
    match what {
        Inbound::Boards(from) => {
            let line = format!("boards from {from} to {}", request.by);
            freight(&line, request.weight_kg(request.quantity), data.list(from), from)
        }
        Inbound::Parts => {
            /// A box with reels and cut tape.
            const KG: f64 = 0.5;
            let line = format!("your parts to {}", request.by);
            freight(&line, KG, data.list(&request.by), &request.by)
        }
    }
}

/// The quotes in `lines`, by number of boards.
pub fn quotes<'a>(lines: impl IntoIterator<Item = &'a QuoteLine>) -> Vec<Quote> {
    let lines: Vec<&QuoteLine> = lines.into_iter().collect();
    let counts: BTreeSet<u64> = lines.iter().map(|l| l.boards).collect();
    let of = |boards: u64| {
        let mut own: Vec<QuoteLine> = lines
            .iter()
            .filter(|l| l.boards == boards)
            .map(|l| (*l).clone())
            .collect();
        own.sort_by_key(|l| l.at);
        Quote { boards, lines: own }
    };
    counts.into_iter().map(of).collect()
}
