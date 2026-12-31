//! Definitions: interfaces and components (signature and body), written as Zap declarations.

use zap_model::{Key, PortType};

use crate::sdk::{Fragment, Kind, Rel, SdkError, Statements};

/// One net.
pub fn net() -> PortType {
    PortType::Net
}
/// An interface by name (`Power`).
pub fn iface(name: impl Into<String>) -> PortType {
    PortType::interface(name)
}
/// `[elem; len]`.
pub fn array(elem: PortType, len: u32) -> PortType {
    PortType::array(elem, len)
}
/// `{K: elem}` with the given keys: enum-variant keys ([`crate::sdk::atom`]) or names ([`crate::sdk::key`]).
pub fn keyed(elem: PortType, keys: impl IntoIterator<Item = Key>) -> PortType {
    PortType::keyed(elem, keys)
}

/// `interface Power { net vcc; net gnd; field voltage: Voltage }`.
#[derive(Clone, Debug)]
pub struct InterfaceBuilder {
    pub(crate) name: String,
    pub(crate) members: Vec<(String, PortType)>,
    pub(crate) fields: Vec<(String, Kind)>,
}

/// Starts an interface definition.
pub fn interface(name: impl Into<String>) -> InterfaceBuilder {
    InterfaceBuilder {
        name: name.into(),
        members: Vec::new(),
        fields: Vec::new(),
    }
}

impl InterfaceBuilder {
    pub fn net(self, name: impl Into<String>) -> InterfaceBuilder {
        self.member(name, PortType::Net)
    }
    /// A member net, collection of nets or nested interface value.
    pub fn member(mut self, name: impl Into<String>, ty: PortType) -> InterfaceBuilder {
        self.members.push((name.into(), ty));
        self
    }
    pub fn field(mut self, name: impl Into<String>, kind: Kind) -> InterfaceBuilder {
        self.fields.push((name.into(), kind));
        self
    }
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// What a definition is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// `component`: a physical part, whose ports are its pins. It holds no instances.
    Part,
    /// `module`.
    Block,
}

/// A component: its signature (parameters, ports, fields) and its body, a [`Fragment`] that every instance
/// has. A *part* is a leaf with pins, a *block* is hierarchical.
#[derive(Debug)]
pub struct ComponentBuilder {
    pub(crate) role: Role,
    pub(crate) name: String,
    pub(crate) params: Vec<(String, Kind)>,
    pub(crate) ports: Vec<(String, PortType)>,
    pub(crate) fields: Vec<(String, Kind)>,
    pub(crate) body: Fragment,
}

fn component(role: Role, name: String) -> ComponentBuilder {
    ComponentBuilder {
        role,
        name,
        params: Vec::new(),
        ports: Vec::new(),
        fields: Vec::new(),
        body: Fragment::new(),
    }
}

/// Starts a part (a leaf with pins).
pub fn part(name: impl Into<String>) -> ComponentBuilder {
    component(Role::Part, name.into())
}

/// Starts a hierarchical block.
pub fn block(name: impl Into<String>) -> ComponentBuilder {
    component(Role::Block, name.into())
}

impl ComponentBuilder {
    /// An input field an instantiation sets (`Resistor(value: 10kOhm)`).
    pub fn param(mut self, name: impl Into<String>, kind: Kind) -> ComponentBuilder {
        self.params.push((name.into(), kind));
        self
    }
    /// A field that who uses the component reads (`out`). One with a default is a parameter: only a parameter has one, and
    /// an argument replaces it.
    pub fn field(mut self, name: impl Into<String>, kind: Kind) -> ComponentBuilder {
        self.fields.push((name.into(), kind));
        self
    }
    /// A port of type [`net`]: a pin of a part, a named net of a block.
    pub fn pin(self, name: impl Into<String>) -> ComponentBuilder {
        self.port(name, PortType::Net)
    }
    pub fn port(mut self, name: impl Into<String>, ty: PortType) -> ComponentBuilder {
        self.ports.push((name.into(), ty));
        self
    }
    /// Appends `fragment` to the body.
    pub fn body(mut self, mut fragment: Fragment) -> ComponentBuilder {
        self.body.absorb(&mut fragment);
        self.body.items.append(&mut fragment.items);
        self
    }
    /// Appends a relation to the body; paths are relative to the instance.
    pub fn relate(mut self, rel: Rel) -> ComponentBuilder {
        self.body = self.body.relate(rel);
        self
    }
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The first error met while building the body, taken out.
    pub(crate) fn take_error(&mut self) -> Option<SdkError> {
        self.body.error.take().map(|e| *e)
    }
}
