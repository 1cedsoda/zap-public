use super::{assign_tracks, order_tracks};
use zap_geom::schematic::{NetInfo, Term};

fn net(syms: &[usize]) -> NetInfo {
    NetInfo {
        name: String::new(),
        text: String::new(),
        named: false,
        rail: None,
        bus: None,
        roomy: false,
        terms: syms.iter().map(|&sym| Term { sym, pin: 0 }).collect(),
    }
}

/// Symbol `k` has its pin at height `YS[k].0`, from the left when `YS[k].1`.
const YS: [(i64, bool); 4] = [(10, true), (0, false), (5, true), (-5, false)];

#[test]
fn tracks_are_ordered_to_save_crossings() {
    // Net 0 comes in at 10 from the left and leaves at 0 to the right; net 1 at 5 and -5. First fit puts
    // net 0 (the higher one) on the first track, and both nets cross the other's track; the other way
    // round neither does.
    let nets = [net(&[0, 1]), net(&[2, 3])];
    let pin_y = |t: &Term| YS[t.sym].0;
    let from_left = |t: &Term| YS[t.sym].1;
    let (first_fit, _, _) = assign_tracks(&[0, 1], &nets, &pin_y, &from_left, 1);
    assert_eq!((first_fit[&0], first_fit[&1]), (0, 1));
    let (ordered, used, demoted) = order_tracks(&[0, 1], &nets, &pin_y, &from_left, 1);
    assert_eq!((ordered[&0], ordered[&1]), (1, 0));
    assert_eq!(used, 2);
    assert!(demoted.is_empty());
}

#[test]
fn nets_apart_share_a_track() {
    let ys: [(i64, bool); 4] = [(10, true), (8, false), (2, true), (0, false)];
    let nets = [net(&[0, 1]), net(&[2, 3])];
    let pin_y = |t: &Term| ys[t.sym].0;
    let from_left = |t: &Term| ys[t.sym].1;
    let (ordered, used, demoted) = order_tracks(&[0, 1], &nets, &pin_y, &from_left, 1);
    assert_eq!((ordered[&0], ordered[&1]), (0, 0));
    assert_eq!(used, 1);
    assert!(demoted.is_empty());
}

#[test]
fn stubs_at_one_height_keep_apart() {
    // Net 0 comes in from the left at 4 where net 1 comes in from the right: net 0 must lie left, even
    // though that costs a crossing.
    let ys: [(i64, bool); 4] = [(4, true), (-6, false), (6, true), (4, false)];
    let nets = [net(&[0, 1]), net(&[2, 3])];
    let pin_y = |t: &Term| ys[t.sym].0;
    let from_left = |t: &Term| ys[t.sym].1;
    let (ordered, _, demoted) = order_tracks(&[0, 1], &nets, &pin_y, &from_left, 1);
    assert!(demoted.is_empty());
    assert!(ordered[&0] < ordered[&1]);
}
