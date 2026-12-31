use crate::{Body, Mesh};
use zap_base::num::{Nm, Point2};
use zap_geom::layers::Stackup;
use zap_geom::poly::Shape;
use zap_model::Design;

use super::{COPPER_COLOR, MASKED_COPPER_COLOR, core_range, outer_copper, z_range};
use crate::board::SceneCache;
use crate::board::{BoardView, Pick, build_scene, build_scene_cached};
use zap_geom::board::copper::{CopperGeometry, CopperItem, Via};
use zap_geom::board::{Board, Footprints};

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

/// A bare 4-layer board with a top track (net `sig`), a top zone and a through via (net `gnd`) and a
/// bottom track (net `sig`).
fn board() -> Board {
    let mut b = Board::rectangle(mm(40), mm(30), Stackup::four_layer_fr4());
    let (top, bottom) = outer_copper(&b.stackup).expect("copper");
    b.copper.push(CopperItem {
        by: Default::default(),
        layer: top,
        net: Some("sig".into()),
        geometry: CopperGeometry::Track {
            points: vec![pt(2, 2), pt(20, 2)],
            width: Nm(250_000),
        },
    });
    b.copper.push(CopperItem {
        by: Default::default(),
        layer: top,
        net: Some("gnd".into()),
        geometry: CopperGeometry::Area(Shape::rect(pt(5, 10), pt(25, 25)).expect("zone")),
    });
    b.copper.push(CopperItem {
        by: Default::default(),
        layer: bottom,
        net: Some("sig".into()),
        geometry: CopperGeometry::Track {
            points: vec![pt(2, 5), pt(30, 5)],
            width: Nm(300_000),
        },
    });
    b.vias.push(Via {
        by: Default::default(),
        make: Default::default(),
        at: pt(15, 15),
        drill: Nm(300_000),
        diameter: Nm(600_000),
        from: top,
        to: bottom,
        net: Some("gnd".into()),
    });
    b
}

fn z_span(mesh: &Mesh) -> (f32, f32) {
    let mesh = mesh.whole();
    let zs = mesh.positions.iter().map(|p| p[2]);
    (zs.clone().fold(f32::MAX, f32::min), zs.fold(f32::MIN, f32::max))
}

fn f(v: Nm) -> f32 {
    v.0 as f32 / 1e6
}

