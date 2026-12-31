use zap_base::num::Nm;
use zap_base::world::Date;

use super::list::{Freight, PUBLISHED, PriceList, tiered};
use super::providers::by_rules;
use super::*;
use crate::solver::{Ask, Bounds, Budget, PinFile, Request, Solver, State, run};

fn board(width_mm: f64, height_mm: f64) -> BoardFacts {
    let nm = |mm: f64| Nm((mm * 1e6).round() as i64);
    BoardFacts {
        width: nm(width_mm),
        height: nm(height_mm),
        thickness: nm(1.6),
        layers: 2,
        finish: Finish::Open,
        copper: Nm(35_000),
        hole: Some(Nm(300_000)),
        flexible: false,
    }
}

/// The sensor node as the real quotes were asked for.
fn node(work: Work, by: &str, quantity: u64) -> QuoteRequest {
    QuoteRequest {
        stage: match work {
            Work::Fab => "fab",
            _ => "smt",
        }
        .to_owned(),
        work,
        by: by.to_owned(),
        quantity,
        board: board(64.2, 40.2),
        panel: None,
        assembled: Assembled {
            standard: false,
            sides: 1,
            smd_parts: 33,
            tht_parts: 0,
            unique_parts: 23,
            unique_tht: 0,
            smt_joints: 130,
            tht_joints: 0,
            fine_parts: 1,
            hidden_parts: 0,
        },
        per_joint: Range::ZERO,
        rules: None,
        custom: false,
        purchases: Vec::new(),
        inbound: Vec::new(),
        from: None,
    }
}

fn data() -> QuoteData<'static> {
    QuoteData { lists: published() }
}

fn total(request: &QuoteRequest) -> Range {
    let lines = lines(request, &data());
    assert!(lines.iter().all(|l| l.missing.is_none()), "{lines:?}");
    lines.iter().filter_map(|l| l.price).sum()
}

/// The quotes a file of `research/quotes` (not public: `tools/data.py`) has for the two-layer node, by number of boards.
fn real(file: &str, is_node: impl Fn(&serde_json::Value) -> bool) -> Vec<(u64, f64)> {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../research/quotes/2026-12-25/"
    );
    let text = std::fs::read_to_string(format!("{dir}{file}")).unwrap();
    let all: serde_json::Value = serde_json::from_str(&text).unwrap();
    let of = |q: &serde_json::Value| (q["quantity"].as_u64().unwrap(), q["total_usd"].as_f64().unwrap());
    let quotes = all["quotes"].as_array().unwrap().iter();
    quotes.filter(|q| is_node(q)).map(of).collect()
}

fn is_node_board(q: &serde_json::Value) -> bool {
    q["layers"] == 2 && q["size_mm"][0] == 64.2 && !q["finish"].as_str().unwrap().contains("ENIG")
}

/// The node's own quotes are left out of what the price lists are made from.
fn contains_all(real: &[(u64, f64)], work: Work, by: &str) {
    for at in [5, 50, 500] {
        assert!(real.iter().any(|(n, _)| *n == at), "no real quote for {at}");
    }
    for (quantity, usd) in real {
        let ours = total(&node(work, by, *quantity));
        assert!(
            ours.contains(*usd),
            "{by}, {quantity} boards: {usd} is not in {ours}"
        );
        // A range that holds everything says nothing. Between two quantities that were read it may be wider.
        let widest = if [5, 50, 500].contains(quantity) { 1.6 } else { 2.0 };
        assert!(
            ours.max().to_f64() < ours.min().to_f64() * widest,
            "{by}, {quantity}: {ours}"
        );
    }
}

#[test]
fn every_published_list_is_read() {
    assert_eq!(published().len(), PUBLISHED.len());
    for list in published() {
        assert!(list.valid_until().is_some() && !list.quantities.is_empty());
    }
}

