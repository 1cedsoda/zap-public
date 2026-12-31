use crate::layers::{BoardRole, Rel, Role, Side, SideKind};

#[test]
fn copper_side_roles_normalize_to_near_and_far() {
    assert_eq!(SideKind::Copper.near(), Role::Near);
    assert_eq!(SideKind::Copper.far(), Role::Far);
    assert_eq!(
        Role::side(SideKind::Mask, Rel::Far),
        Role::PerSide(SideKind::Mask, Rel::Far)
    );
}

#[test]
fn display_and_parse_round_trip() {
    let mut roles = Role::standard();
    roles.push(Role::Inner(2));
    roles.push(Role::custom("Carbon"));
    for role in roles {
        let text = role.to_string();
        assert_eq!(Role::parse(&text), Some(role), "{text}");
    }
    assert_eq!(Role::parse("Copper.near"), Some(Role::Near));
    assert_eq!(
        Role::parse("Drill.plated"),
        Some(Role::Board(BoardRole::DrillPlated))
    );
    assert_eq!(Role::parse("Inner(0)"), None);
    assert_eq!(Role::parse("Inner(x)"), None);
    assert_eq!(Role::parse("Mask.left"), None);
    assert_eq!(Role::parse("not a role"), None);
}

#[test]
fn sides_compose() {
    assert_eq!(Side::Top.compose(Side::Bottom), Side::Bottom);
    assert_eq!(Side::Bottom.compose(Side::Bottom), Side::Top);
    assert_eq!(Side::Bottom.compose(Side::Top), Side::Bottom);
    assert_eq!(Rel::Far.on(Side::Bottom), Side::Top);
}

#[test]
fn custom_roles_must_not_shadow_standard_ones() {
    assert_eq!(Role::try_custom("rf"), Some(Role::custom("rf")));
    assert_eq!(Role::try_custom("antenna_2"), Some(Role::custom("antenna_2")));
    for bad in [
        "Near",
        "AllCopper",
        "Inner(2)",
        "Copper.near",
        "Mask.far",
        "a b",
        "",
        "2x",
    ] {
        assert_eq!(Role::try_custom(bad), None, "{bad}");
    }
    // What `try_custom` accepts prints and parses back as itself.
    let role = Role::try_custom("rf").unwrap();
    assert_eq!(Role::parse(&role.to_string()), Some(role));
}
