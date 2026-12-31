use super::*;

#[test]
fn takes_the_first_clear_spot_and_a_backdrop_over_wires() {
    let mut spots = Spots::new(4);
    spots.take(((0, 5), (10, 20)));
    spots.wire((0, -2), (20, -2), 0, None);
    let candidates = around(((0, 0), (10, 4)), (6, 2), 1);
    // Above is taken and below crosses the wire; right is clear and off the wire.
    let (center, backdrop) = spots.choose((6, 2), candidates.clone(), 0).unwrap();
    assert_eq!(center, candidates[2]);
    assert!(!backdrop);
    // The spot is now taken.
    assert!(!spots.clear(((center.0 - 1, center.1 - 1), (center.0 + 1, center.1 + 1))));
}