#[test]
#[ignore = "needs quotes that are not public: tools/data.py pull"]
fn real_board_quotes_of_the_sensor_node_are_in_our_ranges() {
    // JLCPCB asks less for HASL with lead; what a board without a stated finish is priced with is lead-free.
    let is_lead_free = |q: &serde_json::Value| is_node_board(q) && q["finish"] == "LeadFree HASL";
    contains_all(&real("jlcpcb-pcb.json", is_lead_free), Work::Fab, "Jlcpcb");
    contains_all(&real("pcbway-pcb.json", is_node_board), Work::Fab, "Pcbway");
}

#[test]
#[ignore = "needs quotes that are not public: tools/data.py pull"]
fn real_assembly_quotes_of_the_sensor_node_are_in_our_ranges() {
    let is_node = |q: &serde_json::Value| {
        q["unique_parts"] == 23 && q["smd_parts"] == 33 && q["bga_qfp_parts"] == 1 && q["tht_parts"] == 0
    };
    contains_all(&real("pcbway-assembly.json", is_node), Work::Smt, "Pcbway");
}

#[test]
fn boards_are_ordered_in_the_quantities_there_are() {
    let lines = lines(&node(Work::Fab, "Jlcpcb", 7), &data());
    let boards = lines.iter().find(|l| l.item.starts_with("boards")).unwrap();
    assert_eq!((boards.qty, boards.ordered, boards.leftover()), (7, 10, 3));
    let too_many = super::lines(&node(Work::Fab, "Jlcpcb", 5000), &data());
    assert!(too_many[0].missing.is_some());
}

#[test]
fn a_board_no_list_has_is_not_guessed() {
    let mut request = node(Work::Fab, "Jlcpcb", 50);
    request.board.layers = 6;
    assert!(
        lines(&request, &data())[0]
            .missing
            .as_ref()
            .unwrap()
            .contains("layers")
    );
    request.board.layers = 2;
    request.board.finish = Finish::Stated("osp".to_owned());
    assert!(
        lines(&request, &data())[0]
            .missing
            .as_ref()
            .unwrap()
            .contains("osp")
    );
}

/// Spec section 10.4: `max(minimum, setup + stencil + n * (per_board + parts * per_part + joints * per_joint) + unique *
/// per_unique_part)`.
#[test]
fn a_price_list_in_zap_follows_the_formula() {
    let rules = RuleSheet {
        setup: Range::point(180.0),
        per_unique_part: Range::point(2.5),
        per_joint: Range::usd(0.012, 0.018),
        stencil: Range::point(45.0),
        minimum: Range::point(250.0),
        ..RuleSheet::default()
    };
    let sum = |n| -> Range {
        by_rules(&rules, &node(Work::Smt, "EmsBerlin", n))
            .iter()
            .filter_map(|l| l.price)
            .sum()
    };
    // 180 + 45 + 23 * 2.5 = 282.50, and 130 joints a board.
    assert_eq!(sum(10), Range::usd(298.1, 305.9));
    let small = RuleSheet {
        minimum: Range::point(300.0),
        ..rules.clone()
    };
    let lines = by_rules(&small, &node(Work::Smt, "EmsBerlin", 10));
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].price, Some(Range::usd(300.0, 305.9)));
    assert!(lines[0].advice.is_some());
}

#[test]
fn a_provider_without_a_list_says_so() {
    let mut request = node(Work::Smt, "EmsBerlin", 10);
    request.custom = true;
    let lines = lines(&request, &data());
    assert!(
        lines[0]
            .missing
            .as_ref()
            .unwrap()
            .contains("quote EmsBerlin for smt")
    );
}

