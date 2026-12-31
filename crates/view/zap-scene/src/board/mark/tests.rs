use super::*;
use crate::board::Pick;

#[test]
fn marks_are_boxes_on_their_own_layer_coloured_by_severity() {
    let at = Rect {
        min: Point2::ORIGIN,
        max: Point2::new(Nm(100), Nm(100)),
    };
    let mut scene = Scene::new(Rgba::opaque(0, 0, 0));
    mark(&mut scene, [(at, Severity::Error), (at, Severity::Warning)]);
    let layer = scene.layers.get(&DRC_LAYER).expect("layer");
    assert_eq!(layer.items.len(), 2);
    let colors: Vec<_> = layer.items.iter().map(|item| item.style.color).collect();
    assert_eq!(colors, [Some(ERROR_COLOR), Some(WARNING_COLOR)]);
}

#[test]
fn both_bodies_of_a_collision_are_colored_and_no_other() {
    let mut scene = Scene::new(Rgba::opaque(0, 0, 0));
    let of = |name: &str| Pick::Instance(zap_model::Path::root().child(name));
    let plain = Rgba::opaque(1, 2, 3);
    for pick in [of("u1"), of("case"), of("r1")] {
        scene.bodies.push(crate::Body {
            mesh: crate::MeshId(1),
            transform: crate::Transform3::IDENTITY,
            color: plain,
            visible: true,
            pick: Some(pick.id()),
            source: None,
        });
    }
    mark_bodies(&mut scene.bodies, &[of("u1").id(), of("case").id()].into());
    let colors: Vec<Rgba> = scene.bodies.iter().map(|b| b.color).collect();
    assert_eq!(colors, [ERROR_COLOR, ERROR_COLOR, plain]);
}
