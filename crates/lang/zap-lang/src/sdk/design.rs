//! A built design written out as Zap and compiled by the query core ([`crate::query`]): the SDK spells statements, it never
//! applies them itself.

use std::collections::{BTreeMap, BTreeSet};

use crate::outcome::Elaborated;
use crate::project::{ProjectLinks, stdlib};
use crate::query::context;
use crate::query::outside::Outside;
use crate::{facts, incr};
use zap_base::diag::{Diagnostic, Diagnostics, FileId, Span};
use zap_base::num::Interval;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::footprint::Options;
use zap_model::field::{Field, ValueSet};
use zap_model::{Design, Key, Path, PortType, Segment};

use crate::sdk::def::Role;
use crate::sdk::fragment::{Item, Shape};
use crate::sdk::quantity::Misuse;
use crate::sdk::statement::string_literal;
use crate::sdk::{ComponentBuilder, Fragment, InterfaceBuilder, PathArg, Q, SdkError, Statements};

#[cfg(test)]
mod tests;

/// Code components placed inside code components nest; deeper than this a component almost certainly
/// places itself.
const MAX_NESTING: u32 = 64;

/// The path of the generated source in the compiler's world.
pub const DESIGN_FILE: &str = "design.zap";

/// A design in Rust: definitions, the top component and its body. Statements come from [`Statements`].
/// [`DesignBuilder::source`] writes it as one Zap module; [`DesignBuilder::resolve`] compiles that module
/// with the standard library, exactly as `zap check` would compile the same text.
#[derive(Debug)]
pub struct DesignBuilder {
    top: String,
    interfaces: Vec<InterfaceBuilder>,
    components: Vec<ComponentBuilder>,
    body: Fragment,
}

impl DesignBuilder {
    /// A design whose top component is the component `top` (define it with [`DesignBuilder::component`]).
    pub fn new(top: impl Into<String>) -> DesignBuilder {
        DesignBuilder {
            top: top.into(),
            interfaces: Vec::new(),
            components: Vec::new(),
            body: Fragment::new(),
        }
    }
    pub fn interface(mut self, def: InterfaceBuilder) -> DesignBuilder {
        self.interfaces.push(def);
        self
    }
    pub fn component(mut self, mut def: ComponentBuilder) -> DesignBuilder {
        if let Some(error) = def.take_error() {
            self.body.fail(error);
        }
        self.components.push(def);
        self
    }

    /// The design as one Zap module: the imports, then the enums for keyed collections, the interfaces,
    /// the components (the top one with the statements of this builder as the rest of its body) and the
    /// components of placed code components. Deterministic: the same builder gives the same text.
    pub fn source(&self) -> Result<String, SdkError> {
        if let Some(error) = self.body.error() {
            return Err(error.clone());
        }
        if !self.components.iter().any(|c| c.name == self.top) {
            return Err(SdkError::missing_top(self.top.clone()));
        }
        let mut writer = Writer::new(&self.components);
        let mut parts = Vec::new();
        for def in &self.interfaces {
            parts.push(writer.interface(def)?);
        }
        for def in &self.components {
            let extra = (def.name == self.top).then_some(&self.body);
            parts.push(writer.component(def, &def.name, extra, None, 0)?);
        }
        let mut out = String::from("use std::units::*\nuse std::electrical::Net\n");
        for (name, variants) in &writer.enums {
            out.push_str(&format!("\nenum {name} {{ {} }}\n", variants.join(", ")));
        }
        for part in parts.iter().chain(&writer.placed) {
            out.push('\n');
            out.push_str(part);
        }
        Ok(out)
    }

    /// Writes the design ([`DesignBuilder::source`]) and compiles it: names and types, elaboration, settling and checks.
    /// Mistakes in the design are diagnostics of the result; only misuse of the SDK is an error.
    pub fn resolve(self) -> Result<Resolved, SdkError> {
        let source = self.source()?;
        let mut builder = MemoryWorld::builder().file(DESIGN_FILE, source.clone());
        for (name, text) in stdlib::EMBEDDED {
            builder = builder.file(format!("std/{name}"), *text);
        }
        let world = builder.build().map_err(|e| SdkError::world(e.to_string()))?;
        let path = VPath::new(DESIGN_FILE).map_err(|_| SdkError::invalid_path(DESIGN_FILE.to_owned()))?;
        let file = world
            .resolve(&Root::Project, &path)
            .map_err(|e| SdkError::world(e.to_string()))?;
        let result = compile(&world, file, &self.top);
        Ok(Resolved {
            source,
            world,
            file,
            result,
        })
    }
}