#[test]
fn a_shelf_part_costs_nothing_and_a_minimum_order_leaves_some_over() {
    let part = |on_hand, ordered| Purchase {
        part: "RC0402".to_owned(),
        offer: "JLCPCB C1".to_owned(),
        needed: 20,
        on_hand,
        ordered,
        price: Ok(Range::point(0.5)),
        class: Some("basic".to_owned()),
        date: Date::parse("2026-12-20").ok(),
        in_stock: true,
    };
    let mut request = node(Work::Hand, "InHouse", 10);
    request.purchases = vec![part(20, 0)];
    let lines = lines(&request, &data());
    assert!(lines.iter().all(|l| l.item != "RC0402"));
    request.purchases = vec![part(5, 100)];
    let lines = super::lines(&request, &data());
    let line = lines.iter().find(|l| l.item == "RC0402").unwrap();
    assert_eq!((line.qty, line.ordered, line.leftover()), (15, 100, 85));
    assert_eq!(line.valid_until.as_deref(), Some("2027-01-19"));
}

#[test]
fn what_is_sent_to_a_provider_is_a_line() {
    let mut request = node(Work::Smt, "Jlcpcb", 10);
    request.inbound = vec![Inbound::Boards("Pcbway".to_owned()), Inbound::Parts];
    let lines = lines(&request, &data());
    let sent: Vec<&QuoteLine> = lines.iter().filter(|l| l.item.contains(" to Jlcpcb")).collect();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|l| l.price.is_some() && l.unverified.is_some()));
}

#[test]
fn tiers_hold_both_readings_of_the_page() {
    let tiers = [(Some(10), 2.0), (None, 1.0)];
    assert_eq!(tiered(&tiers, 10), Range::point(20.0));
    assert_eq!(tiered(&tiers, 15), Range::usd(15.0, 25.0));
    let freight = Freight {
        kg_usd: vec![(1.0, 10.0)],
        spread: [0.5, 1.5],
        checked: false,
    };
    assert_eq!(freight.price(0.4), Some(Range::usd(5.0, 15.0)));
    assert_eq!(freight.price(2.0), None);
}

#[test]
fn amounts_are_read_back_as_written() {
    for text in ["3.04 .. 3.46", "0.0016", "250.00"] {
        assert_eq!(text.parse::<Range>().unwrap().to_string(), text);
    }
    assert!("much".parse::<Range>().is_err());
    assert_eq!(Money::usd(1.005).cents(), "1.01");
}

#[test]
fn a_quote_is_made_when_asked_and_stale_when_its_input_changes() {
    let requests = [node(Work::Fab, "Jlcpcb", 5), node(Work::Fab, "Jlcpcb", 50)];
    let input = QuoteInput {
        requests: &requests,
        data: data(),
    };
    let ask = |ask, file: Option<&PinFile>, input: &QuoteInput<'_>| {
        let request = Request {
            user: "Proto",
            ask,
            frozen: false,
            budget: Budget::default(),
        };
        run(&QuoteSolver, input, file, request)
    };
    let made = ask(&Ask::Solve(Bounds::All), None, &input);
    assert_eq!(made.state, State::Solved);
    let file = made.pinned(None, QuoteSolver::ID, "Proto").unwrap();
    let file = PinFile::from_text(&file.to_text()).unwrap();
    let again = ask(&Ask::Build, Some(&file), &input);
    assert_eq!(
        (again.state, &again.result.items),
        (State::Reused, &made.result.items)
    );
    let found = quotes(again.result.results().map(|(_, l)| l));
    assert_eq!(found.iter().map(|q| q.boards).collect::<Vec<_>>(), [5, 50]);
    assert_eq!(found[1].valid_until().unwrap().to_string(), "2027-01-24");
    let mut larger = requests.clone();
    larger[0].board.width = Nm(70_000_000);
    let input = QuoteInput {
        requests: &larger,
        data: data(),
    };
    assert_eq!(ask(&Ask::Build, Some(&file), &input).state, State::Stale);
}

#[test]
fn a_list_with_an_unknown_field_is_refused() {
    let text = PUBLISHED[0].replacen("\"read\"", "\"seen\"", 1);
    assert!(PriceList::from_json(&text).is_err());
}
