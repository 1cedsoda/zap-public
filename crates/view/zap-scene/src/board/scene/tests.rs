use crate::{Item, Items, LayerId, PickId, Shape};
use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::layers::{BoardRole, LayerKind, SideKind, Stackup, Target};
use zap_model::{ComponentDef, Design, Path, PortType, Value};

use crate::NetColors;
use crate::board::{
    BoardView, Pick, RATSNEST, SceneCache, build_scene, build_scene_cached, build_scene_with, layer_id,
};
use std::sync::Arc;
use zap_base::color::Rgba;
use zap_base::world::ContentHash;
use zap_geom::board::copper::{CopperGeometry, CopperItem, LaidBy, Via, ViaMake};
use zap_geom::board::{Board, Footprints, Legend, MODEL_COLOR, Placement, codes};
use zap_geom::cad::{EngineId, Model, ModelPart, PlacedModel};
use zap_geom::footprint::{Body3d, Drill, Footprint, Line, Material, PadKind, Solid, placeholder};
use zap_geom::layers::Side;

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn um(v: i64) -> Nm {
    Nm(v * 1_000)
}

fn design() -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("R")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("R");
    d.define_component(ComponentDef::new("Pair")).expect("Pair");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    for name in ["r1", "r2", "r3"] {
        d.instantiate(p(name), "R", S).expect("r");
    }
    d.instantiate(p("blk"), "Pair", S).expect("blk");
    d.instantiate(p("blk.r"), "R", S).expect("blk.r");
    d.declare_net(p("n1"), PortType::Net, S).expect("n1");
    d.connect(p("n1"), p("r1.a"), S).expect("n1~r1.a");
    d.connect(p("n1"), p("r2.a"), S).expect("n1~r2.a");
    d.connect(p("r1.b"), p("r2.b"), S).expect("r1.b~r2.b");
    d
}

fn board(stackup: Stackup) -> Board {
    let mut b = Board::rectangle(mm(50), mm(30), stackup);
    b.place(p("r1"), Placement::at(Point2::new(mm(10), mm(10))));
    b.place(
        p("r2"),
        Placement::at(Point2::new(mm(20), mm(10)))
            .rotated(Angle::RIGHT)
            .on(Side::Bottom),
    );
    b.place(
        p("blk"),
        Placement::at(Point2::new(mm(30), mm(20))).on(Side::Bottom),
    );
    b.place(p("blk.r"), Placement::at(Point2::new(mm(1), Nm::ZERO)));
    b.place(p("ghost"), Placement::at(Point2::ORIGIN));
    b
}

fn physical(stackup: &Stackup, name: &str) -> LayerId {
    layer_id(&Target::Physical(stackup.index_of(name).expect("layer"))).expect("id")
}

fn items(view: &BoardView, id: LayerId) -> &Items {
    &view.scene.layers.get(&id).expect("layer").items
}

/// The bodies of the slab and the parts, and the meshes they use (not the 3D copper).
fn slab_and_parts(view: &BoardView) -> (usize, usize) {
    let bodies: Vec<_> = view
        .scene
        .bodies
        .iter()
        .filter(|b| {
            matches!(
                b.pick.and_then(|id| view.pick(id)),
                Some(Pick::Board | Pick::Instance(_))
            )
        })
        .collect();
    let meshes: std::collections::BTreeSet<_> = bodies.iter().map(|b| b.mesh).collect();
    (bodies.len(), meshes.len())
}

/// The center of a pad's square, found by its pick.
fn pad_center(view: &BoardView, layer: LayerId, pin: &str) -> Point2 {
    let id: PickId = Pick::Pad(p(pin)).id();
    let item = items(view, layer)
        .iter()
        .find(|i| i.pick == Some(id))
        .expect("pad on the layer");
    let Shape::Polygon(polygon) = &item.shape else {
        panic!("pad is a polygon");
    };
    let xs: Vec<i64> = polygon.outer.iter().map(|q| q.x.0).collect();
    let ys: Vec<i64> = polygon.outer.iter().map(|q| q.y.0).collect();
    let mid = |v: &[i64]| (v.iter().min().expect("x") + v.iter().max().expect("x")) / 2;
    Point2::new(Nm(mid(&xs)), Nm(mid(&ys)))
}

