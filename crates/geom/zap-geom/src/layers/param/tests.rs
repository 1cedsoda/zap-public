use zap_base::num::Nm;
use zap_model::Path;

use crate::layers::{CopperUse, LayerParam, Requirement, Side, Stackup, codes, resolve_params};

fn antenna() -> Vec<LayerParam> {
    vec![
        LayerParam::copper("rf"),
        LayerParam::copper("ref")
            .require(Requirement::Use(CopperUse::Plane))
            .require(Requirement::AdjacentTo("rf".into())),
    ]
}

fn names(s: &Stackup, resolution: &crate::layers::ParamResolution) -> Vec<(String, String)> {
    resolution
        .layers
        .iter()
        .map(|(k, v)| (k.clone(), s.layer(*v).expect("layer").name.clone()))
        .collect()
}

#[test]
fn adjacent_plane_on_four_layers() {
    let s = Stackup::four_layer_fr4();
    let top = resolve_params(&s, Side::Top, &antenna(), &Path::root().child("ant"));
    assert!(top.diagnostics.is_empty(), "{:?}", top.diagnostics);
    assert_eq!(
        names(&s, &top),
        vec![("ref".into(), "L2".into()), ("rf".into(), "L1".into())]
    );

    let bottom = resolve_params(&s, Side::Bottom, &antenna(), &Path::root().child("ant"));
    assert_eq!(
        names(&s, &bottom),
        vec![("ref".into(), "L3".into()), ("rf".into(), "L4".into())]
    );
}

#[test]
fn dielectric_range_is_checked() {
    let s = Stackup::four_layer_fr4();
    let mut params = antenna();
    params[1].requirements.push(Requirement::Dielectric {
        other: "rf".into(),
        min: Nm(100_000),
        max: Nm(250_000),
    });
    let ok = resolve_params(&s, Side::Top, &params, &Path::root());
    assert!(ok.diagnostics.is_empty());
    params[1].requirements[2] = Requirement::Dielectric {
        other: "rf".into(),
        min: Nm(300_000),
        max: Nm(400_000),
    };
    let bad = resolve_params(&s, Side::Top, &params, &Path::root());
    assert!(bad.layers.is_empty());
    assert_eq!(bad.diagnostics.len(), 1);
    assert_eq!(bad.diagnostics[0].code, codes::UNSATISFIABLE);
}

#[test]
fn no_plane_on_two_layers() {
    let s = Stackup::two_layer_fr4();
    let r = resolve_params(&s, Side::Top, &antenna(), &Path::root().child("ant"));
    assert!(!r.layers.contains_key("ref"));
    assert_eq!(r.diagnostics.len(), 1);
    assert_eq!(r.diagnostics[0].code, codes::UNSATISFIABLE);
    assert!(r.diagnostics[0].message.contains("`ref`"));
}

#[test]
fn optional_parameter_is_dropped() {
    let s = Stackup::two_layer_fr4();
    let mut params = antenna();
    params[1].optional = true;
    let r = resolve_params(&s, Side::Top, &params, &Path::root());
    assert_eq!(r.dropped, vec!["ref".to_owned()]);
    assert_eq!(names(&s, &r), vec![("rf".into(), "L1".into())]);
    assert_eq!(r.diagnostics.len(), 1);
    assert_eq!(r.diagnostics[0].code, codes::OPTIONAL_DROPPED);
}

#[test]
fn explicit_binding_wins_and_is_checked() {
    let s = Stackup::four_layer_fr4();
    let mut params = antenna();
    params[0].explicit = Some("L4".into());
    let r = resolve_params(&s, Side::Top, &params, &Path::root());
    assert_eq!(
        names(&s, &r),
        vec![("ref".into(), "L3".into()), ("rf".into(), "L4".into())]
    );

    params[1].explicit = Some("L2".into());
    let r = resolve_params(&s, Side::Top, &params, &Path::root());
    assert_eq!(r.diagnostics[0].code, codes::UNSATISFIABLE);

    params[1].explicit = Some("L9".into());
    let r = resolve_params(&s, Side::Top, &params, &Path::root());
    assert!(r.diagnostics.iter().any(|d| d.code == codes::UNKNOWN_LAYER));
}

#[test]
fn unknown_parameter_reference() {
    let s = Stackup::four_layer_fr4();
    let params = vec![LayerParam::copper("a").require(Requirement::AdjacentTo("nope".into()))];
    let r = resolve_params(&s, Side::Top, &params, &Path::root());
    assert_eq!(r.diagnostics[0].code, codes::UNKNOWN_PARAM);
    assert_eq!(names(&s, &r), vec![("a".into(), "L1".into())]);
}

#[test]
fn only_the_conflicting_optional_parameter_is_dropped() {
    let s = Stackup::four_layer_fr4();
    let params = vec![
        LayerParam::copper("rf"),
        LayerParam::copper("shield")
            .require(Requirement::Use(CopperUse::Plane))
            .require(Requirement::AdjacentTo("rf".into()))
            .optional(),
        // Wants the same single plane next to `rf` as `shield`, on a different layer: cannot hold together.
        LayerParam::copper("guard")
            .require(Requirement::Use(CopperUse::Plane))
            .require(Requirement::AdjacentTo("rf".into()))
            .require(Requirement::Dielectric {
                other: "shield".into(),
                min: Nm(0),
                max: Nm(10_000_000),
            })
            .optional(),
    ];
    let r = resolve_params(&s, Side::Top, &params, &Path::root().child("ant"));
    assert_eq!(
        names(&s, &r),
        vec![("rf".into(), "L1".into()), ("shield".into(), "L2".into())]
    );
    assert_eq!(r.dropped, vec!["guard".to_owned()]);
}

#[test]
fn a_requirement_on_an_unbound_parameter_does_not_hold() {
    let s = Stackup::four_layer_fr4();
    let params = vec![
        LayerParam::copper("rf").on("L9"),
        LayerParam::copper("ref").require(Requirement::AdjacentTo("rf".into())),
    ];
    let r = resolve_params(&s, Side::Top, &params, &Path::root().child("ant"));
    assert!(r.layers.is_empty(), "{:?}", r.layers);
    let codes: Vec<_> = r.diagnostics.iter().map(|d| d.code).collect();
    assert!(
        codes.contains(&codes::UNKNOWN_LAYER) && codes.contains(&codes::UNSATISFIABLE),
        "{codes:?}"
    );
}

#[test]
fn adjacency_across_kinds_is_reported_as_such() {
    let s = Stackup::four_layer_fr4();
    let params = vec![
        LayerParam::copper("rf"),
        LayerParam::new("cover", crate::layers::LayerKind::Mask)
            .require(Requirement::AdjacentTo("rf".into())),
    ];
    let r = resolve_params(&s, Side::Top, &params, &Path::root().child("ant"));
    assert!(!r.layers.contains_key("cover"));
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == codes::UNSATISFIABLE && d.message.contains("same kind")),
        "{:?}",
        r.diagnostics
    );
}

#[test]
fn requirements_print_lengths_exactly() {
    let r = Requirement::Dielectric {
        other: "rf".into(),
        min: Nm(120_000),
        max: Nm(1),
    };
    assert_eq!(r.to_string(), "dielectric to `rf` in 0.12mm .. 0.000001mm");
}
