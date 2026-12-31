//! Types (spec section 4.3).

use std::fmt::Write as _;
use std::sync::Arc;

use super::program::{DefId, Program};

/// A dimension: whole exponents over the declared base dimensions, sorted, without zeros. Empty is `Ratio`.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dim(Arc<[(DefId, i32)]>);

impl Dim {
    pub fn ratio() -> Dim {
        Dim::default()
    }

    pub fn base(def: DefId) -> Dim {
        Dim(Arc::from([(def, 1)]))
    }

    pub fn is_ratio(&self) -> bool {
        self.0.is_empty()
    }

    /// The exponents by base dimension.
    pub fn exponents(&self) -> &[(DefId, i32)] {
        &self.0
    }

    /// `self * other^sign`.
    pub fn times(&self, other: &Dim, sign: i32) -> Dim {
        let mut sum: std::collections::BTreeMap<DefId, i32> = self.0.iter().copied().collect();
        for (def, exponent) in other.0.iter() {
            let slot = sum.entry(*def).or_default();
            *slot = slot.saturating_add(exponent.saturating_mul(sign));
        }
        Dim(sum.into_iter().filter(|(_, e)| *e != 0).collect())
    }

    pub fn pow(&self, exponent: i32) -> Dim {
        Dim(self
            .0
            .iter()
            .map(|(d, e)| (*d, e.saturating_mul(exponent)))
            .filter(|(_, e)| *e != 0)
            .collect())
    }
}

/// The key type of a keyed collection.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    Of(Arc<Ty>),
    /// `{["in", "out"]: T}`.
    Names(Arc<[String]>),
}

/// What a module value must have, `module(ports: [a: Net], kind: symbol)`; all empty accepts any module.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Signature {
    pub kind: Option<String>,
    pub ports: Vec<(String, Option<Ty>)>,
    pub params: Vec<(String, Option<Ty>)>,
    pub outs: Vec<(String, Option<Ty>)>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ty {
    /// The type of an expression with an error; it fits everywhere, so one mistake gives one finding.
    Error,
    /// `Any` of std's signatures, and what only elaboration knows (a member of any instance).
    Any,
    Bool,
    Int,
    String,
    Date,
    /// A set of values of one dimension with an optional nominal.
    Quantity(Dim),
    Choice(Arc<Ty>),
    Option(Arc<Ty>),
    List(Arc<Ty>),
    Map(Key, Arc<Ty>),
    Tuple(Arc<[Ty]>),
    Fn(Arc<[Ty]>, Arc<Ty>),
    Set(Arc<Ty>),
    Struct(DefId, Arc<[Ty]>),
    Enum(DefId, Arc<[Ty]>),
    /// A value of an interface.
    Interface(DefId),
    /// A net, port or pin of a connection kind.
    Net(DefId),
    /// An instance of a module.
    Instance(DefId),
    /// A module that is not instantiated.
    Module(DefId),
    /// A module by what it must have.
    AnyModule(Arc<Signature>),
    Context,
    /// The name of a type as a value: an argument for `Interface<I>`.
    TypeName(Arc<Ty>),
    /// A type parameter of the signature at hand.
    Param(Arc<str>),
    /// `Fields<x>`: named arguments that are the fields of the connection kind of the parameter `x`.
    FieldsOf(Arc<str>),
    Prefer(Arc<Ty>),
    /// The shape of a wish: `linear`, `exp(k)`, ..
    Shape,
    Curve,
    Region,
    Solid,
    Pattern,
    Fragment,
    /// A sketch and its entities.
    Sketch(Arc<[(String, Ty)]>),
    /// A string whose `{name}` stay placeholders.
    Template,
    Meaning,

    // Subject types: they accept paths of the design.
    AnyInstance,
    Conn,
    Pin,
    Subject,
    Anchor,
    Directed,
    Placeable,
    FieldRef,
}

impl Ty {
    pub fn ratio() -> Ty {
        Ty::Quantity(Dim::ratio())
    }

    pub fn list(of: Ty) -> Ty {
        Ty::List(Arc::new(of))
    }

    pub fn set(of: Ty) -> Ty {
        Ty::Set(Arc::new(of))
    }

    pub fn option(of: Ty) -> Ty {
        Ty::Option(Arc::new(of))
    }

    /// Nothing can be said about a value of this type.
    pub fn is_open(&self) -> bool {
        matches!(self, Ty::Error | Ty::Any | Ty::Param(_))
    }

    /// The subject types of spec 4.3: an argument for one may go through the `let`s of a child.
    pub fn is_subject(&self) -> bool {
        match self {
            Ty::AnyInstance
            | Ty::Conn
            | Ty::Pin
            | Ty::Subject
            | Ty::Anchor
            | Ty::Directed
            | Ty::Placeable => true,
            Ty::Option(t) | Ty::List(t) | Ty::Set(t) => t.is_subject(),
            _ => false,
        }
    }

