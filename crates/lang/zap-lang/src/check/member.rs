//! Members of values (spec sections 4.2, 4.6, 5.3, 6.4, 13).

use std::sync::Arc;

use zap_syntax::ast::Ident;

use super::super::codes;
use super::super::program::{DefId, DefKind};
use super::super::sig::ModuleSig;
use super::super::ty::{Key, Ty};
use super::Checker;

impl<'p> Checker<'p> {
    /// The type of `base.name`, `None` if there is no such member. Methods with arguments are
    /// [`Checker::method`].
    pub(super) fn member(&mut self, base: &Ty, name: &str) -> Option<Ty> {
        match base {
            Ty::Error => Some(Ty::Error),
            Ty::Any | Ty::Param(_) | Ty::AnyInstance | Ty::Subject => Some(match name {
                "courtyard" => Ty::Region,
                "center" | "origin" => self.point(),
                _ => Ty::Any,
            }),
            Ty::Quantity(_) => match name {
                "min" | "max" | "nominal" => Some(base.clone()),
                "tol" => Some(Ty::ratio()),
                _ => None,
            },
            Ty::Choice(t) => self.member(t, name),
            Ty::String => (name == "len").then_some(Ty::Int),
            Ty::Struct(def, args) => self.struct_member(*def, args, name),
            Ty::Interface(def) => {
                let sig = self.interface(*def);
                let found = sig.members.iter().chain(&sig.fields).find(|m| m.name == name)?;
                Some(found.ty.clone())
            }
            Ty::Net(def) => {
                let sig = self.interface(*def);
                let field = sig.fields.iter().find(|m| m.name == name).map(|m| m.ty.clone());
                field.or_else(|| conn_member(name))
            }
            Ty::Conn | Ty::Pin => self.any_field(name).or_else(|| conn_member(name)),
            Ty::Option(t) if t.is_open() => Some(Ty::Any),
            // An optional member of an interface is used like the member itself.
            Ty::Option(t) if matches!(**t, Ty::Net(_) | Ty::Interface(_)) => self.member(t, name),
            Ty::Instance(def) => {
                let sig = self.module(*def);
                self.instance_member(*def, &sig, name)
            }
            Ty::Curve => matches!(name, "start" | "end" | "center" | "normal").then(|| self.point()),
            Ty::Region => match name {
                "left" | "right" | "top" | "bottom" => Some(Ty::Curve),
                "centroid" => Some(self.point()),
                _ => None,
            },
            Ty::Sketch(entities) => entities.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone()),
            Ty::List(_) | Ty::Set(_) | Ty::Map(..) | Ty::Pattern => self.collection_member(base, name),
            _ => None,
        }
    }

    fn struct_member(&mut self, def: DefId, args: &[Ty], name: &str) -> Option<Ty> {
        let sig = self.structure(def);
        if let Some(field) = sig.fields.iter().find(|f| f.is(name)) {
            let names = sig.generics.iter().cloned();
            return Some(super::fits::substitute(
                &field.ty,
                &names.zip(args.iter().cloned()).collect(),
            ));
        }
        sig.fact.as_ref()?;
        if name == "shape" {
            return Some(Ty::Region);
        }
        // The items of a track are its members by their ids; the path decides whether there is one.
        (Some(def) == self.std.track).then_some(Ty::Anchor)
    }

    fn instance_member(&mut self, def: DefId, sig: &ModuleSig, name: &str) -> Option<Ty> {
        let public = (sig.port(name).or_else(|| sig.out(name)).map(|m| m.ty.clone()))
            .or_else(|| sig.param(name).map(|p| p.ty.clone()));
        if public.is_some() {
            return public;
        }
        match name {
            "courtyard" => return Some(Ty::Region),
            "center" | "origin" => return Some(self.point()),
            "fitted" => return Some(Ty::Bool),
            "name" => return Some(Ty::String),
            _ => {}
        }
        if self.deep {
            let name = sig.moved.get(name).map_or(name, String::as_str);
            let at = sig
                .lets
                .iter()
                .position(|l| l.names.iter().any(|(n, _)| n == name));
            if let Some(index) = at {
                let types = self.let_types(def, index);
                return Some(types.get(name).cloned().unwrap_or(Ty::Error));
            }
            if let Some(net) = sig.nets.iter().find(|m| m.name == name) {
                return Some(net.ty.clone());
            }
        }
        sig.open.then_some(Ty::Any)
    }

    /// A field of any connection kind, for the elements of `nets` and for `self` of a meaning.
    pub(super) fn any_field(&mut self, name: &str) -> Option<Ty> {
        let p = self.p;
        p.def_ids()
            .filter(|d| p.def(*d).kind == DefKind::Connection)
            .find_map(|d| {
                let sig = self.interface(d);
                sig.fields.iter().find(|m| m.name == name).map(|m| m.ty.clone())
            })
    }

    fn collection_member(&mut self, base: &Ty, name: &str) -> Option<Ty> {
        let element = self.element_of(base)?;
        match name {
            "len" => Some(Ty::Int),
            "keys" => Some(Ty::list(self.key_of(base))),
            "values" => Some(Ty::list(element)),
            // `led.anode`: the collection of the members.
            _ => {
                let member = self.member(&element, name)?;
                Some(if member == Ty::Error {
                    member
                } else {
                    base.with_element(member)
                })
            }
        }
    }

    /// The type of the elements a statement or loop goes over.
    pub(super) fn element_of(&mut self, ty: &Ty) -> Option<Ty> {
        match ty {
            Ty::Pattern => Some(self.point()),
            Ty::Module(def) => Some(Ty::Instance(*def)),
            t if t.is_open() => Some(t.clone()),
            t => t.element().cloned(),
        }
    }

    pub(super) fn key_of(&mut self, ty: &Ty) -> Ty {
        match ty {
            Ty::List(_) => Ty::Int,
            Ty::Map(Key::Of(k), _) => (**k).clone(),
            Ty::Map(Key::Names(_), _) => Ty::String,
            _ => Ty::Any,
        }
    }

    pub(super) fn unknown_member(&mut self, base: &Ty, member: &Ident) {
        if member.name.is_empty() {
            return;
        }
        let message = format!("{} has no member `{}`", self.show(base), member.name);
        self.error(codes::TYPE_UNKNOWN_MEMBER, member.span, message);
    }

    /// The built-in methods; `None` if `name` is none of `base`. The result of `map` and the like needs the type of the
    /// function, so the arguments come with the call.
    pub(super) fn method_params(&mut self, base: &Ty, name: &str) -> Option<(Vec<Ty>, Ty)> {
        let list = |t| Arc::new(t);
        if let Ty::Option(t) = base
            && name == "or"
        {
            return Some((vec![(**t).clone()], (**t).clone()));
        }
        if *base == Ty::Fragment {
            return match name {
                "replace" => {
                    let f = Ty::Fn(Arc::from([Ty::AnyInstance]), list(Ty::Any));
                    Some((vec![Ty::set(Ty::AnyInstance), f], Ty::Fragment))
                }
                "insert_series" => {
                    let module = Ty::AnyModule(Arc::default());
                    Some((vec![Ty::set(Ty::Conn), module], Ty::Fragment))
                }
                _ => None,
            };
        }
        if base.element().is_none() && *base != Ty::Pattern {
            return None;
        }
        let element = self.element_of(base)?;
        let function = |result| Ty::Fn(Arc::from([element.clone()]), list(result));
        Some(match name {
            "map" => (vec![function(Ty::Any)], base.with_element(Ty::Any)),
            "filter" => (vec![function(Ty::Bool)], base.clone()),
            "all" | "any" => (vec![function(Ty::Bool)], Ty::Bool),
            "sum" | "min" | "max" => (Vec::new(), element),
            "contains" => (vec![element], Ty::Bool),
            _ => return None,
        })
    }
}

/// What every net, port and pin has besides the fields of its connection kind.
fn conn_member(name: &str) -> Option<Ty> {
    match name {
        "fields" => Some(Ty::set(Ty::FieldRef)),
        "name" => Some(Ty::String),
        _ => None,
    }
}
