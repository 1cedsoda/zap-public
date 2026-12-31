use super::*;
use crate::{Cap, Circle, Polygon, Polyline, Style};

const MM: i64 = 1_000_000;
const PART: PickId = PickId(1);
const PAD: PickId = PickId(2);
const FAR_PAD: PickId = PickId(3);
const NET: PickId = PickId(10);
const OTHER_NET: PickId = PickId(11);
const COPPER: LayerId = LayerId(1000);
const BACK: LayerId = LayerId(1001);
const LINES: LayerId = LayerId(1);

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * MM), Nm(y * MM))
}

fn square(x: i64, y: i64) -> Polygon {
    Polygon {
        outer: vec![p(x - 1, y - 1), p(x + 1, y - 1), p(x + 1, y + 1), p(x - 1, y + 1)].into(),
        holes: Vec::new(),
    }
}

fn line(points: &[Point2]) -> Polyline {
    Polyline {
        points: points.to_vec(),
        width: Nm(200_000),
        cap: Cap::Round,
        closed: false,
    }
}

/// A pad of the moved part at the origin joined to a pad 20 mm to the right, a track of another net 5 mm above.
fn scene() -> Scene {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut copper = Layer::new("top", LayerRole::Copper, Rgba::WHITE, 5);
    let pour = Style {
        color: Some(Rgba {
            a: ZONE_ALPHA,
            ..Rgba::WHITE
        }),
        ..Style::default()
    };
    let items = [
        Item::new(square(0, 0)).with_pick(PAD),
        Item::new(square(20, 0)).with_pick(FAR_PAD),
        Item::new(square(0, 0)).with_style(pour).with_pick(OTHER_NET),
        Item::new(line(&[p(0, 0), p(10, 0), p(20, 0)])).with_pick(NET),
        Item::new(line(&[p(20, 0), p(20, 10)])).with_pick(NET),
        Item::new(line(&[p(-10, 5), p(10, 5)])).with_pick(OTHER_NET),
    ];
    copper.items.extend(items);
    let mut back = Layer::new("bottom", LayerRole::Copper, Rgba::WHITE, 1);
    back.items
        .push(Item::new(line(&[p(0, 0), p(0, 9)])).with_pick(NET));
    let mut lines = Layer::new("lines", LayerRole::Custom("Ratsnest".into()), Rgba::WHITE, 9);
    lines
        .items
        .push(Item::new(line(&[p(0, 0), p(20, 0)])).with_pick(NET));
    let mut fab = Layer::new("fab", LayerRole::Fab, Rgba::WHITE, 7);
    let body = Circle {
        center: p(0, 0),
        radius: Nm(MM),
    };
    fab.items.push(Item::new(body).with_pick(PART));
    scene.layers.extend([
        (COPPER, copper),
        (BACK, back),
        (LINES, lines),
        (LayerId(110), fab),
    ]);
    scene
}

fn moving() -> Moving {
    Moving {
        rigid: [PART, PAD].into(),
        ends: [(NET, [PAD].into())].into(),
    }
}

fn nets() -> BTreeMap<PickId, PickId> {
    [(PAD, NET), (FAR_PAD, NET)].into()
}

fn lines_of(scene: &Scene, layer: LayerId) -> Vec<Vec<Point2>> {
    let items = scene.layers.get(&layer).unwrap().items.iter();
    let lines = items.filter_map(|item| match &item.shape {
        Shape::Polyline(line) => Some(line.points.clone()),
        _ => None,
    });
    lines.collect()
}

#[test]
fn lines_follow_with_the_end_on_the_moved_pad() {
    let mut scene = scene();
    let lifted = Lifted::new(&mut scene, &moving());
    lifted.move_to(&mut scene, (Nm(MM), Nm(2 * MM)));
    lifted.settle(&mut scene);
    let copper = lines_of(&scene, COPPER);
    assert!(copper.contains(&vec![p(1, 2), p(10, 0), p(20, 0)]), "{copper:?}");
    assert!(copper.contains(&vec![p(20, 0), p(20, 10)]));
    assert!(copper.contains(&vec![p(-10, 5), p(10, 5)]), "another net");
    assert_eq!(lines_of(&scene, LINES), [vec![p(1, 2), p(20, 0)]]);
    assert_eq!(
        lines_of(&scene, BACK),
        [vec![p(0, 0), p(0, 9)]],
        "no pad on this side"
    );
}

#[test]
fn a_move_makes_only_what_moves() {
    let whole = scene();
    let mut shown = whole.clone();
    let lifted = Lifted::new(&mut shown, &moving());
    // The body, the pad, the track and the ratsnest line at the pad.
    assert_eq!(lifted.len(), 4);
    let before = shown.clone();
    lifted.move_to(&mut shown, (Nm(MM), Nm::ZERO));
    let own: BTreeSet<LayerId> = lifted.layers().collect();
    assert_eq!(own.len(), 3);
    for (id, layer) in &shown.layers {
        let old = before.layers.get(id).unwrap();
        assert_eq!(old.z, layer.z);
        let runs = || old.items.runs().iter().zip(layer.items.runs());
        assert_eq!(old.items.runs().len(), layer.items.runs().len());
        assert!(runs().all(|(a, b)| Arc::ptr_eq(a, b) != own.contains(id)));
    }
    // Back at the start, and put back: all of it is there again, only in another order.
    lifted.move_to(&mut shown, (Nm::ZERO, Nm::ZERO));
    assert_eq!(shown, before);
    lifted.settle(&mut shown);
    for (id, layer) in &whole.layers {
        let now = &shown.layers.get(id).unwrap().items;
        assert_eq!(now.len(), layer.items.len());
        assert!(
            layer
                .items
                .iter()
                .all(|item| now.iter().any(|other| other == item))
        );
    }
}

#[test]
fn copper_too_close_is_shown_and_far_copper_is_not_compared() {
    let mut shown = scene();
    let mut clear = Clearances::new(&shown, &moving(), &nets(), Nm(200_000));
    assert_eq!(clear.at((Nm::ZERO, Nm::ZERO)), [], "a pour gives way");
    assert_eq!(clear.compared(), 0);
    // The pad's edge ends 0.1 mm below the edge of the track.
    clear.show(&mut shown, (Nm::ZERO, Nm(3_800_000)));
    assert_eq!(clear.compared(), 1);
    let marks = |scene: &Scene| scene.layers.values().any(|l| l.name == CLEARANCE_LAYER);
    assert!(marks(&shown));
    // 0.3 mm: allowed.
    clear.show(&mut shown, (Nm::ZERO, Nm(3_600_000)));
    assert!(!marks(&shown));
    // Onto the other pad of its own net.
    assert_eq!(clear.at((Nm(20 * MM), Nm::ZERO)), []);
}
