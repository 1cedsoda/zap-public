//! The vocabulary: what the things of a program are called for a person.
//!
//! A declaration with a `title` says it itself. Every other one has the key of its area and name, if a table knows it:
//! `port.Led.anode`, else `port.anode`. A name that ends in a number is also found without it, with the number as `{n}`:
//! `port.gpio = "GPIO {n}"`.

use std::collections::{BTreeMap, BTreeSet};

use zap_syntax::ast::{Expr, MeaningMember, StmtKind};

use super::super::program::{DefId, DefKind, FileIx};
use super::super::{Checked, Signatures, Units};
use super::{Shown, Text, Texts, home, written};

/// Something a program declares, or a code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Term {
    /// A module, struct, enum, interface, connection kind or dimension.
    Type(DefId),
    /// A port or net of a module, a net or nested interface of an interface.
    Port(DefId, String),
    /// A parameter or `out` of a module; a field of a struct, interface or connection kind.
    Field(DefId, String),
    Variant(DefId, String),
    /// A meaning, or a member of it: `I2C`, `["sda"]`.
    Meaning(DefId, Vec<String>),
    /// An alias has the name of the unit it stands for.
    Unit(DefId),
    Kind(DefId),
}

impl Term {
    fn def(&self) -> DefId {
        match self {
            Term::Type(def)
            | Term::Port(def, _)
            | Term::Field(def, _)
            | Term::Variant(def, _)
            | Term::Meaning(def, _)
            | Term::Unit(def)
            | Term::Kind(def) => *def,
        }
    }
}

/// `gpio12` as `gpio` and `12`.
fn numbered(name: &str) -> Option<(&str, &str)> {
    let head = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let head = if head.is_empty() { name } else { head };
    (head.len() < name.len()).then(|| name.split_at(head.len()))
}

/// The keys a member of a declaration is looked up by, the most exact first, with the number that was cut off.
pub(super) fn keys(area: &str, owner: &str, name: &str) -> Vec<(String, Option<String>)> {
    let mut out = vec![(format!("{area}.{owner}.{name}"), None)];
    let cut = numbered(name);
    if let Some((head, n)) = cut {
        out.push((format!("{area}.{owner}.{head}"), Some(n.to_owned())));
    }
    out.push((format!("{area}.{name}"), None));
    if let Some((head, n)) = cut {
        out.push((format!("{area}.{head}"), Some(n.to_owned())));
    }
    out
}
impl Texts<'_> {
    /// What a thing is called; `None` where nobody named it, so that only its technical name is left.
    pub fn term(&self, checked: &Checked, term: &Term, reader: &[&str]) -> Option<Shown> {
        let mut term = term.clone();
        if let Term::Unit(def) = &mut term {
            *def = checked.units.unit(*def)?.scale;
        }
        let file = self.program.def(term.def()).file;
        if let Some((title, at)) = self.title(&term) {
            let refs = &self.types.get(at.0 as usize)?.refs;
            if let Some(written) = written(self.program, refs, at, title) {
                return Some(self.show(&written.text, at, reader));
            }
        }
        let tables = self.about(file);
        for (key, number) in self.keys(&term) {
            if tables.knows(&key) {
                let mut args = BTreeMap::new();
                args.extend(number.map(|n| ("n".to_owned(), n)));
                let text = Text {
                    key: Some(key),
                    args,
                    ..Text::default()
                };
                return Some(tables.show(&text, file, reader));
            }
        }
        // A derived module is what it is derived from.
        let base = checked.signatures.modules.get(&term.def())?.base?;
        if checked.signatures.circular.contains(&base) {
            return None;
        }
        let of = match term {
            Term::Type(_) => Term::Type(base),
            Term::Port(_, name) => Term::Port(base, name),
            Term::Field(_, name) => Term::Field(base, name),
            _ => return None,
        };
        self.term(checked, &of, reader)
    }

    /// The tables that speak about the declarations of a file: those for the project, package or std it is part of. A
    /// net `a` of a project is no "Terminal A" of std.
    fn about(&self, file: FileIx) -> Texts<'_> {
        let of = home(self.program, file);
        let tables = self.tables.iter().copied();
        Texts {
            tables: tables
                .filter(|(ix, t)| t.own == (home(self.program, *ix) == of))
                .collect(),
            ..*self
        }
    }
    /// The keys a term is looked up by, the most exact first, with the number that was cut off.
    fn keys(&self, term: &Term) -> Vec<(String, Option<String>)> {
        let owner = &self.program.def(term.def()).name;
        let (area, name) = match term {
            Term::Type(_) => return vec![(format!("type.{owner}"), None)],
            Term::Unit(_) => return vec![(format!("unit.{owner}"), None)],
            Term::Kind(_) => return vec![(format!("kind.{owner}"), None)],
            Term::Meaning(_, members) => {
                let path = std::iter::once(owner).chain(members).cloned();
                return vec![(format!("meaning.{}", path.collect::<Vec<_>>().join(".")), None)];
            }
            Term::Port(_, name) => ("port", name),
            Term::Field(_, name) => ("field", name),
            Term::Variant(_, name) => ("variant", name),
        };
        keys(area, owner, name)
    }

    /// The `title` of a declaration.
    fn title(&self, term: &Term) -> Option<(&Expr, FileIx)> {
        let def = term.def();
        let file = self.program.def(def).file;
        let title = match (&self.program.stmt(def).kind, term) {
            (StmtKind::Module(m), Term::Type(_)) => m.title.as_ref(),
            (StmtKind::Module(m), Term::Port(_, name)) => m.body.stmts().iter().find_map(|s| match &s.kind {
                StmtKind::Port(p) if p.name.name == *name => p.attach.title.as_ref(),
                StmtKind::Net(n) if n.name.name == *name => n.attach.title.as_ref(),
                _ => None,
            }),
            (StmtKind::Module(m), Term::Field(_, name)) => {
                m.body.stmts().iter().find_map(|s| match &s.kind {
                    StmtKind::Out(o) if o.name.name == *name => o.title.as_ref(),
                    _ => None,
                })
            }
            (StmtKind::Interface(i), Term::Port(_, name) | Term::Field(_, name)) => {
                let net = i.nets.iter().find(|n| n.name.name == *name);
                let member = i.members.iter().find(|m| m.name.name == *name);
                net.map(|n| &n.attach)
                    .or(member.map(|m| &m.attach))
                    .and_then(|a| a.title.as_ref())
            }
            (StmtKind::Connection(c), Term::Field(_, name)) => {
                let field = c.fields.iter().find(|f| f.name.name == *name);
                field.and_then(|f| f.title.as_ref())
            }
            (StmtKind::Meaning(m), Term::Meaning(_, members)) if members.is_empty() => m.title.as_ref(),
            _ => None,
        };
        title.map(|t| (t, file))
    }

    /// Everything std declares that a person may meet, but for functions.
    pub fn vocabulary(&self, checked: &Checked) -> Vec<Term> {
        let program = self.program;
        let mut out = BTreeSet::new();
        for def in program.def_ids().filter(|d| program.is_std(program.def(*d).file)) {
            terms_of(def, program.def(def).kind, checked, &mut out);
            if let StmtKind::Meaning(m) = &program.stmt(def).kind {
                out.insert(Term::Meaning(def, Vec::new()));
                members(def, &mut Vec::new(), &m.members, &mut out);
            }
        }
        out.into_iter().collect()
    }

    /// The vocabulary of std without a text in `language`, by the key that would give it one.
    pub fn untranslated(&self, checked: &Checked, language: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for term in self.vocabulary(checked) {
            let shown = self.term(checked, &term, &[language]);
            if shown.is_none_or(|s| !s.translated) {
                out.extend(self.keys(&term).pop().map(|(key, _)| key));
            }
        }
        out
    }
}

