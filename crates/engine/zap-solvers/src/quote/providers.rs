//! The adapters of the port [`QuoteProvider`]: rules written in Zap, the published prices of JLCPCB and PCBWay, and
//! work that is done in house.

use super::fees::{by_counts, by_fees};
use super::list::{Assembly, FabRule, Order, PriceList, short};
use super::{Finish, QuoteData, QuoteLine, QuoteProvider, QuoteRequest, Range, RuleSheet, Work};

/// Who prices the work of `request`.
pub fn of(request: &QuoteRequest) -> &'static dyn QuoteProvider {
    match request.by.as_str() {
        _ if request.custom => &Rules,
        "Jlcpcb" => &Jlcpcb,
        "Pcbway" => &Pcbway,
        "InHouse" => &InHouse,
        _ => &Rules,
    }
}

/// A price list written as a `quote` module.
#[derive(Clone, Copy, Debug)]
pub struct Rules;

/// JLCPCB: a price for each step of making a board, a fee for each step of assembling it.
#[derive(Clone, Copy, Debug)]
pub struct Jlcpcb;

/// PCBWay: board prices from a table by size and quantity, assembly by the numbers of parts.
#[derive(Clone, Copy, Debug)]
pub struct Pcbway;

/// Own work: what the context says a joint costs.
#[derive(Clone, Copy, Debug)]
pub struct InHouse;

impl QuoteProvider for Jlcpcb {
    fn quote(&self, request: &QuoteRequest, data: &QuoteData<'_>) -> Vec<QuoteLine> {
        published("Jlcpcb", request, data)
    }
}

impl QuoteProvider for Pcbway {
    fn quote(&self, request: &QuoteRequest, data: &QuoteData<'_>) -> Vec<QuoteLine> {
        published("Pcbway", request, data)
    }
}

fn published(provider: &str, request: &QuoteRequest, data: &QuoteData<'_>) -> Vec<QuoteLine> {
    let Some(list) = data.list(provider) else {
        let why = format!("there is no price list of {provider}");
        return vec![QuoteLine::missing(what(request.work), request.quantity, why)];
    };
    match (request.work, &list.assembly) {
        (Work::Fab, _) => boards(list, request),
        (Work::Smt | Work::Tht | Work::Hand, _) if request.assembled.parts() == 0 => Vec::new(),
        (Work::Smt | Work::Tht | Work::Hand, Assembly::Fees(fees)) => by_fees(list, fees, request),
        (Work::Smt | Work::Tht | Work::Hand, Assembly::Counts(counts)) => by_counts(list, counts, request),
        (Work::Test | Work::Ship, _) => vec![QuoteLine::missing(
            what(request.work),
            request.quantity,
            format!("{provider} prices a test only by its description"),
        )],
    }
}

/// The work of a stage as an item.
fn what(work: Work) -> &'static str {
    match work {
        Work::Fab => "boards",
        Work::Smt | Work::Tht | Work::Hand => "assembly",
        Work::Test => "test",
        Work::Ship => "shipping",
    }
}

/// The bare boards.
fn boards(list: &PriceList, request: &QuoteRequest) -> Vec<QuoteLine> {
    let wanted = request.quantity;
    let missing = |why: String| vec![QuoteLine::missing("boards", wanted, why)];
    let board = &request.board;
    if board.flexible {
        return missing(format!(
            "the price list of {} has no flexible boards",
            list.provider
        ));
    }
    let Some(ordered) = list.orderable(wanted) else {
        let most = list.quantities.last().copied().unwrap_or_default();
        return missing(format!(
            "the price list of {} ends at {most} boards",
            list.provider
        ));
    };
    let (finish, chosen) = match &board.finish {
        // What the real quotes were asked for, and the cheapest finish without lead.
        Finish::Open => ("hasl_lead_free", true),
        Finish::Stated(name) => (name.as_str(), false),
    };
    let order = |quantity: u64| Order {
        quantity,
        layers: board.layers,
        finish,
        width_mm: request.width_mm(),
        height_mm: request.height_mm(),
        as_large: list.panel_as_large && request.panel.is_some(),
    };
    let mut lines = match priced(list, &order(ordered), wanted) {
        Ok(lines) => lines,
        Err(Gap::Table(why)) => match around(list, &order, ordered, wanted) {
            Some(line) => vec![line],
            None => return missing(why),
        },
        Err(Gap::Finish(why)) => return missing(why),
    };
    let Some(first) = lines.first_mut() else {
        return missing(format!("the price list of {} has no such board", list.provider));
    };
    if chosen {
        first
            .assumes
            .push("lead-free HASL: the design states no finish".to_owned());
    }
    if finish == "hasl_lead_free" && !has_finish(list, finish) {
        first.assumes.push(format!(
            "lead-free HASL costs what HASL with lead does at {}",
            list.provider
        ));
    }
    let usual = match request.panel {
        None => "FR-4, 1.6 mm, green mask, white print, single boards without a panel",
        Some(_) => "FR-4, 1.6 mm, green mask, white print, a panel of your own as one board",
    };
    first.assumes.push(usual.to_owned());
    let mut open = Vec::new();
    if board.copper.0 > 40_000 {
        open.push(format!(
            "{} µm copper is priced as 35 µm",
            short(board.copper.0 as f64 / 1e3)
        ));
    }
    if (board.thickness.0 - 1_600_000).abs() > 200_000 {
        open.push(format!(
            "{} mm thickness is priced as 1.6 mm",
            short(board.thickness.0 as f64 / 1e6)
        ));
    }
    if let Some(hole) = board.hole.filter(|h| h.0 < 300_000) {
        let mm = short(hole.0 as f64 / 1e6);
        open.push(format!("a hole of {mm} mm is priced as 0.3 mm"));
        first.advice = Some(format!(
            "holes of {mm} mm: below 0.3 mm {} may move the board into a dearer class",
            list.provider
        ));
    }
    if !open.is_empty() {
        first.unverified = Some(open.join("; "));
    }
    let further = request.further_designs();
    if further > 0 {
        let why = format!(
            "what several designs on one panel cost more, only the calculator of {} tells",
            list.provider
        );
        lines.push(QuoteLine::missing("further designs", further, why));
    }
    lines
}

