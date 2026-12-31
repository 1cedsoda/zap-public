use zap_base::num::{Bound, Limits, Rational};

use super::linear::{Residue, solve};
use super::network::{End, Network, Output, Solver};

fn q(n: i128, d: i128) -> Bound {
    Bound::Exact(Rational::new(n, d).expect("a number"))
}

fn within(lo: i128, hi: i128) -> Limits {
    Limits::new(q(lo, 1), q(hi, 1))
}

#[test]
fn elimination_is_exact_and_knows_the_sign_of_the_determinant() {
    let row = |entries: &[(usize, i128)]| entries.iter().map(|(c, v)| (*c, q(*v, 1))).collect();
    let rows = vec![row(&[(1, 2)]), row(&[(0, 3), (1, 1)])];
    let solution = solve(rows, vec![vec![q(4, 1)], vec![q(5, 1)]]).expect("a solution");
    assert_eq!(solution.values, [[q(1, 1)], [q(2, 1)]]);
    assert!(solution.negative, "det = -6");
}

#[test]
fn residues_find_what_is_singular_for_all_values() {
    let row = |a: Residue, b: Residue| [(0, a), (1, b)].into_iter().collect();
    let (a, b) = (Residue::drawn(0), Residue::drawn(1));
    assert!(solve(vec![row(a, b), row(a, b)], vec![vec![a], vec![b]]).is_err());
    assert!(solve(vec![row(a, b), row(b, a)], vec![vec![a], vec![b]]).is_ok());
}

/// `volts` over `r1` and `r2` in series; the middle is node 1.
fn divider(volts: &Limits, r1: &Limits, r2: &Limits) -> (Network, super::network::Resistor) {
    let mut n = Network::default();
    let (top, middle) = (n.unknown(), n.unknown());
    let nominal = |l: &Limits| l.middle().expect("a bounded value");
    n.source(Some(top), None, volts, nominal(volts))
        .expect("a source");
    n.resistor(Some(top), Some(middle), r1, nominal(r1))
        .expect("a resistor");
    let r2 = n
        .resistor(Some(middle), None, r2, nominal(r2))
        .expect("a resistor");
    (n, r2)
}

/// The greatest power in a resistor lies where it equals the source resistance: 10 V behind 100 Ω give 250 mW at 100 Ω,
/// more than at 50 Ω and at 300 Ω.
#[test]
fn the_most_power_is_found_between_the_ends() {
    let (n, r2) = divider(&within(10, 10), &within(100, 100), &within(50, 300));
    let power = Solver::new(&n).expect("solvable").power(&r2).expect("a power");
    assert_eq!(power.limits.upper(), Some(q(1, 4)));
    assert_eq!(power.limits.lower(), Some(q(100 * 300, 400 * 400)));
    let [low, high] = power.reached.expect("the ends");
    assert_eq!(high.ends[&r2.variable], End::Between);
    assert_eq!(low.ends[&r2.variable], End::High);
}

/// A resistance that may be zero, and one so wide that its bounds come from trying the ends.
#[test]
fn zero_and_wide_resistances_have_exact_ranges() {
    let (n, _) = divider(&within(10, 10), &within(0, 1000), &within(1000, 1_000_000));
    let solver = Solver::new(&n).expect("solvable");
    let middle = solver.range(&Network::voltage(Some(1), None)).expect("a range");
    assert_eq!(middle.limits, Limits::new(q(5, 1), q(10, 1)));
    assert!(middle.reached.is_some());
}

/// Many tolerances: a ladder of 24 resistors has 2^25 corners, and only the two that count are solved.
#[test]
fn long_ladders_are_bounded_by_the_corners_that_count() {
    let mut n = Network::default();
    let source = within(99, 101);
    let mut above = n.unknown();
    n.source(Some(above), None, &source, q(100, 1)).expect("a source");
    for _ in 0..12 {
        let node = n.unknown();
        n.resistor(Some(above), Some(node), &within(990, 1010), q(1000, 1))
            .expect("a resistor");
        n.resistor(Some(node), None, &within(99_000, 101_000), q(100_000, 1))
            .expect("a resistor");
        above = node;
    }
    let solver = Solver::new(&n).expect("solvable");
    let last = solver
        .range(&Network::voltage(Some(above), None))
        .expect("a range");
    let [low, high] = last.reached.clone().expect("the ends");
    assert_eq!((low.ends.len(), high.ends.len()), (25, 25));
    assert!(last.limits.contains(last.nominal));
    // Lowest with the series resistors high, the others and the source low.
    assert_eq!(low.ends.values().filter(|e| **e == End::High).count(), 12);
    assert_eq!(high.ends.values().filter(|e| **e == End::High).count(), 13);
}

/// Every range holds the solution for values inside the tolerances, here on a bridge whose middle current has no sign.
#[test]
fn a_bridge_holds_every_sampled_solution() {
    let sides = [(100, 120), (200, 230), (100, 120), (200, 230), (50, 60)];
    let build = |r: &[Limits]| {
        let mut n = Network::default();
        let (top, left, right) = (n.unknown(), n.unknown(), n.unknown());
        n.source(Some(top), None, &within(10, 10), q(10, 1))
            .expect("a source");
        let ends = [
            (Some(top), Some(left)),
            (Some(left), None),
            (Some(top), Some(right)),
            (Some(right), None),
            (Some(left), Some(right)),
        ];
        let made = r.iter().zip(ends).map(|(r, (a, b))| {
            let nominal = r.middle().expect("a bounded value");
            n.resistor(a, b, r, nominal).expect("a resistor")
        });
        let made: Vec<_> = made.collect();
        (n, made)
    };
    let (n, resistors) = build(&sides.map(|(lo, hi)| within(lo, hi)));
    let solver = Solver::new(&n).expect("solvable");
    let outputs: Vec<Output> = resistors.iter().map(|r| r.current.clone()).collect();
    let ranges: Vec<Limits> = outputs
        .iter()
        .map(|o| solver.range(o).expect("a range").limits)
        .collect();
    let powers: Vec<Limits> = resistors
        .iter()
        .map(|r| solver.power(r).expect("a power").limits)
        .collect();
    assert!(ranges[4].contains(Bound::ZERO) && powers[4].lower() == Some(Bound::ZERO));
    let mut reached = vec![Limits::EMPTY; outputs.len()];
    for sample in 0..3_usize.pow(5) {
        let at = |i: usize, (lo, hi): (i128, i128)| {
            q(
                lo * 2 + (hi - lo) * (sample / 3_usize.pow(i as u32) % 3) as i128,
                2,
            )
        };
        let r: Vec<Limits> = sides
            .iter()
            .enumerate()
            .map(|(i, s)| Limits::point(at(i, *s)))
            .collect();
        let (one, made) = build(&r);
        let one = Solver::new(&one).expect("solvable");
        for (i, made) in made.iter().enumerate() {
            let current = one.nominal(&made.current);
            assert!(ranges[i].contains(current), "current {i} of sample {sample}");
            assert!(powers[i].contains(one.power(made).expect("a power").nominal));
            reached[i] = reached[i].hull(&Limits::point(current));
        }
    }
    assert_eq!(reached, ranges, "the ends are reached");
}