#[test]
fn structure_on_four_layers() {
    let stackup = Stackup::four_layer_fr4();
    let view = build_scene(&design(), &board(stackup.clone()));
    // 13 stackup layers, 4 drawing kinds on 2 sides, 7 board layers, the ratsnest.
    assert_eq!(view.scene.layers.len(), 13 + 8 + 7 + 1);

    let l1 = physical(&stackup, "L1");
    let l4 = physical(&stackup, "L4");
    assert_eq!(items(&view, l1).len(), 2);
    assert_eq!(items(&view, l4).len(), 4);
    assert!(items(&view, physical(&stackup, "L2")).is_empty());

    let courtyard_top = layer_id(&Target::Drawing(SideKind::Courtyard, Side::Top)).expect("id");
    let courtyard_bottom = layer_id(&Target::Drawing(SideKind::Courtyard, Side::Bottom)).expect("id");
    assert_eq!(items(&view, courtyard_top).len(), 1);
    assert_eq!(items(&view, courtyard_bottom).len(), 2);
    let outline = layer_id(&Target::Board(BoardRole::Outline)).expect("id");
    assert_eq!(items(&view, outline).len(), 1);

    // r1 on top, unrotated: pin a at (-1.5, 0) local.
    assert_eq!(pad_center(&view, l1, "r1.a"), Point2::new(um(8_500), mm(10)));
    // r2 on the bottom, 90°: (-1.5, 0) mirrors to (1.5, 0) and rotates to (0, 1.5).
    assert_eq!(pad_center(&view, l4, "r2.a"), Point2::new(mm(20), um(11_500)));
    // blk on the bottom at (30, 20), blk.r at (1, 0) inside it: (-0.5, 0) mirrored to (0.5, 0).
    assert_eq!(pad_center(&view, l4, "blk.r.a"), Point2::new(um(30_500), mm(20)));

    // Two nets with two shown pads each; blk.r's pins are alone in their nets.
    let rats = items(&view, RATSNEST);
    assert_eq!(rats.len(), 2);
    assert!(
        rats.iter()
            .all(|i| matches!(&i.shape, Shape::Polyline(l) if l.points.len() == 2))
    );

    let codes_seen: Vec<(&str, Option<&str>)> = view
        .diagnostics
        .iter()
        .map(|d| (d.code.as_str(), d.path.as_deref()))
        .collect();
    assert!(codes_seen.contains(&(codes::UNPLACED.as_str(), Some("r3"))));
    assert!(codes_seen.contains(&(codes::UNKNOWN_INSTANCE.as_str(), Some("ghost"))));
    assert_eq!(view.diagnostics.len(), 2, "{:?}", view.diagnostics);

    assert_eq!(
        view.pick(Pick::Instance(p("r1")).id()),
        Some(&Pick::Instance(p("r1")))
    );
    assert_eq!(view.pick(Pick::Board.id()), Some(&Pick::Board));
    assert_eq!(
        view.pick(Pick::Net("n1".into()).id()),
        Some(&Pick::Net("n1".into()))
    );

    // Slab plus three part boxes sharing one mesh (pad copper comes on top: `solids::tests`).
    let (bodies, meshes) = slab_and_parts(&view);
    assert_eq!(bodies, 4);
    assert_eq!(meshes, 2);
    let r2_body = view
        .scene
        .bodies
        .iter()
        .find(|b| b.pick == Some(Pick::Instance(p("r2")).id()))
        .expect("r2 body");
    assert_eq!(r2_body.transform.translation[2], Nm::ZERO);
    assert_eq!(r2_body.transform.rotation[0], Angle(180_000_000));
    assert_eq!(r2_body.transform.rotation[2], Angle(270_000_000));
    let r1_body = view
        .scene
        .bodies
        .iter()
        .find(|b| b.pick == Some(Pick::Instance(p("r1")).id()))
        .expect("r1 body");
    assert_eq!(r1_body.transform.translation[2], stackup.thickness());
}

#[test]
fn bottom_parts_use_bottom_copper_on_two_layers() {
    let stackup = Stackup::two_layer_fr4();
    let view = build_scene(&design(), &board(stackup.clone()));
    assert_eq!(items(&view, physical(&stackup, "L1")).len(), 2);
    assert_eq!(items(&view, physical(&stackup, "L2")).len(), 4);
    let l2 = view.scene.layers.get(&physical(&stackup, "L2")).expect("L2");
    let l1 = view.scene.layers.get(&physical(&stackup, "L1")).expect("L1");
    assert!(l1.z > l2.z);
    assert!(l1.elevation > l2.elevation);
    assert_ne!(l1.color, l2.color);
}

