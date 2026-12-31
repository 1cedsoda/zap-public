use zap_base::color::Rgba;
use zap_protocol::scene::{NetTable, SceneNet};
use zap_protocol::{ClientMessage, SceneSnapshot};
use zap_scene::{Cap, Circle, Item, Layer, LayerId, Polyline, Scene};

use super::*;
use crate::ConnectionError;

struct Silent;

impl Connection for Silent {
    fn send(&mut self, _: ClientMessage) -> Result<(), ConnectionError> {
        Ok(())
    }
}

fn mm(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000))
}

fn line(points: &[Point2], pick: u64) -> Item {
    let line = Polyline {
        points: points.to_vec(),
        width: Nm(200_000),
        cap: Cap::Round,
        closed: false,
    };
    Item::new(line).with_pick(PickId(pick))
}

fn disc(center: Point2, pick: u64) -> Item {
    let disc = Circle {
        center,
        radius: Nm(300_000),
    };
    Item::new(disc).with_pick(PickId(pick))
}

/// On top `sda` at y 2 with a bend, `scl` at y 5 and a second piece of `sda` at y 9; below, `sda` goes on from a via at
/// (10, 2), and `gnd` lies along under `scl`, visible only from x 10 on. `en` has pads and no copper.
fn client() -> Client<Silent> {
    let mut top = Layer::new("F.Cu", LayerRole::Copper, Rgba::BLACK, 2);
    top.items.push(line(&[mm(0, 2), mm(6, 2)], 1));
    top.items.push(line(&[mm(6, 2), mm(10, 2)], 1));
    top.items.push(disc(mm(10, 2), 1));
    top.items.push(line(&[mm(0, 5), mm(10, 5)], 2));
    top.items.push(line(&[mm(0, 9), mm(10, 9)], 1));
    top.items.push(disc(mm(0, 2), 4));
    top.items.push(disc(mm(0, 12), 5));
    top.items.push(disc(mm(0, 20), 6));
    top.items.push(disc(mm(0, 1), 7));
    let mut bottom = Layer::new("B.Cu", LayerRole::Copper, Rgba::BLACK, 1);
    bottom.items.push(line(&[mm(10, 2), mm(20, 2)], 1));
    bottom.items.push(line(&[mm(0, 5), mm(20, 5)], 3));
    let mut scene = Scene::new(Rgba::WHITE);
    scene.layers.insert(LayerId(1), top);
    scene.layers.insert(LayerId(2), bottom);
    let pick = |kind, name: &str| Pick {
        kind,
        name: name.to_owned(),
    };
    let picks = vec![
        (PickId(1), pick(PickKind::Net, "sda")),
        (PickId(2), pick(PickKind::Net, "scl")),
        (PickId(3), pick(PickKind::Net, "gnd")),
        (PickId(4), pick(PickKind::Pad, "r1.a")),
        (PickId(5), pick(PickKind::Pad, "u1.en")),
        (PickId(6), pick(PickKind::Pad, "u2.en")),
        // A mounting hole: on no net.
        (PickId(7), pick(PickKind::Pad, "hole.1")),
    ];
    let net = |name: &str, pins: &[&str]| SceneNet {
        name: name.to_owned(),
        pins: pins.iter().map(|p| (*p).to_owned()).collect(),
        color: Rgba::BLACK,
        names: Vec::new(),
    };
    let nets = NetTable {
        nets: vec![
            net("en", &["u1.en", "u2.en"]),
            net("gnd", &[]),
            net("scl", &[]),
            net("sda", &["r1.a"]),
        ],
        blocks: Vec::new(),
    };
    let snapshot = SceneSnapshot::new(ViewKey::Board, &scene, picks, Vec::new()).with_nets(nets);
    let mut client = Client::new(Silent);
    client.replica.scenes.insert(ViewKey::Board, snapshot);
    client
}

/// The stops of a walk from `from` in one direction, `n` of them.
fn walk(
    client: &Client<Silent>,
    kind: Copper,
    from: Point2,
    n: usize,
    forward: bool,
) -> Vec<(String, Point2)> {
    let mut now = None;
    let mut out = Vec::new();
    for _ in 0..n {
        let Some(stop) = client.next_copper(kind, from, now.as_ref(), forward) else {
            break;
        };
        out.push((stop.pick.name.clone(), stop.at));
        now = Some(stop);
    }
    out
}

