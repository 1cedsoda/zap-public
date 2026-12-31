//! Fragments, the statement builder shared by fragments and designs, and the contract of code components.

use std::collections::BTreeMap;

use zap_base::units::Dim;
use zap_model::{Key, PortType};

use crate::sdk::{PathArg, Pref, Q, Rel, Req, SdkError};

/// How many instances one instantiation creates.
#[derive(Clone, Debug)]
pub(crate) enum Shape {
    One,
    Array(u32),
    Keyed(Vec<Key>),
}

/// One statement of a fragment, with paths relative to the body it is part of.
#[derive(Debug)]
pub(crate) enum Item {
    Inst {
        path: PathArg,
        def: String,
        shape: Shape,
    },
    Net {
        path: PathArg,
        ty: PortType,
    },
    Param {
        instance: PathArg,
        name: String,
        req: Req,
    },
    Must {
        path: PathArg,
        req: Req,
    },
    Prefer {
        path: PathArg,
        pref: Pref,
    },
    Connect(PathArg, PathArg),
    Nc(PathArg),
    Relate(Rel),
    Place {
        path: PathArg,
        def: String,
        params: ParamValues,
        fragment: Fragment,
    },
}

/// A piece of design as a value: instances, nets, requirements, connections and relations with paths
/// relative to the body it becomes part of (`docs/03-language.typ`, "Fragments are values"). It is what a
/// component body and a code component produce; building one does nothing until the design is written
/// out as Zap and compiled.
///
/// Misuse found while building (a code component that failed) is kept as the fragment's error and ends
/// the build of any design it becomes part of.
#[derive(Debug, Default)]
pub struct Fragment {
    pub(crate) items: Vec<Item>,
    pub(crate) error: Option<Box<SdkError>>,
}

impl Fragment {
    pub fn new() -> Fragment {
        Fragment::default()
    }
    /// The number of statements.
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// The first error met while building, if any.
    pub fn error(&self) -> Option<&SdkError> {
        self.error.as_deref()
    }

    pub(crate) fn push(&mut self, item: Item) {
        self.items.push(item);
    }
    /// Keeps the first error.
    pub(crate) fn fail(&mut self, error: SdkError) {
        if self.error.is_none() {
            self.error = Some(Box::new(error));
        }
    }
    /// Takes over the error of a fragment that becomes part of this one.
    pub(crate) fn absorb(&mut self, other: &mut Fragment) {
        if let Some(error) = other.error.take() {
            self.fail(*error);
        }
    }
}

/// The statements of a body, shared by [`Fragment`] and [`crate::sdk::DesignBuilder`]. Every method takes and
/// returns the builder, so statements chain; [`Statements::each`] repeats statements over a collection.
/// Paths are relative to the body. Nothing is checked until the design is built.
pub trait Statements: Sized {
    /// The fragment the statements go into.
    fn fragment_mut(&mut self) -> &mut Fragment;