/// The module `top` of `file` built as the root.
fn compile(world: &MemoryWorld, file: FileId, top: &str) -> Elaborated {
    let program = incr::check(world, file, &ProjectLinks::default());
    let mut diagnostics = Diagnostics::new();
    diagnostics.extend_iter(program.checked.diagnostics.iter().cloned());
    let outside = Outside {
        world: Some(world),
        ..Outside::default()
    };
    let checked = &program.checked.program;
    let root = context::modules(checked)
        .into_iter()
        .find(|def| checked.def(*def).name == top);
    let (design, found) = match root {
        Some(root) => incr::build_module(&program, root, outside),
        None => (None, Vec::new()),
    };
    let Some(design) = design else {
        diagnostics.extend_iter(found);
        return Elaborated {
            diagnostics,
            ..Elaborated::default()
        };
    };
    let lowered = facts::lower(&program.values(outside), &design, &Options::default(), None);
    // Its findings are those of the query core and its own.
    diagnostics.extend_iter(lowered.diagnostics);
    Elaborated {
        elaborated: true,
        design: lowered.design,
        nets: lowered.nets,
        netlist_text: lowered.netlist_text,
        meanings: lowered.meanings,
        pin_meanings: lowered.pin_meanings,
        declared_in: lowered.declared_in,
        diagnostics,
        ..Elaborated::default()
    }
}

impl Statements for DesignBuilder {
    fn fragment_mut(&mut self) -> &mut Fragment {
        &mut self.body
    }
}

/// A compiled design: the generated source, the compiler's result and its diagnostics.
#[derive(Debug)]
pub struct Resolved {
    source: String,
    world: MemoryWorld,
    file: FileId,
    result: crate::outcome::Elaborated,
}

impl Resolved {
    /// The Zap source the design was written as.
    pub fn source(&self) -> &str {
        &self.source
    }
    /// The compiler's full result.
    pub fn elaborated(&self) -> &crate::outcome::Elaborated {
        &self.result
    }
    pub fn design(&self) -> &Design {
        &self.result.design
    }
    /// Every diagnostic, in canonical order.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        self.result.diagnostics.as_slice()
    }
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.result.diagnostics.errors()
    }
    /// Elaborated, and no error: every field has a possible value, every check holds.
    pub fn is_consistent(&self) -> bool {
        self.result.elaborated && !self.result.diagnostics.has_errors()
    }
    /// The nets in the netlist reference format.
    pub fn netlist_text(&self) -> &str {
        &self.result.netlist_text
    }
    /// The narrowed field at `path`, with every bound and its origin.
    pub fn field(&self, path: impl Into<PathArg>) -> Option<&Field> {
        let path = path.into().path().ok()?;
        self.result.design.field(&path)
    }
    pub fn value(&self, path: impl Into<PathArg>) -> Option<&ValueSet> {
        self.field(path).map(Field::value)
    }
    /// The floats around the hull of a quantity field; its exact bounds are those of [`Resolved::value`].
    pub fn interval(&self, path: impl Into<PathArg>) -> Option<Interval> {
        Some(self.value(path)?.hull()?.enclosure())
    }
    /// The diagnostics rendered with the lines of the generated source they point at.
    pub fn render(&self) -> String {
        zap_base::diag::render_all(self.diagnostics(), &self.world)
    }
    /// The line of the generated source a span starts on, without its line break: which statement a
    /// diagnostic or a bound points at.
    pub fn line(&self, span: Span) -> Option<&str> {
        if span.file != self.file {
            return None;
        }
        let index = zap_base::diag::LineIndex::new(&self.source);
        index.line_text(index.line_of(span.start))
    }
}

