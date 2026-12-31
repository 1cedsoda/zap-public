use std::collections::BTreeMap;

use crate::field::ValueSet;
use zap_base::diag::Span;

use crate::{Key, ModelError};

/// What a port, a net declaration or an interface member is: one net, an interface (a struct of nets and
/// fields), or a positional or keyed collection of either.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortType {
    Net,
    Interface(String),
    Array {
        elem: Box<PortType>,
        len: u32,
    },
    /// Keys are kept sorted and unique, so iteration is in key order.
    Keyed {
        elem: Box<PortType>,
        keys: Vec<Key>,
    },
}

impl PortType {
    pub fn interface(name: impl Into<String>) -> PortType {
        PortType::Interface(name.into())
    }
    pub fn array(elem: PortType, len: u32) -> PortType {
        PortType::Array {
            elem: Box::new(elem),
            len,
        }
    }
    pub fn keyed(elem: PortType, keys: impl IntoIterator<Item = Key>) -> PortType {
        let mut keys: Vec<Key> = keys.into_iter().collect();
        keys.sort();
        keys.dedup();
        PortType::Keyed {
            elem: Box::new(elem),
            keys,
        }
    }
    pub fn is_collection(&self) -> bool {
        matches!(self, PortType::Array { .. } | PortType::Keyed { .. })
    }
}

/// A field declaration: its kind (`top`, e.g. any voltage) and an optional default that narrows it with
/// origin `default` at `span`, the declaration that states it (detached for generated declarations).
#[derive(Clone, Debug)]
pub struct FieldDecl {
    pub top: ValueSet,
    pub default: Option<ValueSet>,
    pub span: Span,
}

impl FieldDecl {
    pub fn new(top: ValueSet) -> FieldDecl {
        FieldDecl {
            top,
            default: None,
            span: Span::DETACHED,
        }
    }
    pub fn with_default(mut self, default: ValueSet) -> FieldDecl {
        self.default = Some(default);
        self
    }
    /// Where the declaration (and so its default) is written.
    pub fn at(mut self, span: Span) -> FieldDecl {
        self.span = span;
        self
    }
}

/// `interface Power { port vcc: Net, port gnd: Net }`. Members and fields share one namespace;
/// [`Design::define_interface`](crate::Design::define_interface) checks that, so a map edited after the
/// builder calls is still checked when the definition is added.
#[derive(Clone, Debug)]
pub struct InterfaceDef {
    pub name: String,
    pub members: BTreeMap<String, PortType>,
    pub fields: BTreeMap<String, FieldDecl>,
}

impl InterfaceDef {
    pub fn new(name: impl Into<String>) -> InterfaceDef {
        InterfaceDef {
            name: name.into(),
            members: BTreeMap::new(),
            fields: BTreeMap::new(),
        }
    }
    pub fn net(self, name: impl Into<String>) -> InterfaceDef {
        self.member(name, PortType::Net)
    }
    pub fn member(mut self, name: impl Into<String>, ty: PortType) -> InterfaceDef {
        self.members.insert(name.into(), ty);
        self
    }
    pub fn field(mut self, name: impl Into<String>, decl: FieldDecl) -> InterfaceDef {
        self.fields.insert(name.into(), decl);
        self
    }

    pub(crate) fn check(&self) -> Result<(), ModelError> {
        check_disjoint(&self.name, self.members.keys().chain(self.fields.keys()))
    }
}

/// A component definition after elaboration of its signature. A *part* is a leaf with physical pins (a
/// resistor, a chip); its ports are pins. Any other component is a hierarchical block whose ports are named
/// nets inside it.
#[derive(Clone, Debug)]
pub struct ComponentDef {
    pub name: String,
    pub part: bool,
    pub params: BTreeMap<String, FieldDecl>,
    pub ports: BTreeMap<String, PortType>,
    pub fields: BTreeMap<String, FieldDecl>,
}

impl ComponentDef {
    pub fn new(name: impl Into<String>) -> ComponentDef {
        ComponentDef {
            name: name.into(),
            part: false,
            params: BTreeMap::new(),
            ports: BTreeMap::new(),
            fields: BTreeMap::new(),
        }
    }
    /// A leaf with physical pins.
    pub fn part(mut self) -> ComponentDef {
        self.part = true;
        self
    }
    pub fn param(mut self, name: impl Into<String>, decl: FieldDecl) -> ComponentDef {
        self.params.insert(name.into(), decl);
        self
    }
    pub fn port(mut self, name: impl Into<String>, ty: PortType) -> ComponentDef {
        self.ports.insert(name.into(), ty);
        self
    }
    pub fn field(mut self, name: impl Into<String>, decl: FieldDecl) -> ComponentDef {
        self.fields.insert(name.into(), decl);
        self
    }

    pub(crate) fn check(&self) -> Result<(), ModelError> {
        check_disjoint(
            &self.name,
            self.params
                .keys()
                .chain(self.ports.keys())
                .chain(self.fields.keys()),
        )
    }
}

/// The maps are unique on their own; this catches a name used in two of them.
fn check_disjoint<'a>(owner: &str, names: impl Iterator<Item = &'a String>) -> Result<(), ModelError> {
    let mut seen = std::collections::BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(ModelError::duplicate_member(owner.to_owned(), name.clone()));
        }
    }
    Ok(())
}
