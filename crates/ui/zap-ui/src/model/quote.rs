//! What a quote says, as the quote panel shows it: prices as text, and what counts for most of the total.

use gpui::SharedString;
use zap_protocol::quote::{PriceRange, QuoteInfo, QuoteLineInfo, QuoteReport};

use crate::i18n::said;

/// Millionths of a dollar in a cent.
const CENT: i64 = 10_000;
/// How many of the expensive lines are named.
const NAMED: usize = 3;

fn cents(micro: i64) -> String {
    let cents = (micro.saturating_add(CENT / 2)).div_euclid(CENT);
    format!("{}.{:02}", cents / 100, cents % 100)
}

/// `3.04–3.46 USD`; one amount where both ends are the same cent.
pub fn price(range: PriceRange) -> SharedString {
    let (min, max) = (cents(range.min_micro_usd), cents(range.max_micro_usd));
    match min == max {
        true => format!("{min} USD"),
        false => format!("{min}–{max} USD"),
    }
    .into()
}

/// [`price`] of a sum that some lines are missing from.
pub fn sum(range: PriceRange, unpriced: u32) -> SharedString {
    match unpriced {
        0 => price(range),
        _ => t!("quote-at-least", price = price(range)),
    }
}

/// The share of `part` in `total` by their upper ends, from 0 to 1.
pub fn share(part: PriceRange, total: PriceRange) -> f32 {
    if total.max_micro_usd <= 0 {
        return 0.0;
    }
    (part.max_micro_usd as f32 / total.max_micro_usd as f32).clamp(0.0, 1.0)
}

/// The lines with a reason why they are dear, dearest first.
pub fn expensive(quote: &QuoteInfo) -> Vec<&QuoteLineInfo> {
    let mut lines: Vec<&QuoteLineInfo> = quote.lines.iter().filter(|l| l.advice.is_some()).collect();
    lines.sort_by_key(|l| std::cmp::Reverse(l.price.map(|p| p.max_micro_usd)));
    lines.truncate(NAMED);
    lines
}

/// How the price of a line comes about: `50 used, 60 ordered; 3.07 per part`.
pub fn how(line: &QuoteLineInfo) -> SharedString {
    if let Some(missing) = &line.missing {
        return said(missing);
    }
    let count = match (line.ordered, line.ordered > line.used) {
        (1, _) => None,
        (_, true) => Some(t!("quote-ordered", used = line.used, ordered = line.ordered)),
        (_, false) => Some(t!("quote-pieces", count = line.used)),
    };
    let rule = (!line.rule.is_empty()).then(|| said(&line.rule));
    let parts: Vec<SharedString> = count.into_iter().chain(rule).collect();
    parts.join("; ").into()
}

/// The totals of one context for the numbers of boards that `counts` names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub context: String,
    /// The one that is shown.
    pub own: bool,
    pub cells: Vec<Option<SharedString>>,
}

/// The numbers of boards of all contexts, and their totals side by side, the shown context first.
pub fn compared(report: &QuoteReport) -> (Vec<u64>, Vec<Row>) {
    let own = report.quotes.iter().map(|q| q.boards);
    let others = report
        .others
        .iter()
        .flat_map(|o| o.totals.iter().map(|t| t.boards));
    let mut counts: Vec<u64> = own.chain(others).collect();
    counts.sort_unstable();
    counts.dedup();
    let row = |context: &str, own: bool, totals: Vec<(u64, SharedString)>| Row {
        context: context.to_owned(),
        own,
        cells: counts
            .iter()
            .map(|n| {
                totals
                    .iter()
                    .find(|(boards, _)| boards == n)
                    .map(|(_, text)| text.clone())
            })
            .collect(),
    };
    let quotes = report.quotes.iter();
    let mut rows = vec![row(
        &report.context,
        true,
        quotes.map(|q| (q.boards, sum(q.total, q.unpriced))).collect(),
    )];
    rows.extend(report.others.iter().map(|other| {
        let totals = other.totals.iter();
        row(
            &other.context,
            false,
            totals.map(|t| (t.boards, sum(t.total, t.unpriced))).collect(),
        )
    }));
    (counts, rows)
}

#[cfg(test)]
mod tests {
    use zap_protocol::quote::{BoardsTotal, ContextQuote};

    use super::*;

    fn range(min: i64, max: i64) -> PriceRange {
        PriceRange {
            min_micro_usd: min,
            max_micro_usd: max,
        }
    }

    #[test]
    fn prices_have_two_decimals() {
        assert_eq!(price(range(3_040_000, 3_456_000)), "3.04–3.46 USD");
        assert_eq!(price(range(1_001, 1_002)), "0.00 USD");
        assert!((share(range(0, 50), range(0, 200)) - 0.25).abs() < 1e-6);
        assert!(share(range(0, 50), range(0, 0)) < 1e-6);
    }

    #[test]
    fn contexts_stand_side_by_side() {
        let quote = |boards| QuoteInfo {
            boards,
            total: range(1_000_000, 2_000_000),
            ..QuoteInfo::default()
        };
        let report = QuoteReport {
            context: "Proto".to_owned(),
            quotes: vec![quote(5), quote(50)],
            others: vec![ContextQuote {
                context: "Pilot".to_owned(),
                totals: vec![BoardsTotal {
                    boards: 500,
                    ..BoardsTotal::default()
                }],
            }],
            ..QuoteReport::default()
        };
        let (counts, rows) = compared(&report);
        assert_eq!(counts, [5, 50, 500]);
        assert_eq!(rows[0].cells.iter().filter(|c| c.is_some()).count(), 2);
        assert_eq!(rows[1].cells, [None, None, Some("0.00 USD".into())]);
    }

    #[test]
    fn the_dearest_reasons_come_first() {
        let line = |item: &str, usd: i64, advice: bool| QuoteLineInfo {
            item: item.to_owned(),
            price: Some(range(0, usd)),
            advice: advice.then(|| "why".to_owned()),
            ..QuoteLineInfo::default()
        };
        let quote = QuoteInfo {
            lines: vec![line("a", 1, true), line("b", 9, false), line("c", 5, true)],
            ..QuoteInfo::default()
        };
        let items: Vec<&str> = expensive(&quote).iter().map(|l| l.item.as_str()).collect();
        assert_eq!(items, ["c", "a"]);
    }
}
