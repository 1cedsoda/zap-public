//! Texts of a finished design: what fills their placeholders, and what its objects are called.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::super::Checked;
use super::super::text::{Shown, Term, Text, Texts};
use super::super::ty::Ty;
use super::design::{Design, View};
use super::path::{Key, Path, Seg};
use super::value::{Struct, Value};
use super::world::World;

/// The value of a `Text` of std; `None` without std's declaration.
pub(super) fn value(
    w: &World<'_>,
    key: Option<Value>,
    source: &str,
    inline: Vec<(Key, Value)>,
    args: Vec<(Key, Value)>,
) -> Option<Value> {
    use super::super::program::Space;
    let sorted = |mut entries: Vec<(Key, Value)>| {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Value::Map(entries.into())
    };
    Some(Value::Struct(Arc::new(Struct {
        def: w.program.std_def("i18n", Space::Value, "Text")?,
        fields: vec![
            ("key".into(), key.unwrap_or(Value::None)),
            ("source".into(), Value::text(source)),
            ("inline".into(), sorted(inline)),
            ("args".into(), sorted(args)),
        ],
        site: None,
        call: None,
    })))
}

/// The entries of a map with strings for keys.
fn entries(of: Option<&Value>) -> impl Iterator<Item = (String, &Value)> {
    let entries = match of.map(Value::plain) {
        Some(Value::Map(entries)) => &entries[..],
        _ => &[],
    };
    entries.iter().filter_map(|(key, value)| match key {
        Key::Name(name) | Key::Variant(_, name) => Some((name.to_string(), value)),
        _ => None,
    })
}

impl Design {
    /// The text a value of the instance at `at` states: a `Text`, or a plain string. An argument that has no value
    /// leaves its placeholder standing.
    pub fn text(&self, w: &World<'_>, at: usize, value: &Value) -> Option<Text> {
        let string = |v: &Value| match v.plain() {
            Value::Str(s) => Some(s.to_string()),
            _ => None,
        };
        let s = match value.plain() {
            Value::Str(source) => {
                return Some(Text {
                    source: Some(source.to_string()),
                    ..Text::default()
                });
            }
            Value::Struct(s) if w.is_std(s.def, "i18n", "Text") => s,
            _ => return None,
        };
        let inline = entries(s.field("inline")).filter_map(|(l, v)| Some((l, string(v)?)));
        let args = entries(s.field("args")).filter_map(|(n, v)| Some((n, self.shown(w, at, v)?)));
        Some(Text {
            key: s.field("key").and_then(string),
            source: s.field("source").and_then(string).filter(|t| !t.is_empty()),
            inline: inline.collect(),
            args: args.collect::<BTreeMap<_, _>>(),
        })
    }

    /// A value inside a text: objects by their path, quantities in coherent units.
    fn shown(&self, w: &World<'_>, at: usize, value: &Value) -> Option<String> {
        let instance = self.instances.get(at)?;
        let path = |below: &Path| Some(instance.path.join(below).to_string());
        match value.plain() {
            Value::Str(s) | Value::Date(s) => Some(s.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            Value::Int(i) => Some(i.to_string()),
            Value::Quantity(q) => Some(q.to_string()),
            Value::Sym(s) => Some(s.eval(&View { design: self, at }).to_string()),
            Value::Variant { def, index, .. } => w.variant(*def, *index).map(str::to_owned),
            Value::Point(point) => path(&instance.fragment.point(*point)?.0),
            Value::Instance(child) => path(&instance.fragment.children.get(*child as usize)?.path),
            Value::Object(below) | Value::Fact(below, _) => path(below),
            Value::Meaning(m, _) => Some(w.name(m.def).to_owned()),
            Value::List(items) => {
                let items: Option<Vec<String>> = items.iter().map(|v| self.shown(w, at, v)).collect();
                items.map(|i| i.join(", "))
            }
            _ => None,
        }
    }

    /// What something of the instance at `at` is called: a port, net, field or member by its path, the instance itself
    /// by the empty one. `None` where only the technical name is left.
    pub fn label(
        &self,
        w: &World<'_>,
        texts: &Texts<'_>,
        checked: &Checked,
        (at, path): (usize, &Path),
        reader: &[&str],
    ) -> Option<Shown> {
        let fragment = &self.instances.get(at)?.fragment;
        // An element of a collection is called as the collection is.
        let names: Vec<&str> = path
            .segs()
            .iter()
            .filter_map(|s| match s {
                Seg::Name(name) => Some(&**name),
                Seg::Key(_) | Seg::Made(_) => None,
            })
            .collect();
        let declared = names.first().map_or_else(Path::root, |n| Path::name(*n));
        if names.len() < 2
            && let Some(title) = fragment.titles.iter().find(|t| t.of == declared)
            && let Some(text) = self.text(w, at, &title.text)
        {
            return Some(texts.show(&text, title.file, reader));
        }
        let term = term(checked, fragment.module, &names)?;
        texts.term(checked, &term, reader)
    }

    /// What the net at `net` is called: by the title of the declaration that names it, else by a title a point of it
    /// has further inside, the outermost first.
    pub fn net_label(
        &self,
        w: &World<'_>,
        texts: &Texts<'_>,
        checked: &Checked,
        net: usize,
        reader: &[&str],
    ) -> Option<Shown> {
        let mut points: Vec<(bool, usize, usize, Path)> = Vec::new();
        for (at, i) in &self.nets.get(net)?.points {
            let instance = &self.instances[*at];
            let path = instance.fragment.points.get(*i as usize)?.path.clone();
            let names_it = instance.path.join(&path) == self.nets[net].name;
            points.push((!names_it, instance.depth, *at, path));
        }
        points.sort();
        let label = |(_, _, at, path): &(bool, usize, usize, Path)| {
            // The point of a caller that an argument brought in has no name here.
            (!path.is_root()).then(|| self.label(w, texts, checked, (*at, path), reader))?
        };
        points.iter().find_map(label)
    }
}

/// The declaration a path of names inside a module leads to: `usb.p` to the member `p` of the interface of `usb`.
fn term(checked: &Checked, module: super::super::DefId, names: &[&str]) -> Option<Term> {
    let Some((first, rest)) = names.split_first() else {
        return Some(Term::Type(module));
    };
    let sig = checked.signatures.modules.get(&module)?;
    let point = sig.ports.iter().chain(&sig.nets).find(|m| m.name == *first);
    let Some(point) = point else {
        let field = sig.param(first).is_some() || sig.out(first).is_some();
        return (field && rest.is_empty()).then(|| Term::Field(module, (*first).to_owned()));
    };
    let mut ty = &point.ty;
    let mut out = Term::Port(module, (*first).to_owned());
    for name in rest {
        while let Some(inner) = ty.element().or(match ty {
            Ty::Option(t) => Some(t),
            _ => None,
        }) {
            ty = inner;
        }
        let (Ty::Interface(def) | Ty::Net(def)) = ty else {
            return None;
        };
        let of = checked.signatures.interfaces.get(def)?;
        if let Some(member) = of.members.iter().find(|m| m.name == *name) {
            out = Term::Port(*def, (*name).to_owned());
            ty = &member.ty;
        } else {
            let field = of.fields.iter().find(|m| m.name == *name)?;
            out = Term::Field(*def, (*name).to_owned());
            ty = &field.ty;
        }
    }
    Some(out)
}
