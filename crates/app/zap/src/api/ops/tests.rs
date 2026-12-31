use super::*;

#[test]
fn decimals_are_exact() {
    assert_eq!(fixed("12.5", 6), Some(12_500_000));
    assert_eq!(fixed("-0.001mm", 6), Some(-1_000));
    assert_eq!(fixed("90deg", 6), Some(90_000_000));
    assert_eq!(fixed("3", 6), Some(3_000_000));
    assert_eq!(fixed(".5", 6), Some(500_000));
    assert_eq!(fixed("1.0000001", 6), None);
    assert_eq!(fixed("1e3", 6), None);
    assert_eq!(fixed("", 6), None);
}

#[test]
fn instance_paths_get_the_root_component() {
    assert_eq!(instance_path("r_top", "Main").to_string(), "Main.r_top");
    assert_eq!(instance_path("bar.r[2]", "Main").to_string(), "Main.bar.r[2]");
    assert_eq!(instance_path("LedBar.r", "Main").to_string(), "LedBar.r");
}

#[test]
fn agent_ops_read_from_json() {
    let op: AgentOp = serde_json::from_str(
        r#"{"op":"place","instance":"r1","x_mm":"1.5","y_mm":"-2","rotation_deg":"90","bottom":true}"#,
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        op.to_operation("Main").unwrap_or_else(|e| unreachable!("{e:?}")),
        Operation::SetPlacement {
            instance: ObjectPath::parse("Main.r1"),
            x_nm: 1_500_000,
            y_nm: -2_000_000,
            rot_udeg: 90_000_000,
            side: Side::Bottom,
            locked: false,
        }
    );
    let bad = AgentOp::Place {
        instance: "r1".to_owned(),
        x_mm: "one".to_owned(),
        y_mm: "0".to_owned(),
        rotation_deg: None,
        bottom: false,
        locked: false,
    };
    assert_eq!(
        bad.to_operation("Main").map_err(|f| f.code),
        Err("api.bad_request".to_owned())
    );
}

/// `add_import` goes to the root file, or with `in_component` to the file of that component.
#[test]
fn add_import_targets_a_given_component() {
    let read = |json: &str| -> Operation {
        let op: AgentOp = serde_json::from_str(json).unwrap_or_else(|e| unreachable!("{e}"));
        op.to_operation("Main").unwrap_or_else(|e| unreachable!("{e:?}"))
    };
    assert_eq!(
        read(r#"{"op":"add_import","path":"std::units::*"}"#),
        Operation::AddImport {
            path: "std::units::*".to_owned(),
            in_component: None,
        }
    );
    assert_eq!(
        read(r#"{"op":"add_import","path":"std::net::Net","in_component":"LedBar"}"#),
        Operation::AddImport {
            path: "std::net::Net".to_owned(),
            in_component: Some("LedBar".to_owned()),
        }
    );
}

#[test]
fn schematic_agent_ops_read_from_json() {
    let op: AgentOp = serde_json::from_str(
        r#"{"op":"wire","a":"r1.b","b":"c1.a","via_mm":[["30","27.5"]],"in_component":"Main"}"#,
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        op.to_operation("Main").unwrap_or_else(|e| unreachable!("{e:?}")),
        Operation::SetWire {
            in_component: Some("Main".to_owned()),
            a: "r1.b".to_owned(),
            b: "c1.a".to_owned(),
            via_nm: vec![(30_000_000, 27_500_000)],
        }
    );
    let op: AgentOp = serde_json::from_str(r#"{"op":"label","target":"vout","style":"output"}"#)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(op.subjects(), vec!["vout".to_owned()]);
    let bad = AgentOp::Wire {
        a: "r1.b".to_owned(),
        b: "c1.a".to_owned(),
        via_mm: vec![["x".to_owned(), "0".to_owned()]],
        in_component: None,
    };
    assert!(bad.to_operation("Main").is_err());
}