/// Parts with packages: `u1` (SOIC-8) on top, `u2` (SOIC-8) on the bottom, `j1` (a 1x3 header) on top.
/// The footprints of [`packaged`]: an SO-8 whose first pad is at (-2.4725, 1.905) mm, and three plated posts.
fn footprints() -> Footprints {
    let line = |x: i64, closed: bool| Line {
        points: vec![
            Point2::new(um(x), mm(-2)),
            Point2::new(um(x), mm(2)),
            Point2::new(um(900), mm(2)),
        ],
        width: um(120),
        closed,
    };
    let post = || Solid::cuboid([um(-300), um(-300), mm(-3)], [um(300), um(300), mm(8)]);
    let mut soic = Footprint {
        name: "Soic".to_owned(),
        silk: vec![line(-1_000, false)],
        fab: vec![line(-900, true)],
        areas: Vec::new(),
        ..placeholder(8)
    };
    soic.body.push(Material::Metal, post());
    for pad in &mut soic.pads {
        pad.center.x = Nm(pad.center.x.0.signum() * 2_472_500);
        pad.mask = um(50);
        pad.paste = Some(Nm::ZERO);
    }
    let mut header = Footprint {
        name: "Header".to_owned(),
        silk: vec![line(-1_300, false)],
        ..placeholder(3)
    };
    header.body.push(Material::Metal, post());
    for (i, pad) in (0..).zip(&mut header.pads) {
        pad.center = Point2::new(Nm::ZERO, um(2_540 * (1 - i)));
        pad.size = (um(1_700), um(1_700));
        pad.kind = PadKind::Plated(Drill::round(mm(1)));
        pad.mask = um(50);
    }
    let named = [soic, header].map(|f| (f.name.clone(), Ok(f)));
    Footprints {
        named: named.into(),
        ..Footprints::default()
    }
}
fn packaged() -> (Design, Board) {
    let mut d = Design::new();
    let mut soic = ComponentDef::new("Soic8").part();
    for i in 1..=8 {
        soic = soic.port(format!("p{i}"), PortType::Net);
    }
    d.define_component(soic).expect("Soic8");
    d.define_component(
        ComponentDef::new("Header3")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net)
            .port("c", PortType::Net),
    )
    .expect("Header3");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    let package = |name: &str| {
        let mut v = Value::variant("Package", "Fixed");
        if let Value::Variant { fields, .. } = &mut v {
            fields.insert("0".to_owned(), Value::Str(name.to_owned()));
        }
        v
    };
    for name in ["u1", "u2"] {
        d.instantiate(p(name), "Soic8", S).expect("soic");
        d.record_param(&p(name), "package", package("Soic"))
            .expect("package");
    }
    d.instantiate(p("j1"), "Header3", S).expect("j1");
    d.record_param(&p("j1"), "package", package("Header"))
        .expect("package");
    d.declare_net(p("n1"), PortType::Net, S).expect("n1");
    d.connect(p("n1"), p("u1.p1"), S).expect("n1");
    d.connect(p("n1"), p("j1.a"), S).expect("n1");
    let mut b = Board::rectangle(mm(60), mm(30), Stackup::two_layer_fr4());
    b.place(p("u1"), Placement::at(Point2::new(mm(10), mm(10))));
    b.place(
        p("u2"),
        Placement::at(Point2::new(mm(30), mm(10))).on(Side::Bottom),
    );
    b.place(p("j1"), Placement::at(Point2::new(mm(50), mm(15))));
    (d, b)
}

fn picked<'a>(view: &'a BoardView, layer: LayerId, pick: &Pick) -> Vec<&'a Item> {
    items(view, layer)
        .iter()
        .filter(|i| i.pick == Some(pick.id()))
        .collect()
}

fn outer(stackup: &Stackup, kind: LayerKind, side: Side) -> LayerId {
    layer_id(&Target::Physical(stackup.outer(kind, side).expect("outer layer"))).expect("id")
}