fn terms_of(def: DefId, kind: DefKind, checked: &Checked, out: &mut BTreeSet<Term>) {
    let Signatures {
        modules,
        structs,
        enums,
        interfaces,
        ..
    } = &checked.signatures;
    let units: &Units = &checked.units;
    match kind {
        DefKind::Module => {
            let Some(sig) = modules.get(&def) else { return };
            // The tables themselves are nothing a person meets.
            if sig.kind.as_ref().is_some_and(|k| k.name == "translations") {
                return;
            }
            let fields = sig.params.iter().filter_map(|p| p.name.as_ref());
            out.extend(fields.map(|n| Term::Field(def, n.clone())));
            out.extend(sig.outs.iter().map(|m| Term::Field(def, m.name.clone())));
            let points = sig.ports.iter().chain(&sig.nets);
            out.extend(points.map(|m| Term::Port(def, m.name.clone())));
            out.insert(Term::Type(def));
        }
        DefKind::Struct => {
            let fields = structs.get(&def).cloned();
            let names = fields
                .iter()
                .flat_map(|s| &s.fields)
                .filter_map(|p| p.name.as_ref());
            out.extend(names.map(|n| Term::Field(def, n.clone())));
            out.insert(Term::Type(def));
        }
        DefKind::Enum => {
            let variants = enums.get(&def).into_iter().flat_map(|(_, v)| v.iter());
            out.extend(variants.map(|v| Term::Variant(def, v.name.clone())));
            out.insert(Term::Type(def));
        }
        DefKind::Interface | DefKind::Connection => {
            let Some(sig) = interfaces.get(&def) else { return };
            let params = sig.params.iter().filter_map(|p| p.name.clone());
            let fields = sig.fields.iter().map(|m| m.name.clone()).chain(params);
            out.extend(fields.map(|n| Term::Field(def, n)));
            out.extend(sig.members.iter().map(|m| Term::Port(def, m.name.clone())));
            out.insert(Term::Type(def));
        }
        DefKind::Dim => {
            out.insert(Term::Type(def));
        }
        DefKind::Unit => {
            out.extend(units.unit(def).map(|u| Term::Unit(u.scale)));
        }
        DefKind::Kind => {
            out.insert(Term::Kind(def));
        }
        DefKind::Alias | DefKind::Fn | DefKind::Let | DefKind::Meaning | DefKind::Prefixes => {}
    }
}

fn members(def: DefId, path: &mut Vec<String>, of: &[MeaningMember], out: &mut BTreeSet<Term>) {
    for member in of {
        path.push(member.name.name.clone());
        out.insert(Term::Meaning(def, path.clone()));
        members(def, path, &member.members, out);
        path.pop();
    }
}
