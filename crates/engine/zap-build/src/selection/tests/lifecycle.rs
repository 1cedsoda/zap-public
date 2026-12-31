//! The life of the parts that are bought (spec section 10.8): who says what of it, and what a release refuses.

use zap_base::diag::Severity;
use zap_base::units::DisplayOptions;
use zap_solvers::supply::{Lifecycle, Snapshot};

use super::second_sources::{ALONE, MAIN, NAMED, regulated, sold};
use super::{Files, build, lock};
use crate::Checks;
use crate::ready::Cause;

fn selling(state: Lifecycle) -> Snapshot {
    let mut out = sold(&[NAMED]);
    for offer in out.parts.values_mut().flatten() {
        offer.lifecycle = state;
    }
    out
}

fn with_part(files: &mut Files, from: &str, to: &str) {
    let parts = files["src/parts.zap"].replacen(from, to, 1);
    assert_ne!(parts, files["src/parts.zap"]);
    files.insert("src/parts.zap".to_owned(), parts);
}

/// The regulator, whose component also states `fact`.
fn stating(fact: &str) -> Files {
    let mut files = regulated(MAIN);
    let stated = format!("  out i_max: Current = 600mA\n  {fact}\n");
    with_part(&mut files, "  out i_max: Current = 600mA\n", &stated);
    let import = "use std::parts::PartId\nuse std::design::*\n";
    with_part(&mut files, "use std::parts::PartId\n", import);
    files
}

fn released(files: &mut Files) {
    let contexts = files["src/contexts.zap"].replace(
        ALONE,
        "context Alone extends Proto { quantity: 10\n  release: true }",
    );
    files.insert("src/contexts.zap".to_owned(), contexts);
}

/// What a build says of the life of its parts, and what its parts list says of the regulator.
fn said(files: &Files) -> (Vec<(String, Severity)>, String) {
    let build = build(files, "Alone");
    let found = &build.analysis(Checks::Design).diagnostics;
    let of = found.iter().filter(|d| {
        let code = d.code.as_str();
        code.starts_with("market.") || code.starts_with("release.")
    });
    let found = of.map(|d| (d.code.as_str().to_owned(), d.severity)).collect();
    let lines = build.bom(&DisplayOptions::default());
    let line = lines.iter().find(|l| l.mpn.is_some()).unwrap();
    (found, line.market_text().to_owned())
}

fn warned(code: &str) -> Vec<(String, Severity)> {
    vec![(code.to_owned(), Severity::Warning)]
}

#[test]
fn what_the_supply_says_reaches_the_parts_list_and_the_check() {
    let cases = [
        (Lifecycle::Active, "active", vec![]),
        (
            Lifecycle::Nrnd,
            "not recommended for new designs",
            warned("market.nrnd"),
        ),
        (Lifecycle::LastTimeBuy, "last orders", warned("market.nrnd")),
        (Lifecycle::Obsolete, "obsolete", warned("market.obsolete")),
        (Lifecycle::Unknown, "unknown", vec![]),
    ];
    for (state, text, expected) in cases {
        let mut files = regulated(MAIN);
        lock(&mut files, "Alone", &selling(state));
        assert_eq!(said(&files), (expected, text.to_owned()), "{state:?}");
    }
}

#[test]
fn a_datasheet_counts_without_supply_data_and_the_worse_of_two_wins() {
    let nrnd = "market(nrnd, because: \"ds page 1\")";
    let text = "not recommended for new designs";
    let mut files = stating(nrnd);
    assert_eq!(said(&files), (warned("market.nrnd"), text.to_owned()));
    lock(&mut files, "Alone", &selling(Lifecycle::Active));
    assert_eq!(said(&files), (warned("market.nrnd"), text.to_owned()));
    lock(&mut files, "Alone", &selling(Lifecycle::Obsolete));
    assert_eq!(said(&files), (warned("market.obsolete"), "obsolete".to_owned()));
}

#[test]
fn the_last_day_of_orders_makes_a_part_obsolete_when_it_is_past() {
    let contexts = |files: &mut Files| {
        let text = files["src/contexts.zap"].replace(
            ALONE,
            "context Alone extends Proto { quantity: 10\n  date: 2027-01-01 }",
        );
        files.insert("src/contexts.zap".to_owned(), text);
    };
    for (day, text, code) in [
        ("2027-03-01", "last orders until 2027-03-01", "market.nrnd"),
        ("2026-12-31", "obsolete", "market.obsolete"),
    ] {
        let mut files = stating(&format!("market(last_buy({day}), because: \"notice\")"));
        contexts(&mut files);
        assert_eq!(said(&files), (warned(code), text.to_owned()), "{day}");
    }
}

#[test]
fn a_release_refuses_what_is_obsolete_or_unchecked_and_shows_what_nobody_knows() {
    let mut files = regulated(MAIN);
    released(&mut files);
    lock(&mut files, "Alone", &selling(Lifecycle::Obsolete));
    let (found, _) = said(&files);
    let errors: Vec<&str> = found
        .iter()
        .filter(|(_, s)| *s == Severity::Error)
        .map(|(code, _)| code.as_str())
        .collect();
    assert_eq!(errors, ["market.obsolete", "release.unverified"], "{found:?}");

    with_part(
        &mut files,
        "mpn: \"REG1\" }",
        "mpn: \"REG1\", source: Datasheet }",
    );
    lock(&mut files, "Alone", &selling(Lifecycle::Unknown));
    let (found, _) = said(&files);
    assert_eq!(found, [("release.unstated".to_owned(), Severity::Info)]);
    let ready = build(&files, "Alone").ready();
    let look = |code: &str| {
        let mut looks = ready.looks.iter();
        looks.any(|r| r.cause == Cause::Look && r.finding.code.as_str() == code)
    };
    assert!(look("market.unknown") && look("release.unstated"), "{ready:?}");
    let blocked = |area: &str| {
        ready
            .blocks
            .iter()
            .any(|r| r.finding.code.as_str().starts_with(area))
    };
    assert!(!blocked("market.") && !blocked("release."), "{ready:?}");
}