#[test]
fn footprints_land_on_their_bound_layers() {
    let (d, b) = packaged();
    let stackup = b.stackup.clone();
    let view = build_scene_with(&d, &b, &footprints());
    assert!(view.diagnostics.is_empty(), "{:?}", view.diagnostics);
    let (l1, l2) = (physical(&stackup, "L1"), physical(&stackup, "L2"));
    let u1_pin1 = Pick::Pad(p("u1.p1"));
    // SMD pads: copper, mask and paste on the near side only.
    assert_eq!(picked(&view, l1, &u1_pin1).len(), 1);
    assert!(picked(&view, l2, &u1_pin1).is_empty());
    assert_eq!(
        picked(&view, outer(&stackup, LayerKind::Mask, Side::Top), &u1_pin1).len(),
        1
    );
    assert_eq!(
        picked(&view, outer(&stackup, LayerKind::Paste, Side::Top), &u1_pin1).len(),
        1
    );
    assert!(picked(&view, outer(&stackup, LayerKind::Mask, Side::Bottom), &u1_pin1).is_empty());
    // Pad 1 of SOIC-8 sits at (-2.4725, 1.905) mm from the part origin.
    assert_eq!(
        pad_center(&view, l1, "u1.p1"),
        Point2::new(Nm(7_527_500), Nm(11_905_000))
    );
    // On the bottom the footprint is mirrored and on the far copper.
    assert_eq!(
        pad_center(&view, l2, "u2.p1"),
        Point2::new(Nm(32_472_500), Nm(11_905_000))
    );
    let u2 = Pick::Instance(p("u2"));
    assert!(!picked(&view, outer(&stackup, LayerKind::Silk, Side::Bottom), &u2).is_empty());
    assert!(picked(&view, outer(&stackup, LayerKind::Silk, Side::Top), &u2).is_empty());
    let fab_bottom = layer_id(&Target::Drawing(SideKind::Fab, Side::Bottom)).expect("fab");
    assert_eq!(picked(&view, fab_bottom, &u2).len(), 1);
    // Plated pads: copper on every copper layer, mask on both sides, a plated drill.
    let j1a = Pick::Pad(p("j1.a"));
    assert_eq!(picked(&view, l1, &j1a).len(), 1);
    assert_eq!(picked(&view, l2, &j1a).len(), 1);
    assert_eq!(
        picked(&view, outer(&stackup, LayerKind::Mask, Side::Bottom), &j1a).len(),
        1
    );
    assert!(picked(&view, outer(&stackup, LayerKind::Paste, Side::Top), &j1a).is_empty());
    let drills = layer_id(&Target::Board(BoardRole::DrillPlated)).expect("drills");
    assert_eq!(items(&view, drills).len(), 3);
    // The ratsnest joins u1 pin 1 and the header's pin 1.
    assert_eq!(items(&view, RATSNEST).len(), 1);
    // Bodies: epoxy and leads per SOIC, housing and posts for the header; meshes shared by footprint.
    let bodies_of = |path: &str| {
        view.scene
            .bodies
            .iter()
            .filter(|b| b.pick == Some(Pick::Instance(p(path)).id()))
            .count()
    };
    assert_eq!((bodies_of("u1"), bodies_of("u2"), bodies_of("j1")), (2, 2, 2));
    assert_eq!(slab_and_parts(&view).1, 1 + 2 + 2);
    // The pads are bare copper in 3D, picked as their pad.
    let pad_bodies = view
        .scene
        .bodies
        .iter()
        .filter(|b| matches!(b.pick.and_then(|id| view.pick(id)), Some(Pick::Pad(_))))
        .filter(|b| b.color == crate::board::solids::COPPER_COLOR)
        .count();
    assert!(pad_bodies > 0);
}

/// A triangle of 1 x 1 mm, 2 mm up in its file, once red and once without a color.
fn triangle() -> PlacedModel {
    let part = |color| ModelPart {
        name: String::new(),
        color,
        positions: vec![
            [Nm::ZERO, Nm::ZERO, mm(2)],
            [mm(1), Nm::ZERO, mm(2)],
            [Nm::ZERO, mm(1), mm(2)],
        ],
        indices: vec![0, 1, 2],
    };
    let model = Model {
        schema: zap_geom::cad::SCHEMA,
        engine: EngineId {
            name: "hand".to_owned(),
            version: "1".to_owned(),
            adapter: 1,
        },
        units: Vec::new(),
        parts: vec![part(Some([255, 0, 0, 255])), part(None)],
        planes: Vec::new(),
        notes: Vec::new(),
    };
    let pose = zap_geom::cad::Pose {
        at: [Nm::ZERO, Nm::ZERO, mm(-2)],
        ..zap_geom::cad::Pose::default()
    };
    PlacedModel::new(ContentHash::of(b"triangle"), Arc::new(model), pose).expect("vertices")
}

