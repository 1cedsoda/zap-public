use zap_base::num::{Nm, Point2};
use zap_geom::board::Board;
use zap_geom::layers::FabProfile;
use zap_geom::layers::fab::{JLCPCB_STANDARD_4L, MULTICB_RIGID_FLEX};
use zap_geom::poly::Shape;
use zap_geom::stack::{BoardStack, Region, library};
use zap_model::ViaKind;

use super::ViaMenu;
use crate::board::RouteRules;
use crate::route::ViaChoice;
use crate::route::interactive::via_offers;

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

/// Four rigid layers to x = 60 mm, a tail that continues the inner two to x = 95 mm.
fn board() -> Board {
    let (rigid, tail) = library::rigid_flex4();
    let mut b = Board::rectangle(mm(95), mm(10), rigid.stackup().clone());
    let area = |a: i64, b: i64| Shape::rect(at(a, 0), at(b, 10)).expect("a rectangle");
    b.regions = BoardStack {
        regions: vec![
            Region::new("main", rigid, area(0, 60)),
            Region::new("tail", tail, area(60, 95)).continuing([(0, 1), (1, 2)]),
        ],
        ..BoardStack::default()
    };
    b
}

fn offered(profile: &FabProfile, x: i64, layer: usize) -> Vec<(usize, usize)> {
    let b = board();
    let menu = ViaMenu::of(&b, &RouteRules::of(profile));
    let vias = via_offers(&b, &menu, at(x, 5), layer, 7);
    vias.iter().map(|v| (v.from, v.to)).collect()
}

#[test]
fn a_line_is_offered_the_vias_of_the_region_it_ends_in() {
    // In the tail its two layers are the second and the third of the board.
    let tail = offered(&MULTICB_RIGID_FLEX, 80, 1);
    assert!(!tail.is_empty() && tail.iter().all(|v| *v == (1, 2)), "{tail:?}");
    assert_eq!(offered(&MULTICB_RIGID_FLEX, 80, 0), []);
    let rigid = offered(&MULTICB_RIGID_FLEX, 30, 0);
    assert_eq!(rigid.last(), Some(&(0, 3)));
    assert!(rigid.iter().all(|(from, _)| *from == 0), "{rigid:?}");
}

#[test]
fn a_standard_process_offers_through_vias_only() {
    assert_eq!(offered(&JLCPCB_STANDARD_4L, 30, 0), [(0, 3)]);
    let b = board();
    let menu = ViaMenu::of(&b, &RouteRules::of(&JLCPCB_STANDARD_4L));
    assert!(menu.at(at(30, 5)).all(|(kind, _)| *kind == ViaKind::Through));
}

#[test]
fn a_route_gets_the_vias_of_each_region() {
    let menu = ViaMenu::of(&board(), &RouteRules::of(&MULTICB_RIGID_FLEX));
    let spans = |vias: &[ViaChoice]| vias.iter().map(|v| (v.from, v.to)).collect::<Vec<_>>();
    let copper = board().stackup.copper();
    assert_eq!(
        spans(&menu.choices(&[ViaKind::Through])),
        [(copper[0], copper[3])]
    );
    let elsewhere = menu.elsewhere(&[ViaKind::Through]);
    let [tail] = elsewhere.as_slice() else {
        panic!("{elsewhere:?}")
    };
    assert_eq!(spans(&tail.choices), [(copper[1], copper[2])]);
    assert!(tail.contains(at(80, 5)) && !tail.contains(at(30, 5)));
    assert_eq!(menu.borders().count(), 4);
}
