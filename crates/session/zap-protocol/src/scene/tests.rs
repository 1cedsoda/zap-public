use proptest::prelude::*;
use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_scene::{Body, Circle, Item, Layer, LayerId, LayerRole, Mesh, PickId, Scene, Transform3};

use super::*;

fn circle(x: i64, pick: Option<u64>) -> Item {
    let item = Item::new(Circle {
        center: Point2 { x: Nm(x), y: Nm(0) },
        radius: Nm(10),
    });
    match pick {
        Some(p) => item.with_pick(PickId(p)),
        None => item,
    }
}

fn scene(layers: &[(u32, Vec<Item>)]) -> Scene {
    let mut scene = Scene::new(Rgba::WHITE);
    for (id, items) in layers {
        let mut layer = Layer::new(format!("l{id}"), LayerRole::Drawing, Rgba::BLACK, 0);
        layer.items = items.clone().into();
        scene.layers.insert(LayerId(*id), layer);
    }
    scene
}

fn snap(scene: &Scene) -> SceneSnapshot {
    SceneSnapshot::new(ViewKey::Board, scene, Vec::new(), Vec::new())
}

#[test]
fn groups_are_runs_of_one_pick() {
    let items = vec![
        circle(0, Some(7)),
        circle(1, Some(7)),
        circle(2, None),
        circle(3, Some(8)),
        circle(4, Some(7)),
    ];
    let keys: Vec<(u64, u32, usize)> = groups(&items.into())
        .iter()
        .map(|g| (g.key.id, g.key.n, g.items.len()))
        .collect();
    assert_eq!(keys.len(), 4);
    assert_eq!(keys.first(), Some(&(7, 0, 2)));
    assert_eq!(keys.get(2), Some(&(8, 0, 1)));
    assert_eq!(keys.get(3), Some(&(7, 1, 1)));
}

#[test]
fn snapshot_gives_the_scene_back() {
    let s = scene(&[
        (1, vec![circle(0, Some(1)), circle(1, None)]),
        (2, vec![circle(5, Some(2))]),
    ]);
    assert_eq!(snap(&s).to_scene(), s);
}

#[test]
fn moving_one_part_sends_only_its_group() {
    let old = snap(&scene(&[(
        1,
        vec![circle(0, Some(1)), circle(1, Some(2)), circle(2, Some(3))],
    )]));
    let new = snap(&scene(&[(
        1,
        vec![circle(0, Some(1)), circle(9, Some(2)), circle(2, Some(3))],
    )]));
    let delta = diff(&old, &new).unwrap();
    assert_eq!(delta.layers.len(), 1);
    let layer = delta.layers.first().unwrap();
    assert!(layer.order.is_none() && layer.removed.is_empty() && layer.info.is_none());
    assert_eq!(layer.upsert.len(), 1);
    assert_eq!(layer.upsert.first().unwrap().key.id, 2);
    let mut replica = old.clone();
    replica.apply(&delta);
    assert_eq!(replica, new);
}

/// A body with a mesh of its own.
fn put(scene: &mut Scene, n: u16) {
    let mesh = Mesh {
        positions: vec![[f32::from(n), 0.0, 0.0]],
        indices: vec![0],
        prism: None,
    };
    scene.meshes.insert(MeshId(u64::from(n)), mesh.into());
    scene.bodies.push(Body {
        mesh: MeshId(u64::from(n)),
        transform: Transform3::IDENTITY,
        color: Rgba::BLACK,
        visible: true,
        pick: None,
        source: None,
    });
}

#[test]
fn one_part_of_thousands_sends_its_mesh_and_body_only() {
    let board = |moved: u16| {
        let mut scene = scene(&[]);
        for n in 0..5_000 {
            put(&mut scene, if n == 2_500 { moved } else { n });
        }
        snap(&scene)
    };
    let (old, new) = (board(2_500), board(6_000));
    let delta = diff(&old, &new).unwrap();
    assert_eq!(
        delta.meshes.iter().map(|m| m.0).collect::<Vec<_>>(),
        [MeshId(6_000)]
    );
    assert_eq!(delta.removed_meshes, [MeshId(2_500)]);
    let bodies: Vec<_> = delta
        .bodies
        .iter()
        .map(|s| (s.at, s.remove, s.insert.len()))
        .collect();
    assert_eq!(bodies, [(2_500, 1, 1)]);
    assert!(delta.picks.is_empty() && delta.objects.is_empty());
    let mut replica = old;
    replica.apply(&delta);
    assert_eq!(replica, new);
}

/// Two contents under one id do not happen but for a collision of their hashes; then the new one is sent.
#[test]
fn another_mesh_under_the_same_id_is_sent() {
    let mut a = scene(&[]);
    put(&mut a, 1);
    let mut b = a.clone();
    b.meshes.insert(MeshId(1), Mesh::default().into());
    let (old, new) = (snap(&a), snap(&b));
    let mut replica = old.clone();
    replica.apply(&diff(&old, &new).unwrap());
    assert_eq!(replica, new);
}

#[test]
fn equal_snapshots_have_no_delta() {
    let s = snap(&scene(&[(1, vec![circle(0, Some(1))])]));
    assert!(diff(&s, &s.clone()).is_none());
}

#[test]
fn layers_come_and_go() {
    let old = snap(&scene(&[
        (1, vec![circle(0, Some(1))]),
        (2, vec![circle(1, None)]),
    ]));
    let new = snap(&scene(&[
        (2, vec![circle(1, None)]),
        (3, vec![circle(2, Some(4))]),
    ]));
    let delta = diff(&old, &new).unwrap();
    assert_eq!(delta.removed_layers, vec![LayerId(1)]);
    let mut replica = old;
    replica.apply(&delta);
    assert_eq!(replica, new);
}

#[test]
fn delta_round_trips_as_json() {
    let old = snap(&scene(&[(1, vec![circle(0, Some(1))])]));
    let new = snap(&scene(&[(1, vec![circle(3, Some(1)), circle(4, None)])]));
    let delta = diff(&old, &new).unwrap();
    let text = serde_json::to_string(&delta).unwrap();
    let back: SceneDelta = serde_json::from_str(&text).unwrap();
    assert_eq!(back, delta);
}

fn arb_items() -> impl Strategy<Value = Vec<Item>> {
    prop::collection::vec((0i64..4, prop::option::of(0u64..4)), 0..8)
        .prop_map(|v| v.into_iter().map(|(x, p)| circle(x, p)).collect())
}

fn arb_scene() -> impl Strategy<Value = Scene> {
    let layers = prop::collection::btree_map(0u32..4, arb_items(), 0..4);
    (layers, prop::collection::vec(0u16..6, 0..6)).prop_map(|(layers, bodies)| {
        let layers: Vec<(u32, Vec<Item>)> = layers.into_iter().collect();
        let mut scene = scene(&layers);
        for n in bodies {
            put(&mut scene, n);
        }
        scene
    })
}

proptest! {
    /// A replica that applies the delta of two snapshots has the second one.
    #[test]
    fn apply_of_diff_is_the_new_snapshot(a in arb_scene(), b in arb_scene()) {
        let (old, new) = (snap(&a), snap(&b));
        let mut replica = old.clone();
        if let Some(delta) = diff(&old, &new) {
            replica.apply(&delta);
        }
        prop_assert_eq!(&replica, &new);
        prop_assert_eq!(replica.to_scene(), b);
    }
}
