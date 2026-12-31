use super::assign;

/// The least sum over all assignments, by trying them.
fn least(cost: &[Vec<i64>], row: usize, taken: &mut Vec<usize>) -> i64 {
    if row == cost.len() {
        return 0;
    }
    let mut best = i64::MAX;
    for column in 0..cost.len() {
        if !taken.contains(&column) {
            taken.push(column);
            best = best.min(cost[row][column] + least(cost, row + 1, taken));
            taken.pop();
        }
    }
    best
}

#[test]
fn the_assignment_is_the_cheapest_of_all() {
    let mut seed = 7_u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as i64 % 50
    };
    for n in 1..=6 {
        for _ in 0..40 {
            let cost: Vec<Vec<i64>> = (0..n).map(|_| (0..n).map(|_| next()).collect()).collect();
            let found = assign(&cost);
            let mut columns = found.clone();
            columns.sort_unstable();
            assert_eq!(columns, (0..n).collect::<Vec<_>>());
            let sum: i64 = found.iter().enumerate().map(|(r, c)| cost[r][*c]).sum();
            assert_eq!(sum, least(&cost, 0, &mut Vec::new()), "{cost:?}");
        }
    }
}