/// Writes definitions and bodies as Zap, collecting the enums of keyed collections and the components of
/// placed code components on the way.
struct Writer<'a> {
    components: BTreeMap<&'a str, &'a ComponentBuilder>,
    enums: BTreeMap<String, Vec<String>>,
    placed: Vec<String>,
    names: BTreeSet<String>,
}

fn ident(name: &str) -> Result<&str, SdkError> {
    let mut chars = name.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if valid {
        Ok(name)
    } else {
        Err(SdkError::invalid_name(name.to_owned()))
    }
}

fn text(path: &PathArg) -> Result<String, SdkError> {
    Ok(path.path()?.to_string())
}

/// The single name of a path that must name something declared in this body.
fn plain_name(path: &PathArg) -> Result<String, SdkError> {
    match path.path()?.segments() {
        [Segment::Name(name)] => Ok(ident(name)?.to_owned()),
        _ => Err(SdkError::invalid_path(path.to_string())),
    }
}

fn misuse(m: Misuse) -> SdkError {
    m.error()
}

fn q_text(q: &Q) -> Result<String, SdkError> {
    Ok(q.text()?.to_owned())
}

/// What a component leaves open on purpose. The language says so in the port block of the instance, or at the port.
#[derive(Default)]
struct Open {
    /// Its own ports.
    ports: BTreeSet<String>,
    /// The pins of its instances, by the instance.
    pins: BTreeMap<String, Vec<Vec<Segment>>>,
}

impl Open {
    fn of(def: &ComponentBuilder, fragments: &[&Fragment]) -> Result<Open, SdkError> {
        let items = || fragments.iter().flat_map(|f| &f.items);
        let made: BTreeSet<String> = items()
            .filter_map(|item| match item {
                Item::Inst { path, .. } | Item::Place { path, .. } => plain_name(path).ok(),
                _ => None,
            })
            .collect();
        let mut out = Open::default();
        for item in items() {
            let Item::Nc(at) = item else { continue };
            let path = at.path()?;
            match path.segments() {
                [Segment::Name(port)] if def.ports.iter().any(|(name, _)| **name == **port) => {
                    out.ports.insert(port.to_string());
                }
                [Segment::Name(instance), pin @ ..]
                    if matches!(pin.first(), Some(Segment::Name(_))) && made.contains(&**instance) =>
                {
                    out.pins
                        .entry(instance.to_string())
                        .or_default()
                        .push(pin.to_vec());
                }
                _ => return Err(SdkError::not_a_port(at.to_string())),
            }
        }
        Ok(out)
    }

    /// The port block of an instance, with a space before it; empty when nothing of it is open.
    fn block(&self, instance: &str) -> String {
        self.pins.get(instance).map_or(String::new(), |pins| {
            let pins: Vec<&[Segment]> = pins.iter().map(Vec::as_slice).collect();
            format!(" {}", open_record(&pins))
        })
    }
}

/// `{ a: nc, io[0]: nc, i2c: { sda: nc } }`.
fn open_record(pins: &[&[Segment]]) -> String {
    let mut entries: BTreeMap<String, Vec<&[Segment]>> = BTreeMap::new();
    for pin in pins {
        // A name with the keys after it is one entry.
        let keys = pin.iter().skip(1).take_while(|s| !matches!(s, Segment::Name(_)));
        let (label, rest) = pin.split_at((1 + keys.count()).min(pin.len()));
        let of = entries
            .entry(Path::from_segments(label.to_vec()).to_string())
            .or_default();
        if !rest.is_empty() {
            of.push(rest);
        }
    }
    let entries: Vec<String> = entries
        .iter()
        .map(|(label, inner)| match inner.as_slice() {
            [] => format!("{label}: nc"),
            inner => format!("{label}: {}", open_record(inner)),
        })
        .collect();
    format!("{{ {} }}", entries.join(", "))
}