fn bodies<'a>(view: &'a BoardView, pick: &Pick) -> Vec<(&'a Body, &'a Mesh)> {
    view.scene
        .bodies
        .iter()
        .filter(|b| b.pick == Some(pick.id()))
        .filter_map(|b| Some((b, &**view.scene.meshes.get(&b.mesh)?)))
        .collect()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn copper_sits_at_the_stackup_heights() {
    let b = board();
    let view = build_scene(&Design::new(), &b);
    let (top, bottom) = outer_copper(&b.stackup).expect("copper");
    let (top_lo, top_hi) = z_range(&b.stackup, top).expect("top");
    let (bottom_lo, bottom_hi) = z_range(&b.stackup, bottom).expect("bottom");

    // `sig`: one top and one bottom extrusion, each exactly its copper layer's thickness.
    let sig = bodies(&view, &Pick::Net("sig".into()));
    let spans: Vec<(f32, f32)> = sig.iter().map(|(_, m)| z_span(m)).collect();
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert!(
        spans
            .iter()
            .any(|s| close(s.0, f(top_lo)) && close(s.1, f(top_hi)))
    );
    assert!(
        spans
            .iter()
            .any(|s| close(s.0, f(bottom_lo)) && close(s.1, f(bottom_hi)))
    );
    // Under mask: the masked copper colour.
    assert!(sig.iter().all(|(body, _)| body.color == MASKED_COPPER_COLOR));

    // `gnd`: zone and via pad on top, via pad on bottom, and the barrel through the board.
    let gnd = bodies(&view, &Pick::Net("gnd".into()));
    let spans: Vec<(f32, f32)> = gnd.iter().map(|(_, m)| z_span(m)).collect();
    assert_eq!(gnd.len(), 3, "{spans:?}");
    assert!(
        gnd.iter().any(|(body, m)| body.color == COPPER_COLOR
            && close(z_span(m).0, f(bottom_lo))
            && close(z_span(m).1, f(top_hi))),
        "barrel: {spans:?}"
    );

    // The slab fills the space between the outer copper layers.
    let (core_lo, core_hi) = core_range(&b.stackup);
    assert_eq!(core_lo, bottom_hi);
    assert_eq!(core_hi, top_lo);
    let slab = view.slab_mesh().expect("slab");
    let (lo, hi) = z_span(slab);
    assert!(close(lo, f(core_lo)) && close(hi, f(core_hi)));
}

#[test]
fn the_via_hole_goes_through_slab_and_copper() {
    let b = board();
    let view = build_scene(&Design::new(), &b);
    let at = [15.0f32, 15.0];
    // No vertex of the slab or the zone lies within the drill (0.15 mm radius); some lie on its rim.
    let slab = view.slab_mesh().expect("slab");
    let gnd = bodies(&view, &Pick::Net("gnd".into()));
    for mesh in std::iter::once(slab).chain(
        gnd.iter()
            .filter(|(b, _)| b.color != COPPER_COLOR)
            .map(|(_, m)| *m),
    ) {
        let r = |p: &[f32; 3]| ((p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2)).sqrt();
        assert!(mesh.positions.iter().all(|p| r(p) > 0.149));
        assert!(mesh.positions.iter().any(|p| r(p) < 0.151));
    }
}

#[test]
fn equal_boards_give_equal_meshes_and_the_cache_agrees() {
    let b = board();
    let a = build_scene(&Design::new(), &b);
    let again = build_scene(&Design::new(), &b);
    assert_eq!(a.scene.bodies, again.scene.bodies);
    assert_eq!(a.scene.meshes, again.scene.meshes);

    let mut cache = SceneCache::default();
    let colors = crate::NetColors::default();
    let first = build_scene_cached(&Design::new(), &b, &Footprints::default(), &colors, &mut cache);
    let cached = build_scene_cached(&Design::new(), &b, &Footprints::default(), &colors, &mut cache);
    assert_eq!(first.scene.meshes, a.scene.meshes);
    assert_eq!(cached.scene.meshes, a.scene.meshes);
    assert_eq!(cached.scene.bodies, a.scene.bodies);

    // A moved via changes the slab's mesh, and with it the slab's id.
    let mut moved = b.clone();
    moved.vias[0].at = pt(16, 15);
    let other = build_scene_cached(
        &Design::new(),
        &moved,
        &Footprints::default(),
        &colors,
        &mut cache,
    );
    let slab_id = |v: &BoardView| {
        v.scene
            .bodies
            .iter()
            .find(|b| b.pick == Some(Pick::Board.id()))
            .map(|b| b.mesh)
    };
    assert_ne!(slab_id(&other), slab_id(&a));
}

#[test]
fn zones_are_drawn_dimmed_below_tracks_in_2d() {
    let b = board();
    let view = build_scene(&Design::new(), &b);
    let (top, _) = outer_copper(&b.stackup).expect("copper");
    let layer = crate::board::layer_id(&zap_geom::layers::Target::Physical(top)).expect("layer");
    let items = &view.scene.layers[&layer].items;
    let zone = items
        .iter()
        .position(|i| matches!(i.shape, crate::Shape::Polygon(_)))
        .expect("zone");
    let track = items
        .iter()
        .position(|i| matches!(i.shape, crate::Shape::Polyline(_)))
        .expect("track");
    assert!(zone < track);
    assert_eq!(
        items.iter().nth(zone).unwrap().style.color.map(|c| c.a),
        Some(crate::board::ZONE_ALPHA)
    );
}
