//! What is ordered: the fields of a context.

use zap_base::diag::Diagnostic;
use zap_lang::Ref;
use zap_syntax::ast::{Expr, Stmt, StmtKind, UseNames};

use super::circuit::add_import;
use super::codes;
use super::draft::Draft;
use super::view::{Scope, expr_text, name_text};

/// Sets the entries `fields` of the context in force, the innermost one; `None` removes an entry. A project without a
/// context gets `Default` behind the root module, whose board it is.
pub(super) fn set_context(
    draft: &mut Draft<'_, '_>,
    fields: &[(String, Option<String>)],
    imports: &[String],
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let root = view.module(None)?;
    let mut checked: Vec<(&str, Option<String>)> = Vec::new();
    for (name, value) in fields {
        name_text(name)?;
        checked.push((name, value.as_deref().map(expr_text).transpose()?));
    }
    let context = view.design.and_then(|d| d.context.chain.first());
    let context = context.and_then(|def| view.scope(*def));
    let file = context.map_or(root.file, |c| c.file);
    view.writable(file)?;
    let mut wanted: Vec<&String> = imports.iter().collect();
    if let Some(scope) = &context {
        for (name, value) in &checked {
            let is = |s: &&Stmt| matches!(&s.kind, StmtKind::Entry { name: n, .. } if n.name == *name);
            let entry = scope.module.body.stmts().iter().find(is);
            match (entry, value) {
                (Some(stmt), Some(text)) => {
                    let StmtKind::Entry { value: old, .. } = &stmt.kind else {
                        continue;
                    };
                    if view.canonical(old) != *text {
                        draft.replace(file, old.span, text);
                        wanted.retain(|path| !renamed_import(draft, scope, old, path));
                    }
                }
                (Some(stmt), None) => draft.remove_statement(file, stmt),
                (None, Some(text)) => {
                    let line = format!("{name}: {text}");
                    draft.add_to_body(scope, |s| matches!(s.kind, StmtKind::Entry { .. }), &line)?;
                }
                (None, None) => {}
            }
        }
    } else {
        let mut lines = vec![format!("  root: {}()", root.name())];
        let stated = checked
            .iter()
            .filter_map(|(name, value)| Some((name, value.as_ref()?)));
        lines.extend(stated.map(|(name, value)| format!("  {name}: {value}")));
        let text = view.text(root.file);
        let gap = if text.ends_with('\n') { "\n" } else { "\n\n" };
        let context = format!("{gap}context Default {{\n{}\n}}\n", lines.join("\n"));
        draft.insert(root.file, u32::try_from(text.len()).unwrap_or(u32::MAX), context);
    }
    for path in wanted {
        let scope = context.as_ref().unwrap_or(&root);
        match add_import(draft, scope, path) {
            Err(d) if d.code == codes::ALREADY_IMPORTED => {}
            other => other?,
        }
    }
    Ok(())
}

/// Lets the `use` that brought the name `old`, which the file has no other use for, bring `path` instead. Whether it did.
fn renamed_import(draft: &mut Draft<'_, '_>, scope: &Scope<'_>, old: &Expr, path: &str) -> bool {
    let view = draft.view;
    let program = view.program();
    let Some(Ref::Def(def)) = view.reference(scope.file, old) else {
        return false;
    };
    let name = &program.def(*def).name;
    let Some((module, new)) = path.rsplit_once("::") else {
        return false;
    };
    let ast = &program.file(scope.file).ast;
    let uses = view.text(scope.file).matches(name.as_str()).count();
    let there = |names: &[zap_syntax::ast::Ident]| names.iter().any(|n| n.name == new);
    for stmt in &ast.stmts {
        if let StmtKind::Use(of) = &stmt.kind
            && let UseNames::List(names) = &of.names
            && let Some(ident) = names.iter().find(|n| n.name == *name)
        {
            let same = of.path.iter().map(|p| p.name.as_str()).eq(module.split("::"));
            // Once in the `use` and once in the entry.
            if same && uses == 2 && !there(names) {
                draft.replace(scope.file, ident.span, new);
                return true;
            }
        }
    }
    false
}
