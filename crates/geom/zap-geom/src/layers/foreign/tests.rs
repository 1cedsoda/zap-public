use crate::layers::{Binding, BoardRole, Role, Side, SideKind, Stackup, foreign_name};

fn names(s: &Stackup, b: &Binding, role: Role) -> (Option<String>, Option<String>) {
    let target = &b.get(&role).expect("bound")[0];
    let n = foreign_name(s, target);
    (n.kicad, n.gerber)
}

#[test]
fn copper_and_side_layers() {
    let s = Stackup::four_layer_fr4();
    let top = Binding::standard(&s, Side::Top);
    let bottom = Binding::standard(&s, Side::Bottom);
    assert_eq!(
        names(&s, &top, Role::Near),
        (Some("F.Cu".into()), Some("Copper,L1,Top,Signal".into()))
    );
    assert_eq!(
        names(&s, &top, Role::Inner(1)),
        (Some("In1.Cu".into()), Some("Copper,L2,Inr,Plane".into()))
    );
    assert_eq!(
        names(&s, &bottom, Role::Near),
        (Some("B.Cu".into()), Some("Copper,L4,Bot,Signal".into()))
    );
    assert_eq!(
        names(&s, &bottom, SideKind::Mask.near()),
        (Some("B.Mask".into()), Some("Soldermask,Bot".into()))
    );
    assert_eq!(
        names(&s, &top, SideKind::Courtyard.near()),
        (Some("F.CrtYd".into()), Some("Other,CourtyardTop".into()))
    );
    assert_eq!(
        names(&s, &top, Role::Board(BoardRole::DrillPlated)),
        (None, Some("Plated,1,4,PTH,Drill".into()))
    );
    assert_eq!(
        names(&s, &top, Role::Board(BoardRole::Outline)).0,
        Some("Edge.Cuts".into())
    );
}

#[test]
fn table_covers_every_non_copper_standard_role() {
    for role in Role::standard() {
        let row = match role {
            Role::PerSide(kind, rel) => {
                crate::layers::table_row(crate::layers::TableRole::Side(kind, rel.on(Side::Top)))
            }
            Role::Board(board) => crate::layers::table_row(crate::layers::TableRole::Board(board)),
            _ => continue,
        };
        assert!(row.is_some(), "{role}");
    }
}