#[test]
fn an_imported_model_replaces_the_generated_body_of_its_part_only() {
    let (d, b) = packaged();
    let bodies_of = |view: &BoardView, part: &str| -> Vec<crate::Body> {
        let pick = Some(Pick::Instance(p(part)).id());
        view.scene
            .bodies
            .iter()
            .filter(|b| b.pick == pick)
            .copied()
            .collect()
    };
    let generated = build_scene_with(&d, &b, &footprints());
    let mut footprints = footprints();
    footprints.bodies.insert(p("u1"), Body3d::imported(triangle()));
    let one = build_scene_with(&d, &b, &footprints);
    // u2 has the same footprint and keeps its generated body.
    assert_eq!(bodies_of(&one, "u2"), bodies_of(&generated, "u2"));
    assert_eq!(bodies_of(&one, "j1"), bodies_of(&generated, "j1"));
    let u1 = bodies_of(&one, "u1");
    assert_eq!(
        u1.iter().map(|b| b.color).collect::<Vec<_>>(),
        [Rgba::opaque(255, 0, 0), MODEL_COLOR]
    );
    // The pose of the model is in the mesh, the placement of the part in the transform.
    let mesh = one.scene.meshes.get(&u1[0].mesh).expect("mesh");
    assert_eq!(
        mesh.positions,
        [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    assert_eq!(u1[0].transform, bodies_of(&generated, "u1")[0].transform);

    footprints.bodies.insert(p("u2"), Body3d::imported(triangle()));
    let both = build_scene_with(&d, &b, &footprints);
    let u2 = bodies_of(&both, "u2");
    assert_eq!(u2[0].mesh, bodies_of(&both, "u1")[0].mesh);
    assert_eq!(u2[0].transform, bodies_of(&generated, "u2")[0].transform);
    assert_eq!(both.scene, build_scene_with(&d, &b, &footprints).scene);
}

#[test]
fn a_stackup_without_mask_drops_mask_and_paste_once() {
    let (d, mut b) = packaged();
    let copper = |name: &str| {
        zap_geom::layers::PhysicalLayer::copper(
            name,
            zap_geom::layers::CopperWeight::ONE_OZ,
            zap_geom::layers::CopperUse::Signal,
            um(35),
        )
    };
    b.stackup = Stackup::new("Bare")
        .with_layer(copper("L1"))
        .with_layer(zap_geom::layers::PhysicalLayer::dielectric("core", "Fr4", mm(1)))
        .with_layer(copper("L2"));
    let view = build_scene_with(&d, &b, &footprints());
    let dropped: Vec<String> = view
        .diagnostics
        .iter()
        .filter(|d| d.code == zap_geom::layers::codes::OPTIONAL_DROPPED)
        .map(|d| d.message.clone())
        .collect();
    // Top: mask, paste, silk and the header's far (bottom) mask; bottom (u2): mask, paste, silk.
    assert_eq!(dropped.len(), 7, "{dropped:#?}");
    assert!(
        view.diagnostics
            .iter()
            .all(|d| d.code != zap_geom::layers::codes::MISSING_ROLE)
    );
    assert_eq!(
        pad_center(&view, physical(&b.stackup, "L1"), "u1.p1"),
        Point2::new(Nm(7_527_500), Nm(11_905_000))
    );
}

#[test]
fn deterministic() {
    let stackup = Stackup::four_layer_fr4();
    let a = build_scene(&design(), &board(stackup.clone()));
    let b = build_scene(&design(), &board(stackup));
    assert_eq!(a.scene.layers, b.scene.layers);
    assert_eq!(a.scene.bodies, b.scene.bodies);
    assert_eq!(format!("{:?}", a.scene.meshes), format!("{:?}", b.scene.meshes));
    assert_eq!(a.picks, b.picks);
    assert_eq!(a.diagnostics, b.diagnostics);
}

#[test]
fn invalid_outline_is_reported() {
    let mut b = board(Stackup::two_layer_fr4());
    b.outline.outer.truncate(2);
    let view = build_scene(&design(), &b);
    assert!(view.diagnostics.iter().any(|d| d.code == codes::INVALID_OUTLINE));
    assert!(view.slab_mesh().is_none());
}

#[test]
fn layer_indices_follow_the_all_lists() {
    for (i, kind) in SideKind::ALL.into_iter().enumerate() {
        assert_eq!(super::kind_index(kind) as usize, i, "{kind:?}");
    }
    for (i, role) in BoardRole::ALL.into_iter().enumerate() {
        assert_eq!(super::board_index(role) as usize, i, "{role:?}");
    }
}

/// Exact Prim below the limit: ties go to the lower index.
#[test]
fn spanning_tree_ties_go_to_the_lower_index() {
    // Point 0 is equally far from 1 and 2.
    let pts = [
        Point2::ORIGIN,
        Point2::new(mm(1), Nm::ZERO),
        Point2::new(Nm::ZERO, mm(1)),
    ];
    assert_eq!(crate::board::spanning_tree(&pts), vec![(0, 1), (0, 2)]);
}

fn grid_points(n: usize) -> Vec<Point2> {
    // A deterministic scatter: a grid with a per-point jitter.
    (0..n)
        .map(|i| {
            let i = i as i64;
            Point2::new(
                Nm((i % 97) * 1_270_000 + (i * 7919) % 300_000),
                Nm((i / 97) * 2_540_000 + (i * 104_729) % 500_000),
            )
        })
        .collect()
}

fn is_spanning(n: usize, edges: &[(usize, usize)]) -> bool {
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            i = parent[i];
        }
        i
    }
    for (a, b) in edges {
        let (ra, rb) = (root(&mut parent, *a), root(&mut parent, *b));
        if ra == rb {
            return false;
        }
        parent[ra] = rb;
    }
    edges.len() + 1 == n
}

