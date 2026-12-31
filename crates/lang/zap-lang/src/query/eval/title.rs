//! Titles, and the kernel function `tr`.

use std::sync::Arc;

use zap_syntax::ast::{Expr, ExprKind, StringPart};

use super::super::super::text::{hole, is_language, pattern};
use super::super::fragment::Title;
use super::super::path::{Key, Path};
use super::super::title;
use super::super::value::Value;
use super::Eval;

impl<'a> Eval<'a, '_> {
    /// Notes what `of` is called.
    pub(super) fn title(&mut self, of: Path, title: Option<&'a Expr>) {
        let Some(e) = title else { return };
        let text = self.text(e);
        if !text.is_error() {
            let file = self.file;
            self.out.titles.push(Title { of, text, file });
        }
    }

    /// A string keeps its placeholders, so that a table can translate it whatever fills them.
    fn text(&mut self, e: &'a Expr) -> Value {
        let ExprKind::String(parts) = &e.kind else {
            return self.eval(e);
        };
        let file = &self.w.program.file(self.file).text;
        let mut args = Vec::new();
        for part in parts {
            if let StringPart::Expr(e) = part {
                args.push((Key::Name(hole(e, file).into()), self.eval(e)));
            }
        }
        title::value(self.w, None, &pattern(parts, file), Vec::new(), args).unwrap_or(Value::Error)
    }
}

/// `tr(key, ..args)`: an argument with the name of a language is a translation.
pub(in super::super) fn tr(eval: &Eval<'_, '_>, args: &[(Arc<str>, Value)]) -> Option<Value> {
    let key = args.first().map(|(_, v)| v.clone())?;
    let rest = args.get(1).and_then(|(_, v)| v.elements()).unwrap_or_default();
    let of_language = |(key, _): &(Key, Value)| match key {
        Key::Name(name) => is_language(eval.w.program, name),
        _ => false,
    };
    let (inline, args) = rest.into_iter().partition(of_language);
    title::value(eval.w, Some(key), "", inline, args)
}