    /// The element of a collection.
    pub fn element(&self) -> Option<&Ty> {
        match self {
            Ty::List(t) | Ty::Set(t) | Ty::Map(_, t) => Some(t),
            _ => None,
        }
    }

    /// The same collection with other elements.
    pub fn with_element(&self, element: Ty) -> Ty {
        match self {
            Ty::Map(key, _) => Ty::Map(key.clone(), Arc::new(element)),
            Ty::Set(_) => Ty::set(element),
            _ => Ty::list(element),
        }
    }

    /// The type below `Option`, `Choice` and `Prefer`, which a plain value converts to.
    pub fn plain(&self) -> &Ty {
        match self {
            Ty::Option(t) | Ty::Choice(t) => t.plain(),
            t => t,
        }
    }

    pub fn show(&self, program: &Program) -> String {
        let name = |def: &DefId| program.def(*def).name.clone();
        let args = |def: &DefId, args: &[Ty]| {
            let args: Vec<String> = args.iter().map(|a| a.show(program)).collect();
            if args.is_empty() {
                name(def)
            } else {
                format!("{}<{}>", name(def), args.join(", "))
            }
        };
        match self {
            Ty::Error => "?".to_owned(),
            Ty::Any => "Any".to_owned(),
            Ty::Bool => "Bool".to_owned(),
            Ty::Int => "Int".to_owned(),
            Ty::String => "String".to_owned(),
            Ty::Date => "Date".to_owned(),
            Ty::Quantity(dim) => show_dim(dim, program),
            Ty::Choice(t) => format!("Choice<{}>", t.show(program)),
            Ty::Option(t) => format!("Option<{}>", t.show(program)),
            Ty::List(t) => format!("[{}]", t.show(program)),
            Ty::Set(t) => format!("Set<{}>", t.show(program)),
            Ty::Map(Key::Of(k), t) => format!("{{{}: {}}}", k.show(program), t.show(program)),
            Ty::Map(Key::Names(names), t) => {
                let names: Vec<String> = names.iter().map(|n| format!("{n:?}")).collect();
                format!("{{[{}]: {}}}", names.join(", "), t.show(program))
            }
            Ty::Tuple(items) => {
                let items: Vec<String> = items.iter().map(|t| t.show(program)).collect();
                format!("({})", items.join(", "))
            }
            Ty::Fn(params, result) => {
                let params: Vec<String> = params.iter().map(|t| t.show(program)).collect();
                format!("({}) -> {}", params.join(", "), result.show(program))
            }
            Ty::Struct(def, a) | Ty::Enum(def, a) => args(def, a),
            Ty::Interface(def) | Ty::Net(def) => name(def),
            Ty::Instance(def) => format!("an instance of {}", name(def)),
            Ty::Module(def) => format!("the module {}", name(def)),
            Ty::AnyModule(_) => "module".to_owned(),
            Ty::Context => "context".to_owned(),
            Ty::TypeName(t) => format!("the type {}", t.show(program)),
            Ty::Param(name) => name.to_string(),
            Ty::FieldsOf(name) => format!("Fields<{name}>"),
            Ty::Prefer(t) => format!("Prefer<{}>", t.show(program)),
            Ty::Shape => "a shape".to_owned(),
            Ty::Curve => "Curve".to_owned(),
            Ty::Region => "Region".to_owned(),
            Ty::Solid => "Solid".to_owned(),
            Ty::Pattern => "Pattern".to_owned(),
            Ty::Fragment => "Fragment".to_owned(),
            Ty::Sketch(_) => "Sketch".to_owned(),
            Ty::Template => "Template".to_owned(),
            Ty::Meaning => "Meaning".to_owned(),
            Ty::AnyInstance => "Instance".to_owned(),
            Ty::Conn => "Conn".to_owned(),
            Ty::Pin => "Pin".to_owned(),
            Ty::Subject => "Subject".to_owned(),
            Ty::Anchor => "Anchor".to_owned(),
            Ty::Directed => "Directed".to_owned(),
            Ty::Placeable => "Placeable".to_owned(),
            Ty::FieldRef => "FieldRef".to_owned(),
        }
    }
}

/// The first declared name of the dimension, else its exponents.
fn show_dim(dim: &Dim, program: &Program) -> String {
    if dim.is_ratio() {
        return "Ratio".to_owned();
    }
    if let Some(name) = program.dim_name(dim) {
        return name;
    }
    let mut out = String::new();
    for (def, exponent) in dim.exponents() {
        if !out.is_empty() {
            out.push_str(" * ");
        }
        out.push_str(&program.def(*def).name);
        if *exponent != 1 {
            let _ = write!(out, "^{exponent}");
        }
    }
    out
}
