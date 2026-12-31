//! Assembly by published prices: fees for each step (JLCPCB) and prices by the numbers of parts (PCBWay).

use std::collections::BTreeSet;

use super::list::{Counts, Fees, PriceList, spread, step, tiered};
use super::{QuoteLine, QuoteRequest, Range};

/// The fees are a published table; no quote with files was made against it.
const PUBLISHED_ONLY: &str = "a published fee: a quote to compare with needs the files of a board";

/// JLCPCB: the economic kind where the board allows it, else the standard one.
pub(super) fn by_fees(list: &PriceList, fees: &Fees, request: &QuoteRequest) -> Vec<QuoteLine> {
    /// The smallest order that is assembled.
    const FEWEST: u64 = 2;
    let work = &request.assembled;
    let boards = request.quantity.max(FEWEST);
    let scored = request.panel.as_ref().is_some_and(|p| p.scored);
    let economic = work.sides <= 1 && boards <= fees.economic.up_to && !work.standard && !scored;
    let ranged = |usd: f64| spread(usd, fees.spread);
    let widened = |r: Range| {
        let [low, high] = fees.spread;
        Range::usd(r.min().to_f64() * low, r.max().to_f64() * high)
    };
    let sides = f64::from(work.sides.max(1));
    let further = request.further_designs();
    let mut out = Vec::new();
    let is_smt = work.smd_parts > 0;

    if economic {
        let e = &fees.economic;
        out.push(QuoteLine::once("setup, economic assembly", ranged(e.setup)).by_rule(e.setup.to_string()));
        if is_smt {
            out.push(QuoteLine::once("stencil", ranged(e.stencil)).by_rule(e.stencil.to_string()));
        }
        out.extend(designs(further, e.further_design, 1.0, ranged));
        // What the library has at hand is on the machine already.
        let loaded: BTreeSet<&str> = request
            .purchases
            .iter()
            .filter(|p| p.class.as_ref().is_none_or(|c| !e.feeder_free.contains(c)))
            .map(|p| p.part.as_str())
            .collect();
        let known = request.purchases.iter().any(|p| p.class.is_some());
        let count = (loaded.len() as u64).min(work.unique_parts);
        if count > 0 {
            let line = QuoteLine::priced(
                "feeders for extended parts",
                count,
                count,
                ranged(e.feeder * count as f64),
            )
            .by_rule(format!(
                "{} per unique part that is not basic or preferred",
                e.feeder
            ))
            .advised(format!(
                "{count} parts are not basic or preferred: each that can be replaced by one saves {}",
                e.feeder
            ));
            out.push(match known {
                true => line,
                false => line.assuming("parts without a class in the library are extended"),
            });
        }
    } else {
        let s = &fees.standard;
        let why = match work.sides > 1 {
            true => "parts on both sides: one side can be assembled at the economic price up to 50 boards"
                .to_owned(),
            false if boards > fees.economic.up_to => format!(
                "more than {} boards are assembled the standard way",
                fees.economic.up_to
            ),
            false => {
                "the stage states the standard service; the economic one costs less for this board".to_owned()
            }
        };
        let why = match scored && work.sides <= 1 {
            true => {
                "the economic service takes no panels with V-scores: tabs cost less to assemble".to_owned()
            }
            false => why,
        };
        out.push(
            QuoteLine::once("setup, standard assembly", ranged(s.setup * sides))
                .by_rule(format!("{} per side", s.setup))
                .advised(why),
        );
        if is_smt {
            out.push(
                QuoteLine::once("stencil", ranged(s.stencil * sides))
                    .by_rule(format!("{} per side", s.stencil)),
            );
        }
        out.extend(designs(further, s.further_design, sides, ranged));
        let unique = work.unique_parts;
        out.push(
            QuoteLine::priced("feeders", unique, unique, ranged(s.feeder * unique as f64))
                .by_rule(format!("{} per unique part", s.feeder)),
        );
        out.push(
            QuoteLine::once("fixtures", ranged(step(&s.fixtures, boards)))
                .by_rule(format!("for {boards} boards")),
        );
        let cm2 = request.width_mm() * request.height_mm() / 100.0;
        let packing = s.packing + s.packing_per_cm2 * cm2 * boards as f64;
        out.push(QuoteLine::once("packing", ranged(packing)));
        let short_side = request.width_mm().min(request.height_mm());
        if short_side < s.smallest_mm {
            let line = QuoteLine::missing(
                "rails or panel",
                1,
                format!(
                    "standard assembly needs {} mm a side; what a panel costs, only a quote with files tells",
                    s.smallest_mm
                ),
            );
            out.push(match request.panel {
                Some(_) => line,
                None => {
                    line.advised("put several boards on a panel: they also share the least charge per board")
                }
            });
        }
    }

    let joints = work.smt_joints * boards;
    if joints > 0 {
        let tiers = if economic {
            &fees.smt_joint_economic
        } else {
            &fees.smt_joint
        };
        let all = tiered(tiers, joints);
        let least = match economic {
            true => 0.0,
            false => fees.standard.minimum_per_board * boards as f64,
        };
        let price = all.at_least(Range::point(least));
        let mut line = QuoteLine::priced(
            "SMT joints",
            work.smt_joints * request.quantity,
            joints,
            widened(price),
        )
        .by_rule(tier_text(tiers, joints));
        if price != all {
            line.rule = format!("at least {} a board", fees.standard.minimum_per_board);
        }
        out.push(line);
    }
    let joints = work.tht_joints * boards;
    if joints > 0 {
        out.push(
            QuoteLine::priced(
                "hand-soldered joints",
                work.tht_joints * request.quantity,
                joints,
                widened(tiered(&fees.tht_joint, joints)),
            )
            .by_rule(tier_text(&fees.tht_joint, joints)),
        );
        out.push(
            QuoteLine::once("hand-soldering labour", ranged(fees.tht_labour))
                .by_rule(fees.tht_labour.to_string())
                .advised(format!(
                    "{} through-hole parts are soldered by hand",
                    work.tht_parts
                )),
        );
    }
    let hidden = work.hidden_parts * boards;
    if hidden > 0 {
        out.push(
            QuoteLine::priced(
                "X-ray inspection",
                work.hidden_parts * request.quantity,
                hidden,
                widened(tiered(&fees.xray, hidden)),
            )
            .by_rule(tier_text(&fees.xray, hidden))
            .advised(format!(
                "parts with their joints under the body: {} a board",
                work.hidden_parts
            )),
        );
    }
    if request.width_mm() * request.height_mm() / 100.0 > fees.large_over_cm2 {
        out.push(
            QuoteLine::once("large board", ranged(fees.large))
                .by_rule(format!("above {} cm²", fees.large_over_cm2)),
        );
    }
    out.push(
        QuoteLine::once(
            "confirming the placement",
            Range::usd(0.0, fees.confirm_placement * fees.spread[1]),
        )
        .by_rule(format!("{} if you ask for it", fees.confirm_placement)),
    );
    if let Some(first) = out.first_mut() {
        first.assumes.push("no part is smaller than 0402".to_owned());
        if boards > request.quantity {
            first
                .assumes
                .push(format!("{FEWEST} boards are the fewest that are assembled"));
        }
    }
    let page = &list.sources.assembly;
    out.into_iter()
        .map(|line| line.from_list(list, page).unverified(PUBLISHED_ONLY))
        .collect()
}