    /// `let r1 = Resistor()`: an instance of `def`, named by a plain name.
    fn inst(mut self, path: impl Into<PathArg>, def: impl Into<String>) -> Self {
        self.fragment_mut().push(Item::Inst {
            path: path.into(),
            def: def.into(),
            shape: Shape::One,
        });
        self
    }
    /// Instances `led[0]` to `led[n-1]`.
    fn array(mut self, path: impl Into<PathArg>, def: impl Into<String>, len: u32) -> Self {
        self.fragment_mut().push(Item::Inst {
            path: path.into(),
            def: def.into(),
            shape: Shape::Array(len),
        });
        self
    }
    /// `let ch: {K: Channel} = Channel()`: one instance per key, in key order.
    fn keyed(
        mut self,
        path: impl Into<PathArg>,
        def: impl Into<String>,
        keys: impl IntoIterator<Item = Key>,
    ) -> Self {
        let mut keys: Vec<Key> = keys.into_iter().collect();
        keys.sort();
        keys.dedup();
        self.fragment_mut().push(Item::Inst {
            path: path.into(),
            def: def.into(),
            shape: Shape::Keyed(keys),
        });
        self
    }
    /// `net vref`.
    fn net(self, path: impl Into<PathArg>) -> Self {
        self.declare(path, PortType::Net)
    }
    /// A net (`net x`), a collection of nets (`net x: [Net; 4]`) or an interface value (`let rail = Power
    /// {}`).
    fn declare(mut self, path: impl Into<PathArg>, ty: PortType) -> Self {
        self.fragment_mut().push(Item::Net {
            path: path.into(),
            ty,
        });
        self
    }
    /// A parameter value of an instance: an argument (`Resistor(value: 10kOhm +- 1%)`) when the instance
    /// is created in the same body, else a statement `r.value = …` that narrows it.
    fn param(mut self, instance: impl Into<PathArg>, name: impl Into<String>, value: impl Into<Req>) -> Self {
        self.fragment_mut().push(Item::Param {
            instance: instance.into(),
            name: name.into(),
            req: value.into(),
        });
        self
    }
    /// A *must* statement `path = value`: narrows the field by intersection.
    fn must(mut self, path: impl Into<PathArg>, req: impl Into<Req>) -> Self {
        self.fragment_mut().push(Item::Must {
            path: path.into(),
            req: req.into(),
        });
        self
    }
    /// A *prefer* statement. The innermost scope that prefers wins.
    fn prefer(mut self, path: impl Into<PathArg>, pref: Pref) -> Self {
        self.fragment_mut().push(Item::Prefer {
            path: path.into(),
            pref,
        });
        self
    }
    /// `connect a, b`.
    fn connect(mut self, a: impl Into<PathArg>, b: impl Into<PathArg>) -> Self {
        self.fragment_mut().push(Item::Connect(a.into(), b.into()));
        self
    }
    /// `x: nc` in the port block of the instance, or `port x: Net = nc`: deliberately unconnected.
    fn nc(mut self, path: impl Into<PathArg>) -> Self {
        self.fragment_mut().push(Item::Nc(path.into()));
        self
    }
    /// A relation between fields, solved in both directions by the compiler's resolver.
    fn relate(mut self, rel: Rel) -> Self {
        self.fragment_mut().push(Item::Relate(rel));
        self
    }
    /// Instantiates the code component `def` at `path`: `component` builds a fragment from `params`, which
    /// becomes part of the body of that instance (a component of its own in the generated source, since
    /// its body depends on the parameters). The component runs here, once; it sees nothing but its
    /// parameters ([`run`]).
    fn place<P: Params>(
        mut self,
        path: impl Into<PathArg>,
        def: impl Into<String>,
        component: ComponentFn<P>,
        params: &P,
    ) -> Self {
        let target = self.fragment_mut();
        match run(component, params) {
            Ok((values, mut fragment)) => {
                target.absorb(&mut fragment);
                target.push(Item::Place {
                    path: path.into(),
                    def: def.into(),
                    params: values,
                    fragment,
                });
            }
            Err(error) => target.fail(error),
        }
        self
    }
    /// Applies `step` for every item: `.each(keys, |f, k| f.must(..))`.
    fn each<I: IntoIterator>(self, items: I, step: impl FnMut(Self, I::Item) -> Self) -> Self {
        items.into_iter().fold(self, step)
    }
}

impl Statements for Fragment {
    fn fragment_mut(&mut self) -> &mut Fragment {
        self
    }
}

/// Parameter values by name, as the Zap values they are written as: what crosses the boundary of a code
/// component.
pub type ParamValues = BTreeMap<String, Q>;

/// The parameters of a code component as a typed struct (later derived from the Zap declaration). They
/// travel as plain values ([`ParamValues`]), so a component sees exactly what its declaration lets in and
/// its result can be cached by them.
pub trait Params: Sized {
    fn to_values(&self) -> ParamValues;
    fn from_values(values: &ParamValues) -> Result<Self, SdkError>;
}

impl Params for () {
    fn to_values(&self) -> ParamValues {
        ParamValues::new()
    }
    fn from_values(_: &ParamValues) -> Result<(), SdkError> {
        Ok(())
    }
}

/// A code component: a pure function from typed parameters to a fragment (`docs/03-language.typ`,
/// "Every component is a pure function").
pub type ComponentFn<P> = fn(P) -> Result<Fragment, SdkError>;

/// Runs a code component the way the host will: the parameters go through their plain form and back, so
/// the component receives nothing its declaration does not carry. Returns the values (the cache key) and
/// the fragment.
pub fn run<P: Params>(component: ComponentFn<P>, params: &P) -> Result<(ParamValues, Fragment), SdkError> {
    let values = params.to_values();
    let typed = P::from_values(&values)?;
    let fragment = component(typed)?;
    Ok((values, fragment))
}

/// The value of parameter `name`.
pub fn param_value<'a>(values: &'a ParamValues, name: &str) -> Result<&'a Q, SdkError> {
    values
        .get(name)
        .ok_or_else(|| SdkError::missing_param(name.to_owned()))
}

/// Parameter `name` as a quantity (or range) of dimension `dim`.
pub fn param_q(values: &ParamValues, name: &str, dim: Dim) -> Result<Q, SdkError> {
    let value = param_value(values, name)?;
    if value.dim() == Some(dim) {
        Ok(value.clone())
    } else {
        let shown = value.text().map(str::to_owned).unwrap_or_default();
        Err(SdkError::wrong_param(name.to_owned(), shown))
    }
}

/// Parameter `name` as an integer.
pub fn param_int(values: &ParamValues, name: &str) -> Result<i64, SdkError> {
    let value = param_value(values, name)?;
    let text = value.text()?;
    match (value.dim(), text.parse::<i64>()) {
        (Some(dim), Ok(n)) if dim == Dim::NONE => Ok(n),
        _ => Err(SdkError::wrong_param(name.to_owned(), text.to_owned())),
    }
}
