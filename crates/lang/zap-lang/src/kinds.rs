//! Module kinds (spec section 6.2).

use zap_syntax::ast::{Expr, ExprKind, KindDecl, StmtKind};

use super::program::{DefId, FACETS, FileIx, Found, Program, Space};

/// What the body of a module holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KindBody {
    /// An unordered design.
    Design,
    /// Statements that run in order.
    Code,
    /// The fields of a struct; the fields of the second one are names in the body.
    Record(Option<DefId>, Option<DefId>),
    Table,
    /// `context`: the fields of `Context`, patches and facts of facet `any`.
    Context,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindInfo {
    pub name: String,
    pub facets: Vec<String>,
    /// Child instances are allowed.
    pub children: bool,
    /// The connection kind of a plain `net x`.
    pub net: Option<DefId>,
    pub body: KindBody,
    /// The role whose numbers start anew in each instance.
    pub designator_scope: Option<String>,
    /// What `for S` may name.
    pub subject: Vec<String>,
}

impl KindInfo {
    pub fn has_facet(&self, name: &str) -> bool {
        self.facets.iter().any(|f| f == name)
    }
}

/// The property names of a `kind`, for its check.
pub(super) const PROPERTIES: [&str; 6] = ["facets", "children", "net", "body", "designator_scope", "subject"];

pub(super) fn names(e: &Expr) -> Vec<String> {
    match &e.kind {
        ExprKind::List(items) => items
            .iter()
            .filter_map(|i| i.as_name().map(|n| n.name.clone()))
            .collect(),
        _ => e.as_name().map(|n| n.name.clone()).into_iter().collect(),
    }
}

impl Program {
    /// The kind `name` as `file` sees it; `None` if there is none. A `kind module: net: Net` of std or of the project
    /// adds its property to the kernel kind.
    pub fn kind(&self, file: FileIx, name: &str) -> Option<KindInfo> {
        let mut info = KindInfo {
            name: name.to_owned(),
            facets: FACETS.iter().map(|f| (*f).to_owned()).collect(),
            children: true,
            net: None,
            body: KindBody::Design,
            designator_scope: None,
            subject: Vec::new(),
        };
        if name == "context" {
            info.body = KindBody::Context;
            info.facets.clear();
        }
        let kernel = matches!(name, "module" | "component" | "context");
        let def = match self.lookup(file, &[], Space::Kind, name) {
            Found::Def(def) => Some(def),
            Found::Ambiguous(defs) => defs.first().copied(),
            Found::Space(_) | Found::None => None,
        };
        if def.is_none() && !kernel {
            return None;
        }
        // Std's addition holds next to one of the project.
        let std = self.std_def("kinds", Space::Kind, name).filter(|_| kernel);
        for def in std.into_iter().chain(def) {
            let StmtKind::Kind(decl) = &self.stmt(def).kind else {
                continue;
            };
            self.apply(self.def(def).file, decl, &mut info);
        }
        Some(info)
    }

    fn apply(&self, file: FileIx, decl: &KindDecl, info: &mut KindInfo) {
        let value = |e: &Expr| {
            e.as_name()
                .and_then(|n| match self.lookup(file, &[], Space::Value, &n.name) {
                    Found::Def(def) => Some(def),
                    _ => None,
                })
        };
        for (name, e) in &decl.properties {
            match name.name.as_str() {
                "facets" => info.facets = names(e),
                "children" => info.children = names(e) != ["none"],
                "net" => info.net = value(e),
                "subject" => info.subject = names(e),
                "designator_scope" => info.designator_scope = names(e).into_iter().next(),
                "body" => {
                    info.body = match &e.kind {
                        ExprKind::Call { args, .. } => {
                            let mut parts = args.iter().map(|a| value(&a.value));
                            KindBody::Record(parts.next().flatten(), parts.next().flatten())
                        }
                        _ => match e.as_name().map(|n| n.name.as_str()) {
                            Some("code") => KindBody::Code,
                            Some("table") => KindBody::Table,
                            _ => KindBody::Design,
                        },
                    }
                }
                _ => {}
            }
        }
    }
}
