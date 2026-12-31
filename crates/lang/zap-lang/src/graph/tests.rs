use super::cycles;

#[test]
fn circles_and_only_circles() {
    assert!(cycles(&[vec![1], vec![2], vec![]]).is_empty());
    assert_eq!(cycles(&[vec![0], vec![]]), [vec![0]]);
    assert_eq!(
        cycles(&[vec![1], vec![2], vec![1, 3], vec![4], vec![3]]),
        [vec![1, 2], vec![3, 4]]
    );
    // A successor that was finished before belongs to no later circle.
    assert!(cycles(&[vec![], vec![0], vec![0, 1]]).is_empty());
}

#[test]
fn a_long_chain_is_no_problem() {
    let n = 200_000;
    let mut edges: Vec<Vec<usize>> = (0..n).map(|i| vec![(i + 1) % n]).collect();
    assert_eq!(cycles(&edges).len(), 1);
    edges[n - 1].clear();
    assert!(cycles(&edges).is_empty());
}