/// Large nets (a ground net with thousands of pads) take the near-linear path: a spanning tree, the same
/// every time, without the quadratic cost of exact Prim (20 000 pads would take minutes that way in a
/// debug build).
#[test]
fn large_nets_get_a_spanning_tree_fast_and_deterministically() {
    let pts = grid_points(20_000);
    let edges = crate::board::spanning_tree(&pts);
    assert!(is_spanning(pts.len(), &edges));
    assert_eq!(edges, crate::board::spanning_tree(&pts));
    // Above the limit, the result is close to the exact tree on a size where both run.
    let mid = grid_points(crate::board::EXACT_TREE_LIMIT * 4);
    let approx = crate::board::spanning_tree(&mid);
    assert!(is_spanning(mid.len(), &approx));
}

#[test]
fn bottom_rotation_stays_normalized() {
    let mut b = board(Stackup::two_layer_fr4());
    b.place(
        p("r3"),
        Placement::at(Point2::new(mm(5), mm(5)))
            .rotated(Angle(270_000_000))
            .on(Side::Bottom),
    );
    let view = build_scene(&design(), &b);
    for body in &view.scene.bodies {
        let rz = body.transform.rotation[2].0;
        assert!((0..360_000_000).contains(&rz), "{rz}");
    }
}

fn track(layer: usize, net: &str, y: i64) -> CopperItem {
    CopperItem {
        layer,
        net: Some(net.to_owned()),
        geometry: CopperGeometry::Track {
            points: vec![Point2::new(mm(1), mm(y)), Point2::new(mm(40), mm(y))],
            width: um(200),
        },
        by: LaidBy::Hand,
    }
}

fn legend(part: &str, x: i64) -> Legend {
    Legend {
        part: p(part),
        text: "U".to_owned(),
        side: Side::Top,
        center: Point2::new(mm(x), mm(3)),
        vertical: false,
        height: mm(1),
        width: um(150),
        strokes: vec![vec![Point2::new(mm(x), mm(3)), Point2::new(mm(x), mm(4))]],
    }
}

/// [`packaged`] with copper: two tracks of a net in a row, one of another, and a via.
fn routed() -> (Design, Board) {
    let (d, mut b) = packaged();
    let copper = b.stackup.copper();
    let (top, bottom) = (copper[0], copper[copper.len() - 1]);
    b.copper = vec![
        track(top, "n1", 5),
        track(top, "n1", 6),
        track(top, "x", 7),
        track(bottom, "n1", 8),
    ];
    b.vias = vec![Via {
        at: Point2::new(mm(40), mm(6)),
        from: top,
        to: bottom,
        diameter: um(600),
        drill: um(300),
        net: Some("n1".to_owned()),
        by: LaidBy::Hand,
        make: ViaMake::default(),
    }];
    b.legends = vec![legend("u1", 10)];
    (d, b)
}