fn has_finish(list: &PriceList, finish: &str) -> bool {
    list.fab.iter().any(|r| r.finish.as_deref() == Some(finish))
}

/// Why a list has no price for an order.
enum Gap {
    /// None of its rules is about the board or the quantity.
    Table(String),
    Finish(String),
}

fn priced(list: &PriceList, order: &Order<'_>, wanted: u64) -> Result<Vec<QuoteLine>, Gap> {
    let covering: Vec<&FabRule> = list.fab.iter().filter(|r| r.covers(order)).collect();
    if !covering.iter().any(|r| r.finish.is_none()) {
        let layers = list
            .fab
            .iter()
            .filter_map(|r| r.layers)
            .collect::<std::collections::BTreeSet<_>>();
        let layers: Vec<String> = layers.iter().map(u32::to_string).collect();
        return Err(Gap::Table(format!(
            "the price list of {} has boards of {} layers",
            list.provider,
            layers.join(" and ")
        )));
    }
    let same = order.finish.starts_with("hasl");
    if !same && !covering.iter().any(|r| r.finish.as_deref() == Some(order.finish)) {
        return Err(Gap::Finish(format!(
            "the price list of {} has no price for the finish {}",
            list.provider, order.finish
        )));
    }
    let mut out = Vec::new();
    for rule in covering {
        if rule.finish.as_deref().is_some_and(|f| f != order.finish) {
            continue;
        }
        let Some(price) = rule.ranged(order) else {
            return Err(Gap::Table(format!(
                "the table of {} has no board of {} cm²",
                list.provider,
                short(order.board_cm2())
            )));
        };
        let mut line = match rule.is_per_board() {
            true => QuoteLine::priced(&rule.item, wanted, order.quantity, price),
            false => QuoteLine::once(&rule.item, price),
        };
        line = line.by_rule(rule.text(order)).from_list(list, &list.sources.fab);
        if !rule.checked {
            line = line.unverified("few quotes were read for it, and none to compare with");
        }
        line.advice = expensive(rule, order);
        out.push(line);
    }
    Ok(out)
}

/// What about the board makes the rule cost more than it has to.
fn expensive(rule: &FabRule, order: &Order<'_>) -> Option<String> {
    let long = order.width_mm.max(order.height_mm);
    if let Some(mm) = rule.side_over_mm.filter(|_| rule.is_per_board()) {
        if long <= mm {
            return Some(
                "a panel of your own: small orders have a special price for single boards only".to_owned(),
            );
        }
        return Some(format!(
            "a side of {} mm: up to {mm} mm small orders have a special price",
            short(long)
        ));
    }
    if rule.finish.as_deref() == Some("enig") {
        return Some("ENIG: lead-free HASL costs less where no part needs a flat finish".to_owned());
    }
    (rule.layers.is_some_and(|l| l > 2) && rule.is_per_board() && rule.finish.is_none())
        .then(|| format!("{} layers: two cost less where the routing fits", order.layers))
}