impl<'a> Writer<'a> {
    fn new(components: &'a [ComponentBuilder]) -> Writer<'a> {
        Writer {
            components: components.iter().map(|c| (c.name.as_str(), c)).collect(),
            enums: BTreeMap::new(),
            placed: Vec::new(),
            names: components.iter().map(|c| c.name.clone()).collect(),
        }
    }

    /// The key type of a keyed collection: a generated enum for variant keys (`Keys_A_B`), the list of
    /// names for named keys (`["mid", "top"]`).
    fn key_type(&mut self, keys: &[Key]) -> Result<String, SdkError> {
        let mut atoms = Vec::new();
        let mut names = Vec::new();
        for key in keys {
            match key {
                Key::Atom(atom) => atoms.push(ident(atom)?.to_owned()),
                Key::Name(name) => names.push(string_literal(name)),
            }
        }
        match (atoms.is_empty(), names.is_empty()) {
            (false, true) => {
                let name = format!("Keys_{}", atoms.join("_"));
                self.enums.insert(name.clone(), atoms);
                Ok(name)
            }
            (true, false) => Ok(format!("[{}]", names.join(", "))),
            _ => Err(SdkError::invalid_name(format!("{keys:?}"))),
        }
    }

    fn port_type(&mut self, ty: &PortType) -> Result<String, SdkError> {
        Ok(match ty {
            PortType::Net => "Net".to_owned(),
            PortType::Interface(name) => ident(name)?.to_owned(),
            PortType::Array { elem, len } => format!("[{}; {len}]", self.port_type(elem)?),
            PortType::Keyed { elem, keys } => {
                format!("{{{}: {}}}", self.key_type(keys)?, self.port_type(elem)?)
            }
        })
    }

    fn interface(&mut self, def: &InterfaceBuilder) -> Result<String, SdkError> {
        let mut out = format!("interface {} {{\n", ident(&def.name)?);
        for (name, ty) in &def.members {
            let name = ident(name)?;
            let line = match ty {
                PortType::Net => format!("net {name}"),
                PortType::Interface(_) => format!("{name}: {}", self.port_type(ty)?),
                _ => format!("net {name}: {}", self.port_type(ty)?),
            };
            out.push_str(&format!("  {line}\n"));
        }
        for (name, kind) in &def.fields {
            let (declaration, bound) = kind.declaration(ident(name)?).map_err(misuse)?;
            out.push_str(&format!("  field {declaration}\n"));
            if let Some(bound) = bound {
                out.push_str(&format!("  {bound}\n"));
            }
        }
        out.push_str("}\n");
        Ok(out)
    }

    /// `component <name>(parameters) { ports; outs; body of def; extra }`, or `module` for a block. A field with a default is
    /// a parameter, which is what can have one. `name` differs from `def.name` for a placed
    /// code component, whose body includes the fragment it built.
    fn component(
        &mut self,
        def: &ComponentBuilder,
        name: &str,
        extra: Option<&Fragment>,
        placed: Option<&Fragment>,
        depth: u32,
    ) -> Result<String, SdkError> {
        let fragments: Vec<&Fragment> = [Some(&def.body), extra, placed].into_iter().flatten().collect();
        let open = Open::of(def, &fragments)?;
        let mut params = Vec::new();
        let mut lines = Vec::new();
        let mut outs = Vec::new();
        let mut bounds = Vec::new();
        for (param, kind) in &def.params {
            let (declaration, bound) = kind.declaration(ident(param)?).map_err(misuse)?;
            params.push(declaration);
            bounds.extend(bound);
        }
        for (field, kind) in &def.fields {
            let (declaration, bound) = kind.declaration(ident(field)?).map_err(misuse)?;
            if kind.has_default() {
                params.push(declaration);
            } else {
                outs.push(format!("out {declaration}"));
            }
            bounds.extend(bound);
        }
        for (port, ty) in &def.ports {
            let nc = if open.ports.contains(port) { " = nc" } else { "" };
            lines.push(format!("port {}: {}{nc}", ident(port)?, self.port_type(ty)?));
        }
        lines.extend(outs);
        lines.extend(bounds);
        for fragment in fragments {
            lines.extend(self.body(fragment, &open, depth)?);
        }
        let kind = match def.role {
            Role::Part => "component",
            Role::Block => "module",
        };
        let mut out = format!("{kind} {}({}) {{\n", ident(name)?, params.join(", "));
        for line in lines {
            out.push_str(&format!("  {line}\n"));
        }
        out.push_str("}\n");
        Ok(out)
    }

    /// The statements of a body, in the order written. Parameter values of instances created in the
    /// same body become arguments of their `let`.
    fn body(&mut self, fragment: &Fragment, open: &Open, depth: u32) -> Result<Vec<String>, SdkError> {
        if let Some(error) = fragment.error() {
            return Err(error.clone());
        }
        let mut created = BTreeSet::new();
        for item in &fragment.items {
            if let Item::Inst {
                path,
                shape: Shape::One,
                ..
            } = item
            {
                created.insert(plain_name(path)?);
            }
        }
        let mut args: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for item in &fragment.items {
            if let Item::Param { instance, name, req } = item
                && let Ok(instance) = plain_name(instance)
                && created.contains(&instance)
            {
                let value = req.text().map_err(misuse)?;
                args.entry(instance)
                    .or_default()
                    .push(format!("{}: {value}", ident(name)?));
            }
        }

        let mut lines = Vec::new();
        for item in &fragment.items {
            match item {
                Item::Inst { path, def, shape } => {
                    let name = plain_name(path)?;
                    let def = ident(def)?;
                    let call = format!(
                        "{def}({})",
                        args.get(&name).map_or(String::new(), |a| a.join(", "))
                    ) + &open.block(&name);
                    lines.push(match shape {
                        Shape::One => format!("let {name} = {call}"),
                        Shape::Array(len) => format!("let {name}: [{def}; {len}] = {call}"),
                        Shape::Keyed(keys) => {
                            format!("let {name}: {{{}: {def}}} = {call}", self.key_type(keys)?)
                        }
                    });
                }
                Item::Net { path, ty } => {
                    let name = plain_name(path)?;
                    lines.push(match ty {
                        PortType::Net => format!("net {name}"),
                        PortType::Interface(iface) => format!("let {name} = {} {{}}", ident(iface)?),
                        _ => format!("net {name}: {}", self.port_type(ty)?),
                    });
                }
                Item::Param { instance, name, req } => {
                    let consumed = plain_name(instance).is_ok_and(|i| created.contains(&i));
                    if !consumed {
                        let value = req.text().map_err(misuse)?;
                        lines.push(format!("{}.{} = {value}", text(instance)?, ident(name)?));
                    }
                }
                Item::Must { path, req } => {
                    lines.push(format!("{} = {}", text(path)?, req.text().map_err(misuse)?));
                }
                Item::Prefer { path, pref } => {
                    lines.push(format!(
                        "{} = Range {{}} {}",
                        text(path)?,
                        pref.text().map_err(misuse)?
                    ));
                }
                Item::Connect(a, b) => lines.push(format!("connect {}, {}", text(a)?, text(b)?)),
                // Said where the instance is made, or at the port ([`Open`]).
                Item::Nc(_) => {}
                Item::Relate(rel) => lines.push(rel.text()?),
                Item::Place {
                    path,
                    def,
                    params,
                    fragment,
                } => {
                    let name = plain_name(path)?;
                    let component = self.place(def, fragment, depth)?;
                    let args = params
                        .iter()
                        .map(|(param, q)| Ok(format!("{}: {}", ident(param)?, q_text(q)?)))
                        .collect::<Result<Vec<_>, SdkError>>()?;
                    let block = open.block(&name);
                    lines.push(format!("let {name} = {component}({}){block}", args.join(", ")));
                }
            }
        }
        Ok(lines)
    }

    /// The component of one placed code component: the signature and body of `def` plus the fragment it
    /// built, under a fresh name (`LedBar_1`), since the body depends on the parameters.
    fn place(&mut self, def: &str, fragment: &Fragment, depth: u32) -> Result<String, SdkError> {
        if depth >= MAX_NESTING {
            return Err(SdkError::recursion(def.to_owned(), depth));
        }
        let builder = *self
            .components
            .get(def)
            .ok_or_else(|| SdkError::unknown_component(def.to_owned()))?;
        let mut n = 1;
        let name = loop {
            let candidate = format!("{def}_{n}");
            if self.names.insert(candidate.clone()) {
                break candidate;
            }
            n += 1;
        };
        let text = self.component(builder, &name, None, Some(fragment), depth + 1)?;
        self.placed.push(text);
        Ok(name)
    }
}