/// What more than one design on a panel costs.
fn designs(further: u64, usd: f64, sides: f64, ranged: impl Fn(f64) -> Range) -> Option<QuoteLine> {
    let price = ranged(usd * sides * further as f64);
    let line = QuoteLine::priced("assembly of further designs", further, further, price);
    let rule = match sides > 1.0 {
        true => format!("{usd} per design and side"),
        false => format!("{usd} per design"),
    };
    (further > 0).then(|| line.by_rule(rule))
}
/// The prices of one piece that hold for `pieces`.
fn tier_text(tiers: &[super::list::Tier], pieces: u64) -> String {
    let last = step(tiers, pieces);
    match tiers.first() {
        Some((_, first)) if first.total_cmp(&last).is_ne() => format!("{first} down to {last} each"),
        _ => format!("{last} each"),
    }
}

/// PCBWay: one price up to a few boards, then by the numbers of parts.
pub(super) fn by_counts(list: &PriceList, counts: &Counts, request: &QuoteRequest) -> Vec<QuoteLine> {
    let work = &request.assembled;
    let n = request.quantity;
    let page = &list.sources.assembly;
    let said = |line: QuoteLine| {
        let line = line
            .from_list(list, page)
            .assuming("PCBWay reviews the final price, and names that of the parts only for a parts list");
        match work.sides > 1 {
            true => line.unverified("parts on both sides are priced as on one"),
            false => line,
        }
    };
    let few = &counts.few;
    if n <= few.up_to {
        let base = if work.fine_parts > 0 { few.fine } else { few.plain };
        let is_simple = work.parts() <= few.simple_up_to_parts;
        let price = match is_simple {
            true => spread(base, counts.spread),
            false => Range::usd(base * counts.spread[0], few.larger_up_to * counts.spread[1]),
        };
        let mut line = QuoteLine::once("assembly", price).by_rule(match is_simple {
            true => format!("{base} for up to {} boards", few.up_to),
            false => format!("{base} .. {} for up to {} boards", few.larger_up_to, few.up_to),
        });
        if work.fine_parts > 0 {
            line = line.advised(format!(
                "{} fine-pitch parts: without any, up to {} boards cost {} instead of {}",
                work.fine_parts, few.up_to, few.plain, few.fine
            ));
        }
        return vec![said(line)];
    }
    let numbers = [
        1,
        work.unique_parts,
        work.smd_parts,
        work.fine_parts,
        work.tht_parts,
    ];
    let items = [
        "order",
        "unique parts",
        "SMD parts",
        "fine-pitch parts",
        "through-hole parts",
    ];
    let row = |s: &[f64; 6]| -> [f64; 5] {
        let [_, order, unique, smd, fine, tht] = *s;
        let [one, u, s, f, t] = numbers.map(|n| n as f64);
        [order * one, unique * u, smd * s, fine * f, tht * t]
    };
    let above = counts.steps.iter().find(|s| s[0] >= n as f64);
    let below = counts.steps.iter().rev().find(|s| s[0] <= n as f64);
    let Some(above) = above else {
        let most = counts.steps.last().map_or(0.0, |s| s[0]);
        let why = format!("the price list of {} ends at {most} boards", list.provider);
        return vec![QuoteLine::missing("assembly", n, why)];
    };
    let exact = below.is_some_and(|b| b[0] >= above[0]);
    if exact {
        let lines = items
            .iter()
            .zip(row(above))
            .zip(numbers)
            .filter(|((_, usd), _)| *usd > 0.0);
        let priced = lines.map(|((item, usd), pieces)| {
            let line = QuoteLine::priced(*item, pieces, pieces, spread(usd, counts.spread));
            let line = line.by_rule(format!(
                "{} for {n} boards",
                super::list::short(usd / pieces.max(1) as f64)
            ));
            let line = said(line);
            match *item == "fine-pitch parts" {
                true => line.advised("a part with a fine pitch costs more to place than any other"),
                false => line,
            }
        });
        return priced.collect();
    }
    let total = |s: &[f64; 6]| row(s).iter().sum::<f64>();
    let (high_at, high) = (above[0], total(above));
    let (low_at, low) = below.map_or((few.up_to as f64, few.plain), |b| (b[0], total(b)));
    let straight = low + (high - low).max(0.0) * (n as f64 - low_at) / (high_at - low_at);
    let price = Range::usd(straight * counts.spread[0], high.max(low) * counts.spread[1]);
    vec![said(QuoteLine::once("assembly", price).by_rule(format!(
        "between the prices of {low_at} and {high_at} boards"
    )))]
}
