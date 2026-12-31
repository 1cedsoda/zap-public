use super::super::parse;
use super::*;

fn file(source: &str) -> File {
    let parsed = parse(FileId(0), source);
    assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
    parsed.ast()
}

/// The value of `let x = <source>`.
fn expr(source: &str) -> Expr {
    let mut file = file(&format!("let x = {source}\n"));
    match file.stmts.remove(0).kind {
        StmtKind::Let(l) => l.value,
        other => panic!("{other:?}"),
    }
}

/// A fully bracketed form, to check precedence.
fn show(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Number(n) => n.clone(),
        ExprKind::Quantity { number, suffix } => format!("{number}{}", suffix.name),
        ExprKind::Name(path) => path
            .iter()
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>()
            .join("::"),
        ExprKind::Binary { op, left, right, .. } => format!("({} {op:?} {})", show(left), show(right)),
        ExprKind::Unary { op, operand } => format!("({op:?} {})", show(operand)),
        ExprKind::Tolerance { nominal, plus, minus } => {
            format!("(tol {} {} {})", show(nominal), show(plus), show(minus))
        }
        ExprKind::Prefer { value, wish } => format!("(prefer {} {})", show(value), show(wish)),
        ExprKind::Where { query, condition } => format!("(where {} {})", show(query), show(condition)),
        other => format!("{other:?}"),
    }
}

#[test]
fn precedence_follows_the_table() {
    for (source, tree) in [
        (">= 2 * x", "(AtLeast (2 Mul x))"),
        ("-2 ^ 2", "(Neg (2 Pow 2))"),
        ("0.8V / 3.3V ± 1%", "((0.8V Div 3.3V) PlusMinus 1%)"),
        ("1V .. 2V | 5V", "((1V Range 2V) Union 5V)"),
        ("a or b and not c == d", "(a Or (b And (Not (c Eq d))))"),
        ("5V +0.2V -0.1V", "(tol 5V 0.2V 0.1V)"),
        ("a - b - c", "((a Sub b) Sub c)"),
        ("x + 1 prefer lower", "(prefer (x Add 1) lower)"),
        ("nets where a and b", "(where nets (a And b))"),
    ] {
        assert_eq!(show(&expr(source)), tree, "{source}");
    }
}

#[test]
fn relations_and_reasons() {
    let file = file("module M() {\n  v.voltage in 1V .. 2V because \"why\"\n  a = b\n}\n");
    let StmtKind::Module(m) = &file.stmts[0].kind else {
        panic!()
    };
    let [StmtKind::Relation(first), StmtKind::Relation(second)] =
        [&m.body.stmts()[0].kind, &m.body.stmts()[1].kind]
    else {
        panic!("{:?}", m.body)
    };
    assert_eq!(first.op, RelationOp::In);
    assert!(matches!(first.right.kind, ExprKind::Because { .. }));
    assert_eq!(second.op, RelationOp::Equal);
}

#[test]
fn expression_ids_are_dense_and_unique() {
    let file = file("let a = f(1, [2, x.y], \"{b} c\") + (3)\nlet c = match a { 1 => 2, _ => { d } }\n");
    let mut seen = vec![0u32; file.expr_count as usize];
    fn walk(e: &Expr, seen: &mut Vec<u32>) {
        seen[e.id.0 as usize] += 1;
        e.for_each_child(&mut |c| walk(c, seen));
    }
    for stmt in &file.stmts {
        if let StmtKind::Let(l) = &stmt.kind {
            walk(&l.value, &mut seen);
        }
    }
    assert!(seen.iter().all(|&n| n <= 1), "{seen:?}");
}

#[test]
fn strings_resolve_escapes() {
    let ExprKind::String(parts) = expr("\"a\\n{{b}} \\u{3a9} {x} \\\"\"").kind else {
        panic!()
    };
    assert!(matches!(&parts[0], StringPart::Text(t) if t == "a\n{b} Ω "));
    assert!(matches!(&parts[2], StringPart::Text(t) if t == " \""));
}

#[test]
fn broken_statements_are_marked_alone() {
    let parsed = parse(FileId(0), "let a = \nlet b = 2\n");
    let file = parsed.ast();
    assert_eq!(
        file.stmts.iter().map(|s| s.broken).collect::<Vec<_>>(),
        [true, false]
    );
}
