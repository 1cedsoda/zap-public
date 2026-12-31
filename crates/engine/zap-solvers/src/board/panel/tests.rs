use super::*;
use crate::solver::{Ask, PinFile, Request, State, run};

fn nm(mm: f64) -> i64 {
    (mm * 1e6).round() as i64
}

fn at(x: f64, y: f64) -> Point2 {
    point(nm(x), nm(y))
}

fn board(width: f64, height: f64) -> BoardShape {
    BoardShape {
        outline: rectangle([0, 0], [nm(width), nm(height)]),
        parts: Vec::new(),
        copper: Vec::new(),
    }
}

fn input(designs: Vec<BoardShape>) -> PanelInput {
    let mm = |v: f64| Nm(nm(v));
    PanelInput {
        designs,
        array: None,
        score: false,
        most: None,
        thickness: mm(1.6),
        rules: PanelRules {
            name: "Fab".to_owned(),
            rail: mm(5.0),
            fiducial_to_edge: mm(3.85),
            tooling: mm(2.0),
            side: mm(250.0),
            gap: mm(2.0),
            tab: mm(5.0),
            tab_spacing: mm(60.0),
            bites: 5,
            bite_drill: mm(0.6),
            bite_gap: mm(0.35),
            bite_into: mm(0.1),
            score_min_side: mm(70.0),
            score_max_side: mm(475.0),
            score_min_thickness: mm(0.6),
            score_spacing: mm(2.0),
            max_scores: 25,
            scores_apart: false,
        },
        limits: PanelLimits {
            min_side: mm(70.0),
            max: Some((mm(460.0), mm(500.0))),
            part_to_break: mm(1.0),
            copper_to_break: mm(0.4),
        },
    }
}

fn solved(input: &PanelInput, file: Option<&PinFile>) -> (PanelPlan, crate::solver::Answer<Vec<i64>>) {
    let request = Request {
        user: "Default",
        ask: &Ask::Build,
        frozen: false,
        budget: Budget::default(),
    };
    let answer = run(&PanelSolver, input, file, request);
    assert!(answer.conflicts.is_empty(), "{:?}", answer.conflicts);
    let plan = plan(input, &answer.result).expect("a plan");
    (plan, answer)
}

#[test]
fn a_chosen_array_stays_within_the_usual_side_and_is_one_piece() {
    let input = input(vec![board(40.0, 25.0)]);
    let (plan, _) = solved(&input, None);
    assert!(plan.width.max(plan.height) <= input.rules.side);
    assert!(plan.width.min(plan.height) >= input.limits.min_side);
    let boards = plan.boards.len() as i64 * nm(40.0) / MM * nm(25.0) / MM;
    let panel = plan.width.0 / MM * (plan.height.0 / MM);
    assert!(boards * 100 > panel * 80, "{boards} of {panel} mm2");
    let outline = Shape::from_contours(&plan.outline).expect("an outline");
    assert_eq!(outline.polygons().len(), 1);
}

#[test]
fn most_limits_the_boards_of_each_design_and_both_get_as_many() {
    let mut input = input(vec![board(40.0, 25.0), board(30.0, 20.0)]);
    input.most = Some(4);
    let (plan, _) = solved(&input, None);
    let count = |n: usize| plan.boards.values().filter(|b| b.of == n).count();
    assert_eq!((count(0), count(1)), (4, 4));
}

#[test]
fn a_stated_array_is_kept_and_a_small_one_gets_wider_rails() {
    let mut input = input(vec![board(30.0, 20.0)]);
    input.array = Some((1, 2));
    let (plan, _) = solved(&input, None);
    assert_eq!(plan.boards.len(), 2);
    assert!(plan.width.min(plan.height) >= input.limits.min_side);
}

#[test]
fn a_tab_keeps_away_from_parts_at_the_edge() {
    let mut one = board(40.0, 25.0);
    // Where the first tab would be, at a quarter of the lower edge.
    one.parts.push((at(8.0, 0.2), at(12.0, 3.0)));
    let mut input = input(vec![one]);
    input.array = Some((2, 2));
    let (plan, answer) = solved(&input, None);
    assert!(answer.result.items.values().all(|p| p.unsolved.is_none()));
    for tab in &plan.tabs {
        for board in plan.boards.values() {
            let part =
                [at(8.0, 0.2), at(12.0, 3.0)].map(|p| point(p.x.0 + board.at.x.0, p.y.0 + board.at.y.0));
            assert!(apart((part[0], part[1]), (tab.from, tab.to)) >= MM, "{tab:?}");
        }
    }
}

#[test]
fn parts_over_the_edge_make_room_between_the_boards() {
    let mut one = board(40.0, 25.0);
    one.parts.push((at(36.0, 10.0), at(43.0, 15.0)));
    let mut input = input(vec![one]);
    input.array = Some((2, 2));
    let (plan, _) = solved(&input, None);
    // The boards may be turned, so that the part reaches towards the next row.
    let at = |x, y| plan.boards[&(x, y)].at;
    let (width, height) = match plan.boards[&(0, 0)].turn {
        Angle(0) => (nm(40.0), nm(25.0)),
        _ => (nm(25.0), nm(40.0)),
    };
    let gaps = [
        at(1, 0).x.0 - at(0, 0).x.0 - width,
        at(0, 1).y.0 - at(0, 0).y.0 - height,
    ];
    assert_eq!(gaps.iter().max(), Some(&nm(3.5)));
}

#[test]
fn scores_go_across_the_whole_panel_and_boards_touch() {
    let mut input = input(vec![board(40.0, 25.0)]);
    (input.score, input.array) = (true, Some((2, 3)));
    let (plan, _) = solved(&input, None);
    assert!(plan.tabs.is_empty());
    let is_across = |(a, b): &(Point2, Point2)| {
        (a.x.0, b.x.0) == (0, plan.width.0) || (a.y.0, b.y.0) == (0, plan.height.0)
    };
    assert_eq!(plan.scores.len(), 1 + 4);
    assert!(plan.scores.iter().all(is_across));
    assert_eq!(
        plan.boards[&(1, 0)].at.x.0 - plan.boards[&(0, 0)].at.x.0,
        nm(40.0)
    );
}

#[test]
fn a_round_board_cannot_be_scored() {
    let ring = zap_geom::poly::Shape::circle(at(0.0, 0.0), Nm(nm(15.0)), Nm(1000)).expect("a circle");
    let mut one = board(1.0, 1.0);
    one.outline = ring.polygons()[0].outer().points().to_vec();
    let mut input = input(vec![one]);
    input.score = true;
    let ask = Request {
        user: "Default",
        ask: &Ask::Build,
        frozen: false,
        budget: Budget::default(),
    };
    let answer = run(&PanelSolver, &input, None, ask);
    let why = answer.result.items["array"].unsolved.as_deref();
    assert!(why.is_some_and(|w| w.contains("by: tabs")), "{why:?}");
}

#[test]
fn an_edit_that_leaves_the_tabs_clear_moves_nothing() {
    let mut input = input(vec![board(40.0, 25.0)]);
    let (before, answer) = solved(&input, None);
    let file = answer.pinned(None, PanelSolver::ID, "Default").expect("pins");
    input.designs[0].copper.push((at(20.0, 10.0), at(21.0, 11.0)));
    let (after, answer) = solved(&input, Some(&file));
    assert_eq!(answer.state, State::Solved);
    assert_eq!(before, after);
}
