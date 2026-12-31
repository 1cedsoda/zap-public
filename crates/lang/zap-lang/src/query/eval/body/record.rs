//! The body of a kind `record(T, N)` (spec section 6.2) as a value: the entries for one set of the names in it.

use super::super::super::super::kinds::KindBody;
use super::super::super::super::program::DefId;
use super::super::super::context::Field;
use super::super::super::fragment::Finding;
use super::super::super::value::Value;
use super::super::super::world::World;
use super::super::{Eval, coerce};
use zap_syntax::ast::StmtKind;

/// The entries that `def` states and what is wrong with them, where the fields of `N` have the values `names`. A field
/// nobody names has no value, and neither has an entry that reads it.
pub fn record(w: &World<'_>, def: DefId, names: &[(&str, Value)]) -> (Vec<Field>, Vec<Finding>) {
    let file = w.program.def(def).file;
    let Some(module) = w.module(def) else {
        return (Vec::new(), Vec::new());
    };
    let Some(KindBody::Record(Some(of), given)) = w.program.kind(file, &module.kind.name).map(|k| k.body)
    else {
        return (Vec::new(), Vec::new());
    };
    let structs = &w.signatures.structs;
    let mut eval = Eval::new(w, file, None);
    eval.out.module = def;
    for field in given.and_then(|d| structs.get(&d)).iter().flat_map(|s| &s.fields) {
        let value = names.iter().find(|(name, _)| field.is(name));
        let value = value.map_or(Value::Error, |(_, value)| value.clone());
        eval.locals.insert(field.span, value);
    }
    let mut deferred = std::collections::VecDeque::new();
    eval.flatten(module.body.stmts(), file, None, None, &mut deferred);
    eval.open_all(deferred, module);
    let mut out = Vec::new();
    for stmt in module.body.stmts().iter().filter(|s| !s.broken) {
        let StmtKind::Entry { name, value } = &stmt.kind else {
            continue;
        };
        let field = structs
            .get(&of)
            .and_then(|s| s.fields.iter().find(|f| f.is(&name.name)));
        let Some(field) = field.filter(|_| !w.is_wrong(value.span)) else {
            continue;
        };
        out.push(Field {
            name: name.name.as_str().into(),
            value: coerce(eval.operand(value), &field.ty),
            loc: Some(w.loc(file, value.span)),
        });
    }
    (out, eval.out.findings)
}
