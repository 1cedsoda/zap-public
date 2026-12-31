//! The quotes of a build as data ([`zap_protocol::Query::Quote`]).

use zap_build::Build;
use zap_build::quote::Quoted;
use zap_protocol::quote::{
    BoardsTotal, ContextQuote, PriceRange, QuoteInfo, QuoteLineInfo, QuoteReport, QuoteState, StagePrice,
};
use zap_solvers::quote::{OnPanel, Quote, QuoteLine, Range};
use zap_solvers::solver::{Ask, State};

/// What is pinned for the context in force, or what a quote would say. Without a design there is
/// nothing to quote: an empty report, because the Typst data set asks every query of every project.
pub(crate) fn quote(build: &Build) -> Result<QuoteReport, String> {
    match build.quote(&Ask::Build, None) {
        Some(Ok(quoted)) => Ok(report(build, quoted)),
        Some(Err(problem)) => Err(problem.message),
        None => Ok(QuoteReport::default()),
    }
}

fn report(build: &Build, quoted: Quoted) -> QuoteReport {
    QuoteReport {
        state: match quoted.outcome.state {
            State::Reused | State::Solved => QuoteState::Current,
            State::Stale => QuoteState::Stale,
            State::Provisional | State::Open => QuoteState::Provisional,
        },
        expired: build.date().is_some_and(|today| quoted.is_expired(today)),
        quotes: quoted
            .quotes
            .iter()
            .map(|q| info(q, quoted.panel.as_ref()))
            .collect(),
        others: quoted.others.iter().map(other).collect(),
        context: quoted.context,
        subject: quoted.subject,
    }
}

fn price(range: Range) -> PriceRange {
    PriceRange {
        min_micro_usd: range.min().0,
        max_micro_usd: range.max().0,
    }
}

fn unpriced(quote: &Quote) -> u32 {
    u32::try_from(quote.missing().count()).unwrap_or(u32::MAX)
}

fn info(quote: &Quote, panel: Option<&OnPanel>) -> QuoteInfo {
    let stage = |name: &str| StagePrice {
        stage: name.to_owned(),
        by: quote
            .lines
            .iter()
            .find(|l| l.stage == name)
            .map_or_else(String::new, |l| l.by.clone()),
        price: price(quote.stage_total(name)),
    };
    QuoteInfo {
        boards: quote.boards,
        total: price(quote.total()),
        per_board: price(quote.per_board()),
        on_panel: panel.map(|p| p.boards),
        unpriced: unpriced(quote),
        stages: quote.stages().into_iter().map(stage).collect(),
        lines: quote.lines.iter().map(line).collect(),
        assumptions: quote.assumptions(),
        valid_until: quote.valid_until().map(|d| d.to_string()),
    }
}

fn line(line: &QuoteLine) -> QuoteLineInfo {
    QuoteLineInfo {
        stage: line.stage.clone(),
        by: line.by.clone(),
        item: line.item.clone(),
        used: line.qty,
        ordered: line.ordered,
        price: line.price.map(price),
        missing: line.missing.clone(),
        source: line.source.clone(),
        rule: line.rule.clone(),
        unverified: line.unverified.clone(),
        advice: line.advice.clone(),
    }
}

fn other((context, quotes): &(String, Vec<Quote>)) -> ContextQuote {
    let total = |quote: &Quote| BoardsTotal {
        boards: quote.boards,
        total: price(quote.total()),
        unpriced: unpriced(quote),
    };
    ContextQuote {
        context: context.clone(),
        totals: quotes.iter().map(total).collect(),
    }
}
