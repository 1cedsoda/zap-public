use zap_model::Path;

use crate::layers::{
    Binding, BoardRole, LayerKind, PhysicalLayer, Role, RoleRequest, Side, SideKind, Stackup, Target, codes,
};

fn physical(stackup: &Stackup, binding: &Binding, role: Role) -> String {
    let index = binding.physical(&role).expect("bound to one physical layer");
    stackup.layer(index).expect("layer").name.clone()
}

#[test]
fn two_layers_top_and_bottom() {
    let s = Stackup::two_layer_fr4();
    let top = Binding::standard(&s, Side::Top);
    assert!(!top.mirror());
    assert_eq!(physical(&s, &top, Role::Near), "L1");
    assert_eq!(physical(&s, &top, Role::Far), "L2");
    assert_eq!(physical(&s, &top, SideKind::Mask.near()), "mask_top");
    assert_eq!(physical(&s, &top, SideKind::Silk.far()), "silk_bottom");
    assert_eq!(physical(&s, &top, SideKind::Paste.near()), "paste_top");
    assert_eq!(top.get(&Role::Inner(1)), None);

    let bottom = Binding::standard(&s, Side::Bottom);
    assert!(bottom.mirror());
    assert_eq!(physical(&s, &bottom, Role::Near), "L2");
    assert_eq!(physical(&s, &bottom, Role::Far), "L1");
    assert_eq!(physical(&s, &bottom, SideKind::Mask.near()), "mask_bottom");
    assert_eq!(physical(&s, &bottom, SideKind::Paste.far()), "paste_top");
    assert_eq!(
        bottom.get(&SideKind::Courtyard.near()),
        Some(&[Target::Drawing(SideKind::Courtyard, Side::Bottom)][..])
    );
    assert_eq!(
        bottom.get(&Role::Board(BoardRole::Outline)),
        Some(&[Target::Board(BoardRole::Outline)][..])
    );
}

#[test]
fn four_layers_inner_count_from_near() {
    let s = Stackup::four_layer_fr4();
    let top = Binding::standard(&s, Side::Top);
    assert_eq!(physical(&s, &top, Role::Inner(1)), "L2");
    assert_eq!(physical(&s, &top, Role::Inner(2)), "L3");
    assert_eq!(top.get(&Role::Inner(3)), None);
    let bottom = Binding::standard(&s, Side::Bottom);
    assert_eq!(physical(&s, &bottom, Role::Near), "L4");
    assert_eq!(physical(&s, &bottom, Role::Inner(1)), "L3");
    assert_eq!(physical(&s, &bottom, Role::Inner(2)), "L2");
    assert_eq!(physical(&s, &bottom, Role::Far), "L1");
    let all = bottom.get(&Role::AllCopper).expect("all copper");
    assert_eq!(all.len(), 4);
}

#[test]
fn nested_block_on_bottom_flips_and_keeps_explicit() {
    let s = Stackup::four_layer_fr4();
    let mut parent = Binding::standard(&s, Side::Bottom);
    parent
        .bind_named(&s, Role::custom("rf"), &["L1"], zap_base::diag::Span::DETACHED)
        .expect("L1");
    let child = parent.for_child(&s, Side::Bottom);
    assert_eq!(child.side(), Side::Top);
    assert_eq!(physical(&s, &child, Role::Near), "L1");
    assert_eq!(physical(&s, &child, Role::custom("rf")), "L1");
}

