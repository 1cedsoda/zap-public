// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Objects made by code mode have no statement of their own: a value on one is written as an `override`, and what an
//! `override` cannot say is refused with `ops.read_only`.

use zap_base::world::VPath;
use zap_protocol::op::{ObjectPath, Operation};
use zap_session::ops::{Project, apply};

use crate::designs;

const MAIN: &str = "\
use std::electrical::Net

component R(value: Int) {
  port a: Net
}

module Main() {
  port vin: Net

  let r1 = R(value: 1) { a: vin }

  gen {
    for i in 0..2 {
      let g[i] = R(value: 1) { a: vin }
    }
  }
}
";

fn project() -> Project {
    designs::project(&[("main.zap", MAIN)])
}

fn set_value(path: &str) -> Operation {
    Operation::SetArgument {
        instance: ObjectPath::parse(path),
        param: "value".into(),
        value_text: "5".into(),
    }
}

#[test]
fn hand_written_instances_stay_writable() {
    let p = project();
    apply(&p, &set_value("Main.r1")).unwrap_or_else(|d| panic!("refused: {d:?}"));
}

#[test]
fn a_value_on_a_generated_instance_is_an_override() {
    let p = project();
    let edits = apply(&p, &set_value("Main.g[0]")).unwrap_or_else(|d| panic!("refused: {d:?}"));
    let after = p.with_edits(&edits).unwrap();
    let text = after.text(&VPath::new("main.zap").unwrap()).unwrap();
    let want = MAIN.replace(
        "    }\n  }\n}\n",
        "    }\n  }\n\n  override g[0] { value: 5 }\n}\n",
    );
    assert_eq!(text, want);
    let e = designs::elaborated(&after);
    let value = |path: &str| {
        let path = zap_model::Path::parse(path).unwrap();
        e.design.instance(&path).unwrap().params["value"].to_string()
    };
    assert_eq!((value("g[0]"), value("g[1]")), ("5".to_owned(), "1".to_owned()));
}

#[test]
fn removing_or_renaming_a_generated_instance_is_refused() {
    let p = project();
    let op = Operation::RemoveInstance {
        instance: ObjectPath::parse("Main.g[1]"),
    };
    let d = apply(&p, &op).expect_err("read-only");
    assert_eq!(d.code.as_str(), "ops.read_only");
    assert!(
        d.hints
            .iter()
            .any(|h| h.contains("override g[1] { fitted: false }")),
        "{:?}",
        d.hints
    );
    let rename = Operation::RenameDeclaration {
        path: ObjectPath::parse("Main.g[1]"),
        new_name: "h".into(),
    };
    apply(&p, &rename).expect_err("it has no name of its own");
}
