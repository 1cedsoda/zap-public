//! The signatures of declarations: what the rest of the program may know of them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast::ExprId;

use super::kinds::KindInfo;
use super::program::{DefId, FileIx};
use super::ty::Ty;

/// A parameter of a module, function, interface or meaning, a field of a struct, or data of a variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamSig {
    /// Absent for the positional data of a variant.
    pub name: Option<String>,
    pub ty: Ty,
    /// The default, an expression of the declaring file.
    pub default: Option<ExprId>,
    pub ambient: bool,
    pub resolved: bool,
    pub key: bool,
    pub rest: bool,
    pub span: Span,
}

impl ParamSig {
    pub fn is(&self, name: &str) -> bool {
        self.name.as_deref() == Some(name)
    }
}

/// A port, net or out of a module, or a member of an interface or connection kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub ty: Ty,
    pub span: Span,
}

/// A `let` of a module, those in guards, arms and `gen` blocks included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LetSig {
    pub file: FileIx,
    pub span: Span,
    pub names: Vec<(String, Span)>,
    /// It stands in a block of the body, not in the body itself.
    pub nested: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSig {
    pub kind: Option<KindInfo>,
    pub params: Vec<ParamSig>,
    pub ports: Vec<Member>,
    pub nets: Vec<Member>,
    pub outs: Vec<Member>,
    pub lets: Vec<LetSig>,
    /// `moved old -> new` for names of the body itself.
    pub moved: BTreeMap<String, String>,
    /// `M` of a derived module `= M with { .. }`.
    pub base: Option<DefId>,
    /// `S` of a `component X for S`: the part it can be bought for.
    pub stands_for: Option<DefId>,
    /// The parameters a derived module fixes, its bases included.
    pub presets: Vec<String>,
    /// It has ports of a module argument (`port ..inner`) that only elaboration knows.
    pub open: bool,
    /// The facets it may produce: those of its kind, narrowed by `-> [..]`.
    pub facets: Vec<String>,
    /// The way of a chain through it (spec 7.8): declared, or from `a` to `b` where these are its two ports.
    pub through: Option<super::chain::Way>,
}

impl ModuleSig {
    pub fn param(&self, name: &str) -> Option<&ParamSig> {
        self.params.iter().find(|p| p.is(name))
    }

    pub fn port(&self, name: &str) -> Option<&Member> {
        self.ports.iter().find(|m| m.name == name)
    }

    pub fn out(&self, name: &str) -> Option<&Member> {
        self.outs.iter().find(|m| m.name == name)
    }

    pub fn has_facet(&self, name: &str) -> bool {
        self.facets.iter().any(|f| f == name)
    }

    /// It is written in one file, with the implied imports of its facets (spec 8.9).
    pub fn single_file(&self) -> bool {
        !self.has_facet("circuit")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnSig {
    pub generics: Vec<String>,
    pub params: Vec<ParamSig>,
    pub result: Ty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructSig {
    /// `fact(layout)`.
    pub fact: Option<String>,
    pub generics: Vec<String>,
    pub fields: Vec<ParamSig>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantSig {
    pub name: String,
    pub data: Vec<ParamSig>,
    /// Written with braces.
    pub record: bool,
}

/// An interface: its nets and nested interfaces, and its fields. Of a connection kind: only fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceSig {
    pub params: Vec<ParamSig>,
    pub members: Vec<Member>,
    pub fields: Vec<Member>,
}

/// The signatures of all declarations of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signatures {
    pub modules: BTreeMap<DefId, Arc<ModuleSig>>,
    pub functions: BTreeMap<DefId, Arc<FnSig>>,
    pub structs: BTreeMap<DefId, Arc<StructSig>>,
    pub enums: BTreeMap<DefId, (Vec<String>, Arc<[VariantSig]>)>,
    /// Interfaces and connection kinds.
    pub interfaces: BTreeMap<DefId, Arc<InterfaceSig>>,
    /// File-level constants.
    pub values: BTreeMap<DefId, Ty>,
    /// The module a facet file belongs to.
    pub facet_modules: BTreeMap<FileIx, DefId>,
    /// Declarations on a circle, which has a finding: following one does not end.
    pub circular: BTreeSet<DefId>,
}

impl Signatures {
    pub(super) fn extend(&mut self, more: &Signatures) {
        fn add<K: Copy + Ord, V: Clone>(to: &mut BTreeMap<K, V>, from: &BTreeMap<K, V>) {
            to.extend(from.iter().map(|(k, v)| (*k, v.clone())));
        }
        let Signatures {
            modules,
            functions,
            structs,
            enums,
            interfaces,
            values,
            facet_modules,
            // Found once all files are in.
            circular: _,
        } = more;
        add(&mut self.modules, modules);
        add(&mut self.functions, functions);
        add(&mut self.structs, structs);
        add(&mut self.enums, enums);
        add(&mut self.interfaces, interfaces);
        add(&mut self.values, values);
        add(&mut self.facet_modules, facet_modules);
    }
}