fn named(stops: &[(&str, Point2)]) -> Vec<(String, Point2)> {
    stops.iter().map(|(name, at)| ((*name).to_owned(), *at)).collect()
}

#[test]
fn tracks_come_by_distance_each_once_and_around() {
    let client = client();
    let from = mm(3, 3);
    let around = [
        ("sda", mm(3, 2)),
        ("scl", mm(3, 5)),
        ("sda", mm(3, 9)),
        // Under `scl` it is near, but can only be taken where nothing lies over it.
        ("gnd", mm(20, 5)),
        ("sda", mm(3, 2)),
    ];
    assert_eq!(walk(&client, Copper::Track, from, 5, true), named(&around));
    let back = [("gnd", mm(20, 5)), ("sda", mm(3, 9)), ("scl", mm(3, 5))];
    assert_eq!(walk(&client, Copper::Track, from, 3, false), named(&back));
}

#[test]
fn a_walk_begins_with_the_copper_it_starts_on() {
    let client = client();
    let first = walk(&client, Copper::Track, mm(3, 2), 2, true);
    assert_eq!(first, named(&[("sda", mm(3, 2)), ("scl", mm(3, 5))]));
}
#[test]
fn a_track_is_taken_beside_its_pad() {
    let client = client();
    let first = walk(&client, Copper::Track, mm(0, 2), 1, true);
    // The middle of its first segment, nearer than the end of it.
    assert_eq!(first, named(&[("sda", mm(3, 2))]));
}
#[test]
fn a_net_is_one_stop_and_one_without_copper_has_its_pad() {
    let mut client = client();
    let nets = |client: &Client<Silent>| -> Vec<String> {
        let stops = walk(client, Copper::Net, mm(3, 3), 4, true);
        stops.into_iter().map(|(name, _)| name).collect()
    };
    assert_eq!(nets(&client), ["sda", "scl", "u1.en", "gnd"]);
    // There is nothing to tune on it.
    client.view.tool = Tool::Tune;
    assert_eq!(nets(&client), ["sda", "scl", "gnd", "sda"]);
}

#[test]
fn pads_come_by_distance_without_those_on_no_net() {
    let client = client();
    let stops = walk(&client, Copper::Pad, mm(0, 0), 4, true);
    let pads = [
        ("r1.a", mm(0, 2)),
        ("u1.en", mm(0, 12)),
        ("u2.en", mm(0, 20)),
        ("r1.a", mm(0, 2)),
    ];
    assert_eq!(stops, named(&pads));
}

#[test]
fn hidden_layers_are_passed_over() {
    let mut client = client();
    client.view.layers.hide(&ViewKey::Board, LayerId(1), true);
    let names = walk(&client, Copper::Track, mm(3, 3), 3, true);
    let names: Vec<&str> = names.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["gnd", "sda", "gnd"]);
    assert_eq!(client.next_copper(Copper::Pad, mm(0, 0), None, true), None);
}

#[test]
fn copper_is_found_by_name() {
    let client = client();
    let at = |stop: Option<Stop>| stop.map(|s| (s.pick.name, s.at));
    let near = mm(3, 8);
    assert_eq!(
        at(client.copper_of_net("sda", near)),
        Some(("sda".to_owned(), mm(3, 9)))
    );
    assert_eq!(
        at(client.copper_of_net("en", near)),
        Some(("u1.en".to_owned(), mm(0, 12)))
    );
    assert_eq!(
        at(client.copper_of_pad("u2.en")),
        Some(("u2.en".to_owned(), mm(0, 20)))
    );
    assert_eq!(client.copper_of_net("nothing", near), None);
    assert_eq!(client.copper_of_pad("nothing"), None);
    let (nets, pads) = client.copper_names();
    assert_eq!(nets, ["en", "gnd", "scl", "sda"]);
    assert_eq!(pads, ["r1.a", "u1.en", "u2.en"]);
}
