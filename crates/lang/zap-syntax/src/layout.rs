//! Statements of a layout file as text, for a tool that shows one and edits the length it states without a compiler.

use zap_base::diag::{FileId, Span, TextEdit, edits};

use super::ast::{Arg, Expr, ExprKind, Stmt, StmtKind};
use super::format::inline;
use super::parse;

/// `text` as one statement on one line in canonical form; `None` when it is not exactly one statement.
pub fn canonical_statement(text: &str) -> Option<String> {
    let parsed = parse(FileId(0), text.trim());
    if parsed.has_errors() || parsed.ast().stmts.len() != 1 {
        return None;
    }
    Some(inline(&parsed.syntax()))
}

/// The statement of `text` that holds `span`, or the innermost one in the body of a module.
pub fn statement_at(text: &str, span: Span) -> Option<&str> {
    fn find(stmts: &[Stmt], span: Span) -> Option<Span> {
        let stmt = stmts
            .iter()
            .find(|s| s.span.start <= span.start && span.end <= s.span.end)?;
        let inside = match &stmt.kind {
            StmtKind::Module(m) => find(m.body.stmts(), span),
            StmtKind::When { body, .. } | StmtKind::For { body, .. } => find(body, span),
            _ => None,
        };
        Some(inside.unwrap_or(stmt.span))
    }
    let found = find(&parse(FileId(0), text).ast().stmts, span)?;
    text.get(found.start as usize..found.end as usize)
}

/// `nm` nanometers as Zap writes them: `12_500_000` is `12.5mm`.
fn millimeters(nm: i64) -> String {
    let (int, frac) = (nm.unsigned_abs() / 1_000_000, nm.unsigned_abs() % 1_000_000);
    let sign = if nm < 0 { "-" } else { "" };
    if frac == 0 {
        format!("{sign}{int}mm")
    } else {
        format!("{sign}{int}.{}mm", format!("{frac:06}").trim_end_matches('0'))
    }
}

/// `statement` with the length it states replaced by `value_nm`: the most of a `near`, the least of an `apart` or a
/// `clearance`, the bound of a distance, the pitch of an `align`, the clearance of a `zone`, the width of a `route`, the
/// margin of an outline around parts. `None` when the statement states no such length.
pub fn with_length(statement: &str, value_nm: i64) -> Option<String> {
    let text = canonical_statement(statement)?;
    let ast = parse(FileId(0), &text).ast();
    let call = match &ast.stmts.first()?.kind {
        StmtKind::Expr(e) => e,
        StmtKind::Let(l) => &l.value,
        _ => return None,
    };
    let (function, args) = parts(call)?;
    let value = millimeters(value_nm);
    let edit = match function {
        "near" => set(call, args, "max", &value),
        "apart" | "clearance" => set(call, args, "min", &value),
        "zone" => set(call, args, "clearance", &value),
        "route" => set(call, args, "width", &value),
        "align" => replace(named(args, "pitch")?, &value),
        "dist" | "dist_x" | "dist_y" | "path_length" => {
            let bound = ["eq", "max", "min"].into_iter().find_map(|n| named(args, n));
            replace(bound?, &value)
        }
        "board_outline" => {
            let around = &args.first()?.value;
            let ("fits", args) = parts(around)? else {
                return None;
            };
            set(around, args, "margin", &value)
        }
        _ => return None,
    };
    canonical_statement(&edits::apply(&text, &[edit])?)
}

fn parts(call: &Expr) -> Option<(&str, &[Arg])> {
    let ExprKind::Call { callee, args } = &call.kind else {
        return None;
    };
    Some((&callee.as_name()?.name, args))
}

fn named<'a>(args: &'a [Arg], name: &str) -> Option<&'a Expr> {
    let arg = args
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n.name == name));
    arg.map(|a| &a.value)
}

fn replace(of: &Expr, value: &str) -> TextEdit {
    TextEdit {
        start: of.span.start,
        end: of.span.end,
        insert: value.to_owned(),
    }
}

fn set(call: &Expr, args: &[Arg], name: &str, value: &str) -> TextEdit {
    if let Some(old) = named(args, name) {
        return replace(old, value);
    }
    let at = args
        .last()
        .map_or(call.span.end.saturating_sub(1), |a| a.span.end);
    TextEdit {
        start: at,
        end: at,
        insert: format!(", {name}: {value}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_is_an_argument_of_the_call() {
        for (before, after) in [
            ("near(c, u.vdd)", "near(c, u.vdd, max: 1.5mm)"),
            (
                "near(c, u.vdd, max: 3mm, prefer: lower)",
                "near(c, u.vdd, max: 1.5mm, prefer: lower)",
            ),
            ("apart(a, b)", "apart(a, b, min: 1.5mm)"),
            ("dist_x(a, b, min: 2mm)", "dist_x(a, b, min: 1.5mm)"),
            (
                "align([a, b], shape: row, pitch: 2mm)",
                "align([a, b], shape: row, pitch: 1.5mm)",
            ),
            (
                "let top = zone(gnd, on: top)",
                "let top = zone(gnd, on: top, clearance: 1.5mm)",
            ),
            ("route(all, width: 0.2mm)", "route(all, width: 1.5mm)"),
            (
                "board_outline(fits(all, margin: 1mm), radius: 2mm)",
                "board_outline(fits(all, margin: 1.5mm), radius: 2mm)",
            ),
        ] {
            assert_eq!(with_length(before, 1_500_000).as_deref(), Some(after), "{before}");
        }
        for none in [
            "align([a, b], axis: x)",
            "dist(a, b)",
            "board_outline(rect(1mm, 1mm))",
            "place(a)",
            "near(a",
            "a\nb",
        ] {
            assert_eq!(with_length(none, 1_500_000), None, "{none}");
        }
    }

    #[test]
    fn a_statement_is_found_around_a_place_in_it() {
        let text = "let top = zone(gnd, on: top)\nmodule M() {\n  near(a, b)\n}\n";
        let at = |needle: &str| {
            let start = u32::try_from(text.find(needle).unwrap_or(0)).unwrap_or(0);
            Span::new(FileId(0), start, start + 1)
        };
        assert_eq!(
            statement_at(text, at("zone")),
            Some("let top = zone(gnd, on: top)")
        );
        assert_eq!(statement_at(text, at("near")), Some("near(a, b)"));
    }
}
