use proptest::prelude::*;

use super::*;

fn r(n: i64) -> Rational {
    Rational::int(n)
}

fn failure(system: LinearSystem) -> LinearError {
    system.solve().unwrap_err()
}
fn system(rows: &[(&[i64], i64)]) -> LinearSystem {
    let mut out = LinearSystem::new(rows.first().map_or(0, |(terms, _)| terms.len()), 1);
    for (terms, side) in rows {
        let terms = terms.iter().enumerate().map(|(i, f)| (i, r(*f)));
        out.equation(terms, [r(*side)]).unwrap();
    }
    out
}

#[test]
fn a_bridge_of_resistors_is_exact() {
    // Nodes 1 and 2 of a Wheatstone bridge: 1 V, conductances 1, 1/2, 1/3, 1/4 and 1/5 across.
    let g = |n| Rational::new(1, n).unwrap();
    let sum = |parts: [Rational; 3]| {
        parts
            .into_iter()
            .reduce(|a, b| a.checked_add(b).unwrap())
            .unwrap()
    };
    let mut nodes = LinearSystem::new(2, 1);
    nodes
        .equation([(0, sum([g(1), g(2), g(5)])), (1, -g(5))], [g(1)])
        .unwrap();
    nodes
        .equation([(0, -g(5)), (1, sum([g(3), g(4), g(5)]))], [g(3)])
        .unwrap();
    let found = nodes.solve().unwrap();
    assert_eq!(
        found,
        [[Rational::new(102, 155).unwrap(), Rational::new(92, 155).unwrap()]]
    );
}

#[test]
fn what_has_no_single_solution_says_why() {
    assert!(matches!(
        failure(system(&[(&[1, 1], 3)])).kind(),
        LinearErrorKind::Open { unknown: 1 }
    ));
    assert!(matches!(
        failure(system(&[(&[1, 1], 3), (&[2, 2], 7)])).kind(),
        LinearErrorKind::Contradiction { equation: 1 }
    ));
    let agreeing = system(&[(&[1, 1], 3), (&[2, 2], 6), (&[1, 0], 1)]);
    assert_eq!(agreeing.solve().unwrap(), [[r(1), r(2)]]);
    let big = Rational::pow10(38).unwrap();
    let mut wide = LinearSystem::new(2, 1);
    wide.equation([(0, big), (1, r(3))], [r(1)]).unwrap();
    wide.equation([(0, r(7)), (1, big)], [r(1)]).unwrap();
    assert!(matches!(failure(wide).kind(), LinearErrorKind::Overflow));
}

#[test]
fn terms_of_one_unknown_add_up_and_sides_share_the_elimination() {
    let mut out = LinearSystem::new(1, 3);
    out.equation([(0, r(1)), (0, r(1))], [r(4), r(6)]).unwrap();
    assert_eq!(out.solve().unwrap(), [[r(2)], [r(3)], [r(0)]]);
}

proptest! {
    /// The solution meets every equation it was made for.
    #[test]
    fn a_solution_is_found_again(
        rows in prop::collection::vec(prop::collection::vec(-4i64..5, 5), 5..8),
        values in prop::collection::vec(-20i64..20, 5),
    ) {
        let mut out = LinearSystem::new(5, 1);
        for row in &rows {
            let side: i64 = row.iter().zip(&values).map(|(a, x)| a * x).sum();
            out.equation(row.iter().enumerate().map(|(i, a)| (i, r(*a))), [r(side)]).unwrap();
        }
        match out.solve() {
            Ok(found) => prop_assert_eq!(&found[0], &values.iter().map(|x| r(*x)).collect::<Vec<_>>()),
            Err(e) => prop_assert!(matches!(e.kind(), LinearErrorKind::Open { .. }), "{:?}", e),
        }
    }
}