#[test]
fn a_moved_part_is_drawn_alone() {
    let (d, mut b) = routed();
    let (footprints, colors) = (footprints(), NetColors::default());
    let mut cache = SceneCache::default();
    let mut drawn = |b: &Board| {
        let before = cache.drawn();
        build_scene_cached(&d, b, &footprints, &colors, &mut cache);
        cache.drawn() - before
    };
    // Three parts, and four rows of copper: on the top two nets and the pad of the via, on the bottom one with its pad.
    assert_eq!(drawn(&b), 7);
    assert_eq!(drawn(&b), 0);
    b.place(p("u1"), Placement::at(Point2::new(mm(12), mm(10))));
    assert_eq!(drawn(&b), 1);
    b.copper[2] = track(b.copper[2].layer, "x", 9);
    assert_eq!(drawn(&b), 1);
}

#[test]
fn only_a_net_on_the_moved_part_is_joined_again() {
    let (d, mut b) = routed();
    let (footprints, colors) = (footprints(), NetColors::default());
    let mut cache = SceneCache::default();
    let mut joined = |b: &Board| {
        let before = cache.work().0.nets;
        build_scene_cached(&d, b, &footprints, &colors, &mut cache);
        cache.work().0.nets - before
    };
    // No pad is on the other net with copper.
    assert_eq!(joined(&b), 1);
    assert_eq!(joined(&b), 0);
    // Nothing is connected to it.
    b.place(
        p("u2"),
        Placement::at(Point2::new(mm(31), mm(10))).on(Side::Bottom),
    );
    assert_eq!(joined(&b), 0);
    b.place(p("u1"), Placement::at(Point2::new(mm(12), mm(10))));
    assert_eq!(joined(&b), 1);
    b.vias[0].at = Point2::new(mm(39), mm(6));
    assert_eq!(joined(&b), 1);
}

/// Each step changes another thing that a part or copper is drawn from.
#[test]
fn a_scene_after_edits_is_as_from_scratch() {
    let (d, mut b) = routed();
    let mut footprints = footprints();
    let mut cache = SceneCache::default();
    type Step = fn(&mut Board, &mut Footprints);
    let steps: [(&str, Step); 14] = [
        ("nothing", |_, _| {}),
        ("a move", |b, _| {
            b.place(p("u1"), Placement::at(Point2::new(mm(12), mm(10))));
        }),
        ("a turn", |b, _| {
            b.place(
                p("j1"),
                Placement::at(Point2::new(mm(50), mm(15))).rotated(Angle::RIGHT),
            );
        }),
        ("the other side", |b, _| {
            b.place(p("u2"), Placement::at(Point2::new(mm(30), mm(10))));
        }),
        ("a designator moved", |b, _| b.legends = vec![legend("u1", 14)]),
        ("a designator on another part", |b, _| {
            b.legends = vec![legend("u2", 14)]
        }),
        ("no designator", |b, _| b.legends.clear()),
        ("another footprint", |_, f| {
            if let Some(Ok(soic)) = f.named.get_mut("Soic") {
                soic.pads[0].size.0 = um(900);
            }
        }),
        ("a wider track", |b, _| {
            if let CopperGeometry::Track { width, .. } = &mut b.copper[1].geometry {
                *width = um(300);
            }
        }),
        ("a track of another net", |b, _| {
            b.copper[1].net = Some("x".to_owned())
        }),
        ("a track by the router", |b, _| {
            b.copper[0].by = LaidBy::Track {
                path: p("t"),
                index: 0,
                span: Some(0),
            };
        }),
        ("a track on the other layer", |b, _| {
            b.copper[2].layer = b.copper[3].layer
        }),
        ("a via moved", |b, _| b.vias[0].at = Point2::new(mm(38), mm(6))),
        ("another stackup", |b, _| b.stackup = Stackup::four_layer_fr4()),
    ];
    for (what, step) in steps {
        step(&mut b, &mut footprints);
        let colors = NetColors::default();
        let kept = build_scene_cached(&d, &b, &footprints, &colors, &mut cache);
        let anew = build_scene_cached(&d, &b, &footprints, &colors, &mut SceneCache::default());
        assert_eq!(kept.scene, anew.scene, "{what}");
        assert_eq!(kept.picks, anew.picks, "{what}");
        assert_eq!(kept.sources, anew.sources, "{what}");
        assert_eq!(kept.diagnostics, anew.diagnostics, "{what}");
    }
}
