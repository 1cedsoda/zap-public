use super::*;
use crate::altium::pcb::{Class, Stacked};
use crate::altium::record::Record;

fn rule(kind: &str, name: &str, priority: i64, scopes: [&str; 2], fields: &str) -> Rule {
    Rule {
        kind: kind.to_owned(),
        name: name.to_owned(),
        enabled: true,
        priority,
        scopes: scopes.map(str::to_owned),
        outline: Vec::new(),
        record: Record::parse(format!("|{fields}").as_bytes()),
    }
}

/// The nets GND, VBUS, D_P and D_N; VBUS is in the class Power, the last two are the pair D.
fn board(rules: Vec<Rule>) -> Board {
    let copper = |layer, name: &str| Stacked::Copper {
        layer,
        name: name.to_owned(),
        thickness: 0,
    };
    Board {
        nets: ["GND", "VBUS", "D_P", "D_N"].map(str::to_owned).to_vec(),
        classes: vec![Class {
            name: "Power".to_owned(),
            kind: 0,
            members: vec!["VBUS".to_owned()],
        }],
        pairs: vec![("D".to_owned(), "D_P".to_owned(), "D_N".to_owned())],
        stack: vec![
            copper(TOP, "Parts"),
            copper(2, "Signal 1"),
            copper(BOTTOM, "Bottom Layer"),
        ],
        rules,
        ..Board::default()
    }
}

fn net(net: &str) -> Subject<'_> {
    Subject {
        net: Some(net),
        ..Subject::default()
    }
}

#[test]
fn a_scope_is_asked_about_nets_pours_and_layers() {
    let b = board(Vec::new());
    let of = |scope: &str, subject| holds(&b, scope, subject);
    assert_eq!(of("All", net("GND")), Some(true));
    assert_eq!(of("innet('gnd')", net("GND")), Some(true));
    assert_eq!(of("InNetClass('Power') Or InNet('GND')", net("D_P")), Some(false));
    assert_eq!(
        of("(InDifferentialPairClass('All Differential Pairs'))", net("D_N")),
        Some(true)
    );
    assert_eq!(
        of("Not InDifferentialPair('D') And InNetClass('Power')", net("VBUS")),
        Some(true)
    );
    let pour = Subject {
        net: Some("GND"),
        pour: Some("GND_L1"),
        layer: Some(2),
    };
    assert_eq!(
        of("InNamedPolygon('GND_L1') And OnLayer('Signal 1')", pour),
        Some(true)
    );
    assert_eq!(of("OnLayer('Bottom Layer')", pour), Some(false));
}

#[test]
fn what_a_scope_asks_beyond_that_is_not_known() {
    let b = board(Vec::new());
    assert_eq!(holds(&b, "InComponent('U1')", net("GND")), None);
    // One side is enough where it decides.
    assert_eq!(
        holds(&b, "InComponent('U1') Or InNet('GND')", net("GND")),
        Some(true)
    );
    assert_eq!(
        holds(&b, "InComponent('U1') And InNet('GND')", net("VBUS")),
        Some(false)
    );
    // No query at all.
    assert_eq!(holds(&b, "InNet('GND') )", net("GND")), None);
    assert_eq!(holds(&b, "", net("GND")), None);
}

#[test]
fn a_limit_is_the_least_that_any_rule_allows() {
    let rules = vec![
        rule(
            "Width",
            "Width",
            2,
            ["All", "All"],
            "MINLIMIT=10mil|PREFEREDWIDTH=10mil|MAXLIMIT=50mil",
        ),
        rule(
            "Width",
            "Thin",
            1,
            ["InNet('GND')", "All"],
            "MINLIMIT=5mil|PREFEREDWIDTH=6mil|MAXLIMIT=8mil",
        ),
    ];
    let lifted = lift(&board(rules));
    // 5 mil are 127 um; what is as wide but for the grid passes.
    assert_eq!(lifted.target, ["min_track: 0.126mm", "track: 0.254mm"]);
    // What has no field of its own is kept in words, that of the net as a whole.
    assert_eq!(
        lifted.notes,
        [
            "Rule Thin (Width), for InNet('GND'): MAXLIMIT=8mil, MINLIMIT=5mil, PREFEREDWIDTH=6mil",
            "Rule Width (Width), for All: MAXLIMIT=50mil",
            "Differential pair D: D_P, D_N",
        ]
    );
    assert_eq!(lifted.classes, [("Power".to_owned(), vec!["VBUS".to_owned()])]);
}

