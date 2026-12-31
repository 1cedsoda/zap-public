//! Building a design by hand (docs/02-core.typ, "Three ways of working"): the forms and tools of the
//! workspace ("Add Port", "Insert Part", "Add Check", the inspector's value fields, the schematic's connect
//! tool) as the operations they send. Nothing here writes text; `zap_session::ops` does, the same way it does for text
//! users' refactorings and for agents, so the three ways produce the same source.

use zap_protocol::op::{ObjectPath, Operation};

/// A part of the standard library the "Insert Part" palette offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogPart {
    /// The component (`Resistor`).
    pub component: &'static str,
    /// Its import (`std::passive::Resistor`).
    pub import: &'static str,
    /// The parameter its value field sets (`value`), if it has one.
    pub value: Option<&'static str>,
    /// The prefix of suggested instance names (`r` → `r1`).
    pub prefix: &'static str,
}

/// The parts offered by "Insert Part", in palette order.
/// Untranslated: names of the language, as the source will have them.
pub const CATALOG: &[CatalogPart] = &[
    CatalogPart {
        component: "Resistor",
        import: "std::passive::Resistor",
        value: Some("value"),
        prefix: "r",
    },
    CatalogPart {
        component: "Capacitor",
        import: "std::passive::Capacitor",
        value: Some("value"),
        prefix: "c",
    },
    CatalogPart {
        component: "Inductor",
        import: "std::passive::Inductor",
        value: Some("value"),
        prefix: "l",
    },
    CatalogPart {
        component: "Ferrite",
        import: "std::passive::Ferrite",
        value: None,
        prefix: "fb",
    },
    CatalogPart {
        component: "Diode",
        import: "std::passive::Diode",
        value: None,
        prefix: "d",
    },
];

pub fn catalog_part(component: &str) -> Option<&'static CatalogPart> {
    CATALOG.iter().find(|p| p.component == component)
}

/// The first free name `prefix1`, `prefix2`, … that `root_text` does not declare with `let`.
pub fn free_name(root_text: &str, prefix: &str) -> String {
    (1..)
        .map(|i| format!("{prefix}{i}"))
        .find(|name| {
            !root_text.lines().any(|l| {
                l.trim_start()
                    .strip_prefix("let ")
                    .and_then(|rest| rest.trim_start().strip_prefix(name.as_str()))
                    .is_some_and(|tail| !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
            })
        })
        .unwrap_or_else(|| prefix.to_owned())
}

/// The inspector's value field of an instance that has no such argument yet.
pub fn set_argument(root_component: &str, instance: &str, param: &str, value: &str) -> Operation {
    let mut segments = vec![root_component.to_owned()];
    segments.extend(ObjectPath::parse(instance).segments);
    Operation::SetArgument {
        instance: ObjectPath::new(segments),
        param: param.to_owned(),
        value_text: value.trim().to_owned(),
    }
}

/// The instance's component when its declaration is a call (`let r1 = Resistor(..)`).
pub fn called_component(declaration: &str) -> Option<&str> {
    let value = declaration.split_once('=')?.1.trim_start();
    let name = value.split('(').next()?.trim();
    let component =
        name.starts_with(|c: char| c.is_uppercase()) && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    component.then_some(name)
}