#[test]
fn missing_roles_are_reported_at_the_instance() {
    let s = Stackup::new("Bare")
        .with_layer(PhysicalLayer::new(
            "L1",
            LayerKind::Copper,
            "Copper",
            zap_base::num::Nm(35_000),
        ))
        .with_custom_role("Stiffener");
    let binding = Binding::standard(&s, Side::Top);
    let instance = Path::root().child("ant");
    let bound = binding.require(
        &s,
        &[
            RoleRequest::required(Role::Near),
            RoleRequest::required(Role::Far),
            RoleRequest::required(Role::custom("Carbon")),
            RoleRequest::optional(SideKind::Paste.near()),
            RoleRequest::required(Role::custom("Stiffener")),
        ],
        &instance,
    );
    assert!(bound.targets.contains_key(&Role::Near));
    assert!(bound.targets.contains_key(&Role::custom("Stiffener")));
    assert_eq!(bound.dropped, vec![SideKind::Paste.near()]);
    let codes: Vec<&str> = bound.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(
        codes,
        vec![
            codes::MISSING_ROLE.as_str(),
            codes::OPTIONAL_DROPPED.as_str(),
            codes::MISSING_ROLE.as_str(),
        ]
    );
    assert!(bound.diagnostics.iter().all(|d| d.path.as_deref() == Some("ant")));
    assert!(bound.diagnostics[0].message.contains("`Far`"));
    assert!(bound.diagnostics[2].message.contains("`Carbon`"));
}

#[test]
fn required_wins_over_optional_for_the_same_role() {
    let s = Stackup::two_layer_fr4();
    let binding = Binding::standard(&s, Side::Top);
    let bound = binding.require(
        &s,
        &[
            RoleRequest::optional(Role::custom("Carbon")),
            RoleRequest::required(Role::custom("Carbon")),
        ],
        &Path::root(),
    );
    assert!(bound.dropped.is_empty());
    assert_eq!(bound.diagnostics.len(), 1);
    assert!(bound.diagnostics[0].is_error());
}

#[test]
fn explicit_bindings_are_checked_against_the_stackup() {
    let s = Stackup::four_layer_fr4();
    let mut b = Binding::standard(&s, Side::Top);
    let e = b
        .bind(
            &s,
            Role::custom("rf"),
            vec![Target::Physical(99)],
            zap_base::diag::Span::DETACHED,
        )
        .unwrap_err();
    assert_eq!(e.code, codes::UNKNOWN_LAYER);
    let e = b
        .bind_named(&s, Role::Near, &["mask_top"], zap_base::diag::Span::DETACHED)
        .unwrap_err();
    assert_eq!(e.code, codes::WRONG_KIND);
    let e = b
        .bind_named(&s, Role::custom("rf"), &["L9"], zap_base::diag::Span::DETACHED)
        .unwrap_err();
    assert_eq!(e.code, codes::UNKNOWN_LAYER);
    // Nothing of the failed bindings stuck.
    assert_eq!(b, Binding::standard(&s, Side::Top));
    b.bind_named(&s, Role::Near, &["L2"], zap_base::diag::Span::DETACHED)
        .unwrap();
    assert_eq!(physical(&s, &b, Role::Near), "L2");
}

#[test]
fn require_does_not_depend_on_request_order() {
    let s = Stackup::two_layer_fr4();
    let b = Binding::standard(&s, Side::Bottom);
    let requests = vec![
        RoleRequest::required(Role::Near),
        RoleRequest::optional(Role::Inner(1)),
        RoleRequest::required(Role::custom("antenna")),
        RoleRequest::required(Role::Far),
    ];
    let mut reversed = requests.clone();
    reversed.reverse();
    let path = Path::parse("u1").unwrap();
    assert_eq!(b.require(&s, &requests, &path), b.require(&s, &reversed, &path));
}

#[test]
fn the_reason_for_a_missing_inner_layer_names_it() {
    let s = Stackup::two_layer_fr4();
    let bound = Binding::standard(&s, Side::Top).require(
        &s,
        &[RoleRequest::required(Role::Inner(3))],
        &Path::parse("u1").unwrap(),
    );
    let hints = format!("{:?}", bound.diagnostics);
    assert!(hints.contains("`Inner(3)` does not exist"), "{hints}");
    assert!(!hints.contains("<= 0"), "{hints}");
}