#[test]
fn a_rule_that_is_switched_off_or_unknown_is_a_note() {
    let mut off = rule("Width", "Old", 1, ["All", "All"], "MINLIMIT=1mil");
    off.enabled = false;
    let rules = vec![
        off,
        rule(
            "Teardrops",
            "T",
            1,
            ["IsVia", "IsTrack"],
            "STYLE=Curved|SELECTION=FALSE|COMMENT=ask",
        ),
    ];
    let lifted = lift(&board(rules));
    assert!(lifted.target.is_empty());
    assert_eq!(
        lifted.notes[..2],
        [
            "Rule T (Teardrops), for IsVia against IsTrack: STYLE=Curved (ask)",
            "Rule Old (Width), switched off, for All: MINLIMIT=1mil",
        ]
    );
}

#[test]
fn a_clearance_between_two_kinds_of_figure_counts_for_pours_and_limits() {
    let own = "GAP=4mil|OBJECTCLEARANCES=ClearanceObj_Track-ClearanceObj_Poly:78740;ClearanceObj_Via-ClearanceObj_Via:35000";
    let pairs = "GAP=8mil|OBJECTCLEARANCES=ClearanceObj_Track-ClearanceObj_Poly:314961";
    let b = board(vec![
        rule("Clearance", "general", 2, ["All", "All"], own),
        rule(
            "Clearance",
            "pairs",
            1,
            ["InNamedPolygon('P')", "IsDifferentialPair"],
            pairs,
        ),
    ]);
    let subject = Subject {
        net: Some("GND"),
        pour: Some("P"),
        layer: Some(TOP),
    };
    assert_eq!(pour(&b, subject).clearance, Nm(200_000));
    assert_eq!(least(&b, "min_clearance"), Some(Nm(88_900)));
    let rule = beside(&b, subject, "D_P").unwrap();
    assert_eq!(
        (off(rule, "Track"), off(rule, "Via")),
        (Some(Nm(800_000)), Some(Nm(203_200)))
    );
    assert_eq!(beside(&b, subject, "VBUS").unwrap().name, "general");
}

#[test]
fn a_pour_meets_its_pads_as_the_first_rule_over_it_says() {
    let relief = "SMDPAD.CONNECTSTYLE=Relief|SMDPAD.AIRGAPWIDTH=8mil|SMDPAD.RELIEFCONDUCTORWIDTH=12mil";
    let b = board(vec![
        rule("PolygonConnect", "all", 2, ["All", "All"], relief),
        rule(
            "PolygonConnect",
            "power",
            1,
            ["InNetClass('Power')", "All"],
            "CONNECTSTYLE=Direct",
        ),
    ]);
    let on = |net| {
        pour(
            &b,
            Subject {
                net: Some(net),
                pour: Some("P"),
                layer: Some(TOP),
            },
        )
        .relief
    };
    assert_eq!(on("GND"), Some((Nm(304_800), Nm(203_200))));
    assert_eq!(on("VBUS"), None);
}

#[test]
fn lengths_are_matched_in_pairs_or_all_together() {
    let b = board(vec![
        rule(
            "MatchedLengths",
            "within",
            1,
            ["IsDifferentialPair", "All"],
            "TOLERANCE=5mil|CHECKNETSINDIFFPAIR=TRUE|CHECKOTHERS=FALSE",
        ),
        rule("Length", "short", 1, ["InNet('VBUS')", "All"], "MAXLIMIT=1000mil"),
    ]);
    let lifted = lift(&b);
    let pair = vec!["D_P".to_owned(), "D_N".to_owned()];
    assert_eq!(lifted.matched, [("within".to_owned(), pair, Nm(127_000))]);
    assert_eq!(
        lifted.longest,
        [("short".to_owned(), vec!["VBUS".to_owned()], Nm(25_400_000))]
    );
}
