//! The parameters of a test (spec section 11.3): a list stands for one run per element.

use std::sync::Arc;

use zap_syntax::ast::{Expr, ExprKind};

use super::super::super::program::DefId;
use super::super::super::ty::Ty;
use super::super::value::Value;
use super::super::world::World;
use super::{Eval, coerce, default_expr};

/// The values of a parameter over the runs of a test.
pub struct Sweep {
    pub name: Arc<str>,
    /// Each with its text in the source.
    pub values: Vec<(Value, String)>,
    /// They come from a list.
    pub listed: bool,
}

pub fn sweeps(w: &World<'_>, test: DefId) -> Vec<Sweep> {
    let Some(sig) = w.signatures.modules.get(&test) else {
        return Vec::new();
    };
    let file = w.program.def(test).file;
    let text = |e: &Expr| {
        let text = &w.program.file(file).text;
        text.get(e.span.start as usize..e.span.end as usize)
            .unwrap_or_default()
            .to_owned()
    };
    let mut eval = Eval::new(w, file, None);
    let mut out = Vec::new();
    for param in &sig.params {
        let name: Arc<str> = param.name.as_deref().unwrap_or("").into();
        let written = param
            .default
            .and_then(|id| default_expr(&w.program.stmt(test).kind, id));
        // The front end reports a parameter without a value.
        let Some(written) = written else {
            out.push(Sweep {
                name,
                values: vec![(Value::Error, String::new())],
                listed: false,
            });
            continue;
        };
        let value = eval.eval(written);
        let is_list = matches!(param.ty.plain(), Ty::List(_) | Ty::Set(_));
        let swept = match value.plain() {
            Value::List(items) if !is_list => Some(items),
            Value::List(items)
                if !items.is_empty() && items.iter().all(|v| matches!(v.plain(), Value::List(_))) =>
            {
                Some(items)
            }
            _ => None,
        };
        let values = match swept {
            Some(items) => {
                let texts = match &written.kind {
                    ExprKind::List(parts) if parts.len() == items.len() => parts.iter().map(text).collect(),
                    _ => (0..items.len()).map(|i| format!("#{i}")).collect::<Vec<_>>(),
                };
                let values = items.iter().map(|v| coerce(v.clone(), &param.ty));
                values.zip(texts).collect()
            }
            None => vec![(coerce(value.clone(), &param.ty), text(written))],
        };
        out.push(Sweep {
            name,
            values,
            listed: swept.is_some(),
        });
    }
    out
}
