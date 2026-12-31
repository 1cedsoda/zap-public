//! What can be inserted: the components a set of modules declares (std's passives, actives, connectors and
//! curated parts), with their parameters as written, for the editor's "insert part" palette. The palette
//! sends [`zap_protocol::op::Operation::AddInstance`] with the qualified path, which imports it.

use zap_base::diag::FileId;
use zap_protocol::op::{CatalogEntry, CatalogParam};
use zap_syntax::ast;

fn first_paragraph(doc: Option<String>) -> String {
    doc.unwrap_or_default()
        .split("\n\n")
        .next()
        .unwrap_or("")
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The components and blocks of `modules`, given as (module path, source text): `("std::passive", "..")`. In module
/// order, then declaration order. A module derived with `with` keeps the parameters that it leaves open.
pub fn catalog(modules: &[(&str, &str)]) -> Vec<CatalogEntry> {
    let files: Vec<(&str, &str, ast::File)> = modules
        .iter()
        .map(|(module, text)| (*module, *text, zap_syntax::parse(FileId(0), text).ast()))
        .collect();
    let declared = || {
        files.iter().flat_map(|(module, text, file)| {
            file.stmts.iter().filter_map(move |stmt| match &stmt.kind {
                ast::StmtKind::Module(m) if matches!(m.kind.name.as_str(), "component" | "module") => {
                    Some((*module, *text, stmt, &**m))
                }
                _ => None,
            })
        })
    };
    declared()
        .filter_map(|(module, _, stmt, own)| {
            let mut preset: Vec<&str> = Vec::new();
            let mut base = declared().find(|(_, _, s, _)| std::ptr::eq(*s, stmt))?;
            // Each step goes to another declaration; a circle is an error of the program.
            for _ in 0..files.len() + 8 {
                let ast::ModuleBody::Derived(from) = &base.3.body else {
                    break;
                };
                let (of, record) = match &from.kind {
                    ast::ExprKind::With { base, record, .. } => (base.as_name(), Some(record)),
                    _ => (from.as_name(), None),
                };
                preset.extend(
                    record
                        .iter()
                        .flat_map(|r| &r.entries)
                        .filter_map(|e| match &e.kind {
                            ast::EntryKind::Named { name, .. } => Some(name.name.as_str()),
                            _ => None,
                        }),
                );
                let of = of?;
                base = declared().find(|(_, _, _, m)| m.name.name == of.name)?;
            }
            let (_, text, _, m) = base;
            let slice = |span: zap_base::diag::Span| {
                let text = text.get(span.start as usize..span.end as usize).unwrap_or("");
                text.split_whitespace().collect::<Vec<_>>().join(" ")
            };
            let params = m.params.iter().flatten().filter(|p| !p.ambient);
            let params = params.filter_map(|p| {
                let name = p.name.as_ref().filter(|n| !preset.contains(&n.name.as_str()))?;
                Some(CatalogParam {
                    name: name.name.clone(),
                    ty: slice(p.ty.span),
                    default: p.default.as_ref().map(|d| slice(d.span)),
                    doc: first_paragraph(p.doc.clone()),
                })
            });
            let ports = m.body.stmts().iter().filter_map(|s| match &s.kind {
                ast::StmtKind::Port(p) => Some(p.name.name.clone()),
                _ => None,
            });
            Some(CatalogEntry {
                path: format!("{module}::{}", own.name.name),
                name: own.name.name.clone(),
                doc: first_paragraph(stmt.doc.clone()),
                params: params.collect(),
                ports: ports.collect(),
            })
        })
        .collect()
}
/// The module path of a std file name: `passive.zap` is `std::passive`.
pub fn std_module(file_name: &str) -> Option<String> {
    let stem = file_name.strip_suffix(".zap")?;
    (!stem.is_empty() && !stem.contains('/')).then(|| format!("std::{stem}"))
}