/// Between two quantities the list has prices for: no less than the smaller order, no more than the larger one.
fn around<'o>(
    list: &PriceList,
    order: &dyn Fn(u64) -> Order<'o>,
    ordered: u64,
    wanted: u64,
) -> Option<QuoteLine> {
    let total = |quantity: &u64| -> Option<(u64, Range)> {
        let lines = priced(list, &order(*quantity), wanted).ok()?;
        Some((*quantity, lines.iter().filter_map(|l| l.price).sum()))
    };
    let (less, low) = list
        .quantities
        .iter()
        .rev()
        .filter(|q| **q < ordered)
        .find_map(total)?;
    let (more, high) = list.quantities.iter().filter(|q| **q > ordered).find_map(total)?;
    Some(
        QuoteLine::priced("boards", wanted, ordered, low.hull(high))
            .by_rule(format!("between the prices of {less} and {more} boards"))
            .from_list(list, &list.sources.fab),
    )
}

impl QuoteProvider for InHouse {
    fn quote(&self, request: &QuoteRequest, _: &QuoteData<'_>) -> Vec<QuoteLine> {
        let quantity = request.quantity;
        match request.work {
            Work::Fab => vec![QuoteLine::missing(
                "boards",
                quantity,
                "nothing says what own boards cost",
            )],
            Work::Test | Work::Ship => {
                vec![
                    QuoteLine::once(what(request.work), Range::ZERO)
                        .assuming("own work at the test is not priced"),
                ]
            }
            Work::Smt | Work::Tht | Work::Hand => {
                let joints = request.assembled.joints() * quantity;
                if joints == 0 {
                    return Vec::new();
                }
                let price = request.per_joint.times(joints as f64);
                let line = QuoteLine::priced("joints", joints, joints, price);
                vec![match request.per_joint.is_zero() {
                    true => line.assuming("own soldering is not priced: the stage has no `per_joint`"),
                    false => line
                        .by_rule(format!("{} per joint", request.per_joint))
                        .sourced_from_context(),
                }]
            }
        }
    }
}

impl QuoteLine {
    fn sourced_from_context(self) -> QuoteLine {
        QuoteLine {
            // Untranslated: a panel shows only sources that are addresses.
            source: "the context".to_owned(),
            ..self
        }
    }
}

impl QuoteProvider for Rules {
    fn quote(&self, request: &QuoteRequest, _: &QuoteData<'_>) -> Vec<QuoteLine> {
        let Some(rules) = &request.rules else {
            let why = format!(
                "there is no price list: write `quote {} for {} {{ .. }}`",
                request.by,
                request.stage.split('-').next().unwrap_or_default()
            );
            return vec![QuoteLine::missing(what(request.work), request.quantity, why)];
        };
        by_rules(rules, request)
    }
}

/// `max(minimum, setup + stencil + n * (per_board + parts * per_part + joints * per_joint) + unique * per_unique_part)`,
/// spec section 10.4.
pub(super) fn by_rules(rules: &RuleSheet, request: &QuoteRequest) -> Vec<QuoteLine> {
    let n = request.quantity;
    let work = &request.assembled;
    let source = format!("quote {}", request.by);
    let of = |item: &str, each: Range, pieces: u64| {
        let line = QuoteLine::priced(item, pieces, pieces, each.times(pieces as f64));
        let rule = match pieces {
            1 => each.to_string(),
            _ => format!("{each} × {pieces}"),
        };
        line.by_rule(rule)
    };
    let all = [
        of("setup", rules.setup, 1),
        of("stencil", rules.stencil, 1),
        of("boards", rules.per_board, n),
        of("parts placed", rules.per_part, work.parts() * n),
        of("joints", rules.per_joint, work.joints() * n),
        of("unique parts", rules.per_unique_part, work.unique_parts),
    ];
    let mut lines: Vec<QuoteLine> = all
        .into_iter()
        .filter(|l| l.price.is_some_and(|p| !p.is_zero()))
        .collect();
    let sum: Range = lines.iter().filter_map(|l| l.price).sum();
    let total = sum.at_least(rules.minimum);
    if total != sum {
        let terms: Vec<String> = lines.iter().map(|l| format!("{} {}", l.item, l.rule)).collect();
        lines = vec![
            QuoteLine::once(what(request.work), total)
                .by_rule(format!("at least {}, for {}", rules.minimum, terms.join(" + ")))
                .advised(format!(
                    "the minimum order of {}: the work alone comes to {sum}, more boards cost little",
                    rules.minimum
                )),
        ];
    }
    if lines.is_empty() {
        lines.push(QuoteLine::once(what(request.work), Range::ZERO));
    }
    for line in &mut lines {
        line.source.clone_from(&source);
    }
    lines
}
