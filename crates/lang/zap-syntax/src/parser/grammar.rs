//! The grammar of spec section 3 as recursive descent, expressions by precedence climbing (section 3.1).

use super::Parser;
use crate::codes;
use crate::kind::SyntaxKind::{self, *};

/// Keywords that start a statement and nothing else: at the start of a line inside an open bracket they show that
/// the bracket was never closed.
const STATEMENT_KEYWORDS: &[SyntaxKind] = &[
    USE_KW,
    LET_KW,
    PORT_KW,
    NET_KW,
    CONNECT_KW,
    ASSERT_KW,
    WHEN_KW,
    DEFAULT_KW,
    OVERRIDE_KW,
    TRANSFORM_KW,
    MOVED_KW,
    GEN_KW,
    FN_KW,
    STRUCT_KW,
    ENUM_KW,
    INTERFACE_KW,
    CONNECTION_KW,
    MEANING_KW,
    TYPE_KW,
];

/// Operators that continue an expression: a line that starts with one was meant to go on.
const CONTINUATIONS: &[SyntaxKind] = &[
    PLUS, STAR, SLASH, AMP, PIPE, CARET, PLUS_MINUS, DOT2, EQ2, NEQ, LT, GT, THIN_ARROW, AND_KW, OR_KW,
    IN_KW, WHERE_KW, IS_KW, PREFER_KW, BECAUSE_KW,
];

pub(super) fn source_file(p: &mut Parser<'_>) {
    p.builder.start_node(rowan::SyntaxKind(SOURCE_FILE as u16));
    while !p.at(EOF) {
        statement(p);
        if p.at(R_BRACE) {
            p.error(codes::EXPECTED_STATEMENT, "`}` closes nothing");
            p.recovering = false;
            p.node(ERROR, Parser::bump);
        }
    }
    p.emit_until(p.tokens.len());
    p.finish();
}

// ---- lists and blocks -------------------------------------------------------------------------------------------

/// A bracketed list: `open`, elements separated by `,` (in braces also by `;` or a line end), the closing bracket.
fn items(p: &mut Parser<'_>, close: SyntaxKind, mut element: impl FnMut(&mut Parser<'_>)) {
    if p.recovering || !p.enter() {
        return;
    }
    let open = p.current_span();
    let braces = close == R_BRACE;
    p.bump();
    p.free_lines.push(!braces);
    let modes = (p.no_record, p.no_is);
    (p.no_record, p.no_is) = (false, false);
    let broken_off = |p: &Parser<'_>| {
        p.at_any(&[EOF, R_PAREN, R_BRACK, R_BRACE, STRING_MIDDLE, STRING_END])
            // `net: a` on a line of its own is an argument.
            || !braces && p.at_any(STATEMENT_KEYWORDS) && p.starts_line(p.pos) && p.nth(1) != COLON
    };
    let ends = |p: &Parser<'_>| {
        p.at(COMMA) || braces && (p.at(SEMI) || p.starts_line(p.pos)) || p.at(close) || broken_off(p)
    };
    loop {
        if p.at(close) {
            p.bump();
            break;
        }
        if broken_off(p) {
            p.unclosed(open);
            break;
        }
        let before = p.pos;
        p.begin = before;
        element(p);
        if !p.recovering && !ends(p) {
            let separator = if braces {
                "a line end, `,` or `}`"
            } else {
                "`,` or a closing bracket"
            };
            p.expected(codes::UNEXPECTED_TOKEN, separator);
        }
        if p.recovering && p.unclosed_at != Some(p.pos) {
            p.skip_until(ends);
        }
        p.recovering = false;
        if !p.eat(COMMA) && braces {
            p.eat(SEMI);
        }
        if p.pos == before {
            p.node(ERROR, Parser::bump);
        }
    }
    (p.no_record, p.no_is) = modes;
    p.free_lines.pop();
    p.depth -= 1;
}

/// `{ statements }`.
fn block(p: &mut Parser<'_>) {
    if !p.at(L_BRACE) || !p.same_line() {
        p.expected(codes::UNEXPECTED_TOKEN, "`{`");
        return;
    }
    if p.recovering || !p.enter() {
        return;
    }
    p.start(BLOCK);
    let open = p.current_span();
    p.bump();
    p.free_lines.push(false);
    p.with_modes(false, false, |p| {
        while !p.at_any(&[EOF, R_BRACE, STRING_MIDDLE, STRING_END]) {
            statement(p);
        }
    });
    p.free_lines.pop();
    p.depth -= 1;
    if !p.eat(R_BRACE) {
        p.unclosed(open);
    }
    p.finish();
}

// ---- statements ---------------------------------------------------------------------------------------------------

/// One statement and its end, with recovery; always makes progress.
fn statement(p: &mut Parser<'_>) {
    let before = p.pos;
    p.begin = before;
    if !p.eat(SEMI) {
        statement_inner(p);
        let ends = |p: &Parser<'_>| p.at(SEMI) || p.at(R_BRACE) || p.starts_line(p.pos);
        if !p.recovering && !p.at(EOF) && !ends(p) {
            p.expected(codes::UNEXPECTED_TOKEN, "the end of the statement");
        }
        if p.recovering {
            // The offending token itself may start the line.
            if p.pos == before && !p.at_any(&[EOF, R_BRACE]) {
                p.node(ERROR, Parser::bump);
            }
            p.skip_until(ends);
        }
        p.eat(SEMI);
    }
    if p.pos == before && !p.at_any(&[EOF, R_BRACE]) {
        p.node(ERROR, Parser::bump);
    }
}

fn statement_inner(p: &mut Parser<'_>) {
    let next_name = p.nth(1) == IDENT && !p.next_starts_line();
    match p.current() {
        USE_KW => p.attached(USE, use_tree),
        PORT_KW => port(p),
        NET_KW => net(p),
        LET_KW => let_statement(p),
        CONNECT_KW => p.attached(CONNECT, connect),
        ASSERT_KW => p.attached(ASSERT, |p| {
            p.bump();
            expr(p);
        }),
        WHEN_KW => p.attached(WHEN, |p| {
            p.bump();
            condition(p, 1);
            block(p);
        }),
        WITH_KW => p.attached(WITH, |p| {
            p.bump();
            name(p);
            p.expect(COLON, "`:`");
            condition(p, 1);
            if p.at(L_BRACE) && p.same_line() {
                block(p);
            }
        }),
        DEFAULT_KW => p.attached(DEFAULT, |p| {
            p.bump();
            postfix(p);
            if p.same_line() && p.eat(WHERE_KW) {
                expr(p);
            }
        }),
        OVERRIDE_KW => override_statement(p),
        TRANSFORM_KW => p.attached(TRANSFORM, |p| {
            p.bump();
            condition(p, 2);
            p.expect(COLON, "`:` and the function");
            expr(p);
        }),
        MOVED_KW => p.attached(MOVED, |p| {
            p.bump();
            p.with_modes(true, false, postfix);
            p.expect(THIN_ARROW, "`->`");
            postfix(p);
        }),
        GEN_KW => p.attached(GEN, |p| {
            p.bump();
            block(p);
        }),
        IF_KW => if_statement(p),
        FOR_KW => p.attached(FOR, |p| {
            p.bump();
            loop {
                binding(p);
                if p.recovering || !p.eat(COMMA) {
                    break;
                }
            }
            block(p);
        }),
        FN_KW => p.attached(FN, function),
        STRUCT_KW => p.attached(STRUCT, struct_declaration),
        ENUM_KW => p.attached(ENUM, enum_declaration),
        INTERFACE_KW => p.attached(INTERFACE, |p| {
            p.bump();
            name(p);
            if p.at(L_PAREN) {
                params(p);
            }
            member_list(p);
        }),
        CONNECTION_KW => p.attached(CONNECTION, |p| {
            p.bump();
            name(p);
            if p.eat(COLON) {
                name(p);
            }
            member_list(p);
        }),
        MEANING_KW => p.attached(MEANING, meaning),
        TYPE_KW => p.attached(TYPE_ALIAS, |p| {
            p.bump();
            name(p);
            generics(p);
            p.expect(EQ, "`=`");
            type_(p);
        }),
        IDENT if word_statement(p, next_name) => {}
        IDENT if next_name => p.attached(MODULE, module),
        IDENT if p.nth(1) == COLON && !p.next_starts_line() => p.attached(ENTRY, |p| {
            p.bump();
            p.bump();
            expr(p);
        }),
        EOF | R_BRACE => {}
        kind if CONTINUATIONS.contains(&kind) => p.error(
            codes::EXPECTED_EXPRESSION,
            "a line cannot start with an operator; the line before has to end with it",
        ),
        kind if starts_expression(kind) => expression_statement(p),
        _ => p.expected(codes::EXPECTED_STATEMENT, "a statement"),
    }
}

/// The statements that start with a contextual word; false if the word is an ordinary name here.
fn word_statement(p: &mut Parser<'_>, next_name: bool) -> bool {
    let next = if p.next_starts_line() { EOF } else { p.nth(1) };
    match p.text_at(p.pos) {
        "fact" if next == L_PAREN && p.nth(4) == STRUCT_KW => p.attached(STRUCT, |p| {
            p.node(FACT_MARKER, |p| {
                p.bump();
                p.bump();
                name(p);
                p.expect(R_PAREN, "`)`");
            });
            struct_declaration(p);
        }),
        "sealed" if next == LET_KW => let_statement(p),
        "out" if next_name && p.nth(2) == COLON => p.attached(OUT, |p| {
            p.bump();
            name(p);
            p.expect(COLON, "`:`");
            type_(p);
            title(p);
            initializer(p);
        }),
        "exclusive" if next == L_BRACK => p.attached(EXCLUSIVE, |p| {
            p.bump();
            items(p, R_BRACK, meaning_ref);
        }),
        "pairs" if next_name => p.attached(PAIRS, |p| {
            p.bump();
            loop {
                p.node(PAIR, |p| {
                    name(p);
                    p.expect(BI_ARROW, "`<->`");
                    name(p);
                });
                // In the body of a meaning a comma may also separate members.
                if p.recovering || !(p.at(COMMA) && p.nth(1) == IDENT && p.nth(2) == BI_ARROW) {
                    break;
                }
                p.bump();
            }
        }),
        "dim" if next_name => p.attached(DIM, |p| {
            p.bump();
            name(p);
            initializer(p);
        }),
        "unit" if next_name || next == PERCENT => p.attached(UNIT, |p| {
            p.bump();
            p.bump();
            if p.eat(COLON) {
                type_(p);
            }
            p.expect(EQ, "`=`");
            expr(p);
            while !p.recovering && p.same_line() && (p.at_word("offset") || p.at_word("prefixes")) {
                p.node(UNIT_CLAUSE, |p| {
                    let prefixes = p.at_word("prefixes");
                    p.bump();
                    if prefixes { name(p) } else { expr(p) }
                });
            }
        }),
        "prefixes" if next_name => p.attached(PREFIXES, |p| {
            p.bump();
            name(p);
            p.expect(EQ, "`=`");
            expr(p);
        }),
        "kind" if next_name => p.attached(KIND_DECL, |p| {
            p.bump();
            name(p);
            p.expect(COLON, "`:`");
            loop {
                p.node(KIND_PROPERTY, |p| {
                    label(p);
                    p.expect(COLON, "`:`");
                    expr(p);
                });
                if p.recovering || !p.eat(COMMA) {
                    break;
                }
            }
        }),
        "extern" if next_name || next == FN_KW => p.attached(EXTERN, |p| {
            p.bump();
            if p.at(FN_KW) {
                p.node(FN, function);
                p.node(FROM_CLAUSE, |p| {
                    if p.at_word("from") {
                        p.bump();
                        expr(p);
                    } else {
                        p.expected(codes::UNEXPECTED_TOKEN, "`from` and where the function is");
                    }
                });
            } else {
                p.node(MODULE, module);
            }
        }),
        _ => return false,
    }
    true
}

fn expression_statement(p: &mut Parser<'_>) {
    let start = p.checkpoint_attached();
    expr(p);
    let kind = if !p.recovering && p.at(EQ) && p.same_line() {
        p.bump();
        expr(p);
        RELATION
    } else {
        EXPR_STMT
    };
    p.start_at(start, kind);
    p.finish();
}

fn if_statement(p: &mut Parser<'_>) {
    let start = p.checkpoint_attached();
    p.bump();
    condition(p, 1);
    if p.at(THEN_KW) {
        p.start_at(start, EXPR_STMT);
        p.start_at(start, IF_EXPR);
        if_branches(p);
        p.finish();
    } else {
        p.start_at(start, IF);
        block(p);
        if !p.recovering && p.eat(ELSE_KW) {
            if p.at(IF_KW) {
                // A chain nests one level per `else if`.
                if p.enter() {
                    if_statement(p);
                    p.depth -= 1;
                }
            } else {
                block(p);
            }
        }
    }
    p.finish();
}

fn use_tree(p: &mut Parser<'_>) {
    p.bump();
    let relative = p.at_any(&[DOT, DOT2]);
    if p.eat(DOT) {
        p.expect(SLASH, "`/`");
    } else {
        while p.eat(DOT2) {
            p.expect(SLASH, "`/`");
        }
    }
    name(p);
    while relative && !p.recovering && p.eat(SLASH) {
        name(p);
    }
    while !p.recovering && p.eat(COLON2) {
        if p.eat(STAR) {
            return;
        }
        if p.at(L_BRACE) {
            p.node(USE_LIST, |p| items(p, R_BRACE, name));
            return;
        }
        name(p);
    }
}

fn module(p: &mut Parser<'_>) {
    name(p);
    name(p);
    let table = p.at(COLON) && p.same_line();
    if table {
        p.bump();
        name(p);
    }
    if p.at(L_PAREN) && p.same_line() {
        params(p);
    }
    for (word, kind) in [("extends", EXTENDS_CLAUSE), ("for", FOR_CLAUSE)] {
        if p.same_line() && (p.at_word(word) || word == "for" && p.at(FOR_KW)) {
            p.node(kind, |p| {
                p.bump();
                p.with_modes(true, false, postfix);
            });
        }
    }
    if p.at(THIN_ARROW) && p.same_line() {
        p.node(FACETS_CLAUSE, |p| {
            p.bump();
            if p.at(L_BRACK) {
                items(p, R_BRACK, name);
            } else {
                p.expected(codes::UNEXPECTED_TOKEN, "`[` and the facets");
            }
        });
    }
    if p.same_line() && p.at_word("through") {
        p.node(THROUGH_CLAUSE, |p| {
            p.bump();
            name(p);
            p.expect(THIN_ARROW, "`->` and the port a chain leaves by");
            name(p);
        });
    }
    title(p);
    if p.at(IS_KW) && p.same_line() {
        p.node(IS_CLAUSE, |p| {
            p.bump();
            meanings(p);
        });
    }
    if p.same_line() && p.at_word("from") {
        p.node(FROM_CLAUSE, |p| {
            p.bump();
            p.with_modes(true, false, postfix);
        });
    }
    if p.at(EQ) {
        initializer(p);
    } else if p.at(L_BRACE) && p.same_line() {
        if table {
            p.node(TABLE, |p| items(p, R_BRACE, table_item))
        } else {
            block(p)
        }
    }
}

/// `pin.vin = "Input"` or a statement, which the checker rejects.
fn table_item(p: &mut Parser<'_>) {
    let mut end = p.pos;
    if p.at(STRING) || p.current().is_word() {
        while p.kind_at(end) != STRING
            && p.kind_at(p.after(end, 1)) == DOT
            && p.kind_at(p.after(end, 2)).is_word()
        {
            end = p.after(end, 2);
        }
        if p.kind_at(p.after(end, 1)) == EQ {
            p.attached(TEXT_ENTRY, |p| {
                p.node(TEXT_KEY, |p| {
                    while p.pos <= end {
                        p.bump();
                    }
                });
                p.bump();
                expr(p);
            });
            return;
        }
    }
    statement_inner(p);
}

fn function(p: &mut Parser<'_>) {
    p.bump();
    name(p);
    generics(p);
    if p.at(L_PAREN) {
        params(p);
    } else {
        p.expected(codes::UNEXPECTED_TOKEN, "`(` and the parameters");
    }
    if p.at(THIN_ARROW) && p.same_line() {
        p.node(RET_TYPE, |p| {
            p.bump();
            type_(p);
        });
    }
    if p.at(L_BRACE) && p.same_line() {
        block(p);
    }
}

fn params(p: &mut Parser<'_>) {
    p.node(PARAM_LIST, |p| items(p, R_PAREN, |p| p.attached(PARAM, param)));
}

fn param(p: &mut Parser<'_>) {
    while (p.at_word("ambient") || p.at_word("resolved") || p.at_word("key"))
        && (p.nth(1).is_word() || p.nth(1) == DOT2)
    {
        p.bump();
    }
    p.eat(DOT2);
    typed_label(p);
}

/// `label: type (= default)?`.
fn typed_label(p: &mut Parser<'_>) {
    label(p);
    p.expect(COLON, "`:` and a type");
    type_(p);
    initializer(p);
}

fn generics(p: &mut Parser<'_>) {
    if p.at(LT) {
        p.node(GENERICS, |p| items(p, GT, name));
    }
}

fn field_list(p: &mut Parser<'_>) {
    if p.at(L_BRACE) && p.same_line() {
        p.node(FIELD_LIST, |p| {
            items(p, R_BRACE, |p| p.attached(FIELD_DEF, typed_label));
        });
    } else {
        p.expected(codes::UNEXPECTED_TOKEN, "`{` and the fields");
    }
}

fn struct_declaration(p: &mut Parser<'_>) {
    p.bump();
    name(p);
    generics(p);
    field_list(p);
}

fn enum_declaration(p: &mut Parser<'_>) {
    p.bump();
    name(p);
    generics(p);
    if !p.at(L_BRACE) || !p.same_line() {
        p.expected(codes::UNEXPECTED_TOKEN, "`{` and the variants");
        return;
    }
    p.node(VARIANT_LIST, |p| {
        items(p, R_BRACE, |p| {
            p.attached(VARIANT, |p| {
                name(p);
                if p.at(L_PAREN) {
                    p.node(PARAM_LIST, |p| {
                        items(p, R_PAREN, |p| {
                            let named = p.current().is_word() && p.nth(1) == COLON;
                            p.attached(PARAM, if named { param } else { type_ });
                        });
                    });
                } else if p.at(L_BRACE) && p.same_line() {
                    field_list(p);
                }
            });
        });
    });
}

fn member_list(p: &mut Parser<'_>) {
    if !p.at(L_BRACE) || !p.same_line() {
        p.expected(codes::UNEXPECTED_TOKEN, "`{` and the members");
        return;
    }
    p.node(MEMBER_LIST, |p| {
        items(p, R_BRACE, |p| {
            let marked = ["field", "across", "through"].iter().any(|w| p.at_word(w)) && p.nth(1) == IDENT;
            if p.at(NET_KW) {
                net(p);
            } else if marked || p.at(IDENT) && p.nth(1) == COLON {
                p.attached(MEMBER_DEF, |p| {
                    if marked {
                        p.bump();
                    }
                    name(p);
                    p.expect(COLON, "`:` and a type");
                    type_(p);
                    attachments(p);
                    initializer(p);
                });
            } else if starts_expression(p.current()) {
                expression_statement(p);
            } else {
                p.expected(codes::EXPECTED_STATEMENT, "a member");
            }
        });
    });
}

fn meaning(p: &mut Parser<'_>) {
    p.bump();
    name(p);
    if p.at(L_PAREN) {
        params(p);
    }
    if p.same_line() && p.eat(COLON) {
        meanings(p);
    }
    title(p);
    initializer(p);
    if p.at(L_BRACE) && p.same_line() {
        meaning_body(p);
    }
}

fn meaning_body(p: &mut Parser<'_>) {
    p.node(MEANING_BODY, |p| {
        items(p, R_BRACE, |p| {
            if p.at(IDENT) && p.nth(1) == COLON {
                p.attached(MEANING_MEMBER, |p| {
                    p.bump();
                    p.bump();
                    meanings(p);
                    if p.at(L_BRACE) && p.same_line() {
                        meaning_body(p);
                    }
                });
            } else {
                statement_inner(p);
            }
        });
    });
}

fn meanings(p: &mut Parser<'_>) {
    p.node(MEANINGS, |p| {
        meaning_ref(p);
        while !p.recovering && p.same_line() && p.eat(PLUS) {
            meaning_ref(p);
        }
    });
}

fn meaning_ref(p: &mut Parser<'_>) {
    p.node(MEANING_REF, |p| {
        path(p);
        if p.at(L_PAREN) && p.glued() {
            args(p);
        }
        while !p.recovering && p.at(DOT) && p.nth(1) == IDENT {
            p.bump();
            p.bump();
        }
    });
}

fn title(p: &mut Parser<'_>) {
    if p.same_line() && p.at_word("title") {
        p.node(TITLE_CLAUSE, |p| {
            p.bump();
            p.with_modes(true, true, expr);
        });
    }
}

/// `is ..`, `can [..]` and `title ..` in any order.
fn attachments(p: &mut Parser<'_>) {
    while !p.recovering && p.same_line() {
        match p.current() {
            IS_KW => p.node(IS_CLAUSE, |p| {
                p.bump();
                meanings(p);
            }),
            CAN_KW => p.node(CAN_CLAUSE, |p| {
                p.bump();
                if p.at(L_BRACK) {
                    items(p, R_BRACK, meaning_ref);
                } else {
                    p.expected(codes::UNEXPECTED_TOKEN, "`[` and what the pin can be");
                }
            }),
            _ if p.at_word("title") => title(p),
            _ => break,
        }
    }
}

fn port(p: &mut Parser<'_>) {
    if p.nth(1) == DOT2 {
        p.attached(PORT_ALL, |p| {
            p.bump();
            p.bump();
            expr(p);
        });
        return;
    }
    p.attached(PORT, |p| {
        p.bump();
        name(p);
        p.expect(COLON, "`:` and a type");
        type_(p);
        attachments(p);
        if !p.recovering && p.same_line() && p.eat(EQ) {
            p.expect(NC_KW, "`nc`");
        }
        if p.at(L_BRACE) && p.same_line() {
            record(p);
        }
    });
}

fn net(p: &mut Parser<'_>) {
    p.attached(NET, |p| {
        p.bump();
        name(p);
        if p.same_line() && p.eat(COLON) {
            type_(p);
        }
        attachments(p);
        if p.at(L_BRACE) && p.same_line() {
            record(p);
        }
    });
}

fn let_statement(p: &mut Parser<'_>) {
    p.attached(LET, |p| {
        if p.at_word("sealed") {
            p.bump();
        }
        p.bump();
        pattern(p);
        if p.same_line() && p.eat(COLON) {
            type_(p);
        }
        p.expect(EQ, "`=` and a value");
        expr(p);
    });
}

/// `= expr`, if it is there.
fn initializer(p: &mut Parser<'_>) {
    if !p.recovering && p.at(EQ) && p.same_line() {
        p.bump();
        expr(p);
    }
}

/// `connect a, b, ..`, or a chain `connect a -> r -> b`.
fn connect(p: &mut Parser<'_>) {
    p.bump();
    expr(p);
    if !p.recovering && p.at(THIN_ARROW) && p.same_line() {
        while !p.recovering && p.at(THIN_ARROW) && p.same_line() {
            p.bump();
            expr(p);
        }
        if !p.recovering && p.at(COMMA) {
            p.expected(
                codes::UNEXPECTED_TOKEN,
                "`->` or the end of the chain: a statement is a list with `,` or a chain with `->`",
            );
        }
        return;
    }
    if !p.at(COMMA) {
        p.expected(codes::UNEXPECTED_TOKEN, "`,` or `->` and a second operand");
    }
    while !p.recovering && p.eat(COMMA) {
        expr(p);
    }
    if !p.recovering && p.at(THIN_ARROW) && p.same_line() {
        p.expected(
            codes::UNEXPECTED_TOKEN,
            "`,` or the end of the list: a statement is a list with `,` or a chain with `->`",
        );
    }
}

fn override_statement(p: &mut Parser<'_>) {
    if p.nth(1) == IDENT && p.nth(2) == L_PAREN && p.text_at(p.after(p.pos, 1)) == "disconnect" {
        p.attached(DISCONNECT, |p| {
            p.bump();
            p.bump();
            args(p);
        });
        return;
    }
    p.attached(OVERRIDE, |p| {
        p.bump();
        condition(p, 2);
        if p.at(EQ) {
            initializer(p);
        } else if p.at(L_BRACE) && p.same_line() {
            record(p);
        } else {
            p.expected(
                codes::UNEXPECTED_TOKEN,
                "`{` and the new values, or `=` and a module",
            );
        }
    });
}

fn binding(p: &mut Parser<'_>) {
    p.node(BINDING, |p| {
        pattern(p);
        p.expect(IN_KW, "`in`");
        condition(p, 3);
        if p.same_line() && p.eat(WHERE_KW) {
            condition(p, 3);
        }
    });
}

// ---- names and types -----------------------------------------------------------------------------------------------

/// A name: no hard keyword.
fn name(p: &mut Parser<'_>) {
    if p.recovering || !p.eat(IDENT) {
        p.expected(codes::EXPECTED_IDENT, "a name");
    }
}

/// A name, or any word directly before `:`.
fn label(p: &mut Parser<'_>) {
    if !p.recovering && p.current().is_word() && p.nth(1) == COLON {
        p.bump();
    } else {
        name(p);
    }
}

/// `a::b::c`.
fn path(p: &mut Parser<'_>) {
    name(p);
    while !p.recovering && p.at(COLON2) {
        p.bump();
        name(p);
    }
}

fn type_(p: &mut Parser<'_>) {
    if p.recovering {
        return;
    }
    match p.current() {
        L_BRACK => p.node(LIST_TYPE, |p| {
            bracketed(p, R_BRACK, |p| {
                type_(p);
                if p.eat(SEMI) {
                    expr(p);
                }
            });
        }),
        L_BRACE => p.node(MAP_TYPE, |p| {
            bracketed(p, R_BRACE, |p| {
                if p.at(L_BRACK) || p.at(IDENT) && p.nth(1) == L_PAREN {
                    expr(p);
                } else {
                    type_(p);
                }
                p.expect(COLON, "`:` and the type of the elements");
                type_(p);
            });
        }),
        L_PAREN => {
            let start = p.checkpoint();
            p.start_at(start, TUPLE_TYPE);
            items(p, R_PAREN, type_);
            p.finish();
            if !p.recovering && p.at(THIN_ARROW) && p.same_line() {
                p.start_at(start, FN_TYPE);
                p.bump();
                type_(p);
                p.finish();
            }
        }
        IDENT if p.text_at(p.pos) == "module" && p.kind_at(p.pos + 1) == L_PAREN => {
            p.node(MODULE_TYPE, |p| {
                p.bump();
                items(p, R_PAREN, |p| p.node(SIGNATURE_PART, signature_part));
            })
        }
        IDENT => p.node(PATH_TYPE, |p| {
            path(p);
            if p.at(LT) && p.glued() {
                p.node(TYPE_ARGS, |p| items(p, GT, type_));
            }
            if p.at(L_PAREN) && p.glued() {
                args(p);
            }
        }),
        _ => p.expected(codes::EXPECTED_TYPE, "a type"),
    }
}

fn signature_part(p: &mut Parser<'_>) {
    name(p);
    p.expect(COLON, "`:`");
    if p.at(L_BRACK) {
        items(p, R_BRACK, |p| {
            p.node(SIGNATURE_ITEM, |p| {
                name(p);
                if p.eat(COLON) {
                    type_(p);
                }
            });
        });
    } else {
        name(p);
    }
}

/// Brackets around one thing.
fn bracketed(p: &mut Parser<'_>, close: SyntaxKind, content: impl FnOnce(&mut Parser<'_>)) {
    if !p.enter() {
        return;
    }
    let open = p.current_span();
    p.bump();
    p.free_lines.push(true);
    p.with_modes(false, false, content);
    p.free_lines.pop();
    p.depth -= 1;
    if p.recovering {
        return;
    }
    if !p.eat(close) {
        if p.at(EOF) {
            p.unclosed(open);
        } else {
            p.expected(codes::UNEXPECTED_TOKEN, "the closing bracket");
        }
    }
}

// ---- patterns --------------------------------------------------------------------------------------------------------

fn pattern(p: &mut Parser<'_>) {
    let start = p.checkpoint();
    pattern_atom(p);
    if !p.recovering && p.at(PIPE) {
        p.start_at(start, OR_PAT);
        while !p.recovering && p.eat(PIPE) {
            pattern_atom(p);
        }
        p.finish();
    }
}

fn pattern_atom(p: &mut Parser<'_>) {
    if p.recovering {
        return;
    }
    match p.current() {
        IDENT if p.text_at(p.pos) == "_" => p.node(WILDCARD_PAT, Parser::bump),
        DOT2 => p.node(REST_PAT, Parser::bump),
        MINUS | NUMBER | QUANTITY | DATE | STRING | TRUE_KW | FALSE_KW => p.node(LITERAL_PAT, |p| {
            if p.eat(MINUS) && !p.at_any(&[NUMBER, QUANTITY]) {
                p.expected(codes::EXPECTED_EXPRESSION, "a number");
            } else {
                p.bump();
            }
        }),
        L_PAREN => p.node(TUPLE_PAT, |p| items(p, R_PAREN, pattern)),
        IDENT => {
            let start = p.checkpoint();
            path(p);
            let kind = if p.at(L_PAREN) && p.glued() {
                items(p, R_PAREN, |p| {
                    p.node(PAT_FIELD, |p| {
                        if p.at(IDENT) && p.nth(1) == COLON {
                            p.bump();
                            p.bump();
                        }
                        pattern(p);
                    });
                });
                CALL_PAT
            } else if p.at(L_BRACE) && p.same_line() && !p.no_record {
                items(p, R_BRACE, |p| {
                    if p.at(DOT2) {
                        p.node(REST_PAT, Parser::bump);
                        return;
                    }
                    p.node(PAT_FIELD, |p| {
                        name(p);
                        if p.eat(COLON) {
                            pattern(p);
                        }
                    });
                });
                RECORD_PAT
            } else {
                if p.at(L_BRACK) && p.glued() {
                    p.node(INDEX_LIST, |p| items(p, R_BRACK, expr));
                }
                NAME_PAT
            };
            p.start_at(start, kind);
            p.finish();
        }
        _ => p.expected(codes::EXPECTED_IDENT, "a name or a pattern"),
    }
}

// ---- expressions -----------------------------------------------------------------------------------------------------

fn starts_expression(kind: SyntaxKind) -> bool {
    kind == IDENT
        || matches!(
            kind,
            NUMBER
                | QUANTITY
                | DATE
                | STRING
                | STRING_START
                | TRUE_KW
                | FALSE_KW
                | NC_KW
                | HASH
                | L_PAREN
                | L_BRACK
        )
        || matches!(
            kind,
            L_BRACE | IF_KW | MATCH_KW | NOT_KW | IS_KW | MINUS | GTE | LTE
        )
}

fn expr(p: &mut Parser<'_>) {
    binary(p, 1);
}

/// An expression of at least `level` in front of a block.
fn condition(p: &mut Parser<'_>, level: u8) {
    let no_is = p.no_is;
    p.with_modes(true, no_is, |p| binary(p, level));
}

/// The level of the infix operator `kind` in the table of spec section 3.1.
fn infix_level(kind: SyntaxKind) -> Option<u8> {
    Some(match kind {
        PREFER_KW | BECAUSE_KW => 1,
        WHERE_KW => 2,
        OR_KW => 3,
        AND_KW => 4,
        EQ2 | NEQ | LT | LTE | GT | GTE | IN_KW | IS_KW => 6,
        PIPE => 7,
        DOT2 => 8,
        PLUS_MINUS => 9,
        PLUS | MINUS => 10,
        STAR | SLASH | AMP => 11,
        CARET => 13,
        _ => return None,
    })
}

/// Parses operators of `min` and higher levels.
fn binary(p: &mut Parser<'_>, min: u8) {
    if p.recovering {
        return;
    }
    let start = p.checkpoint();
    match p.current() {
        NOT_KW if min <= 5 => prefix(p, 5),
        GTE | LTE if min <= 8 => prefix(p, 9),
        MINUS if min <= 12 => prefix(p, 12),
        IS_KW if min <= 6 => p.node(IS_EXPR, |p| {
            p.bump();
            meanings(p);
        }),
        _ => postfix(p),
    }
    // Operators that do not associate lower the level that may follow.
    let mut max = 13;
    while !p.recovering && p.same_line() {
        let operator = p.current();
        let Some(level) = infix_level(operator).filter(|l| (min..=max).contains(l)) else {
            break;
        };
        if operator == IS_KW && p.no_is {
            break;
        }
        if matches!(operator, PLUS | MINUS) && at_tolerance_sign(p) {
            p.start_at(start, TOLERANCE_EXPR);
            p.bump();
            p.bump();
            if at_tolerance_sign(p) && p.same_line() {
                p.bump();
                p.bump();
            } else {
                p.expected(
                    codes::UNEXPECTED_TOKEN,
                    "the other side of the tolerance (`+5% -10%`)",
                );
            }
            p.finish();
            max = 8;
            continue;
        }
        let kind = match operator {
            PREFER_KW => PREFER_EXPR,
            BECAUSE_KW => BECAUSE_EXPR,
            WHERE_KW => WHERE_EXPR,
            IS_KW => IS_EXPR,
            _ => BINARY_EXPR,
        };
        p.start_at(start, kind);
        p.bump();
        match operator {
            IS_KW => meanings(p),
            CARET => binary(p, 12),
            _ => binary(p, level + 1),
        }
        p.finish();
        if matches!(level, 6 | 8 | 9) {
            max = level - 1;
        }
    }
}

/// `+5%` in `10kΩ +5% -10%`: white space before the sign, none after it, then a quantity.
fn at_tolerance_sign(p: &Parser<'_>) -> bool {
    p.at_any(&[PLUS, MINUS]) && !p.glued() && p.kind_at(p.pos + 1) == QUANTITY
}

fn prefix(p: &mut Parser<'_>, operand: u8) {
    if !p.enter() {
        return;
    }
    p.node(PREFIX_EXPR, |p| {
        p.bump();
        binary(p, operand);
    });
    p.depth -= 1;
}

fn postfix(p: &mut Parser<'_>) {
    if p.recovering {
        return;
    }
    let start = p.checkpoint();
    let mut base = primary(p);
    while !p.recovering {
        base = match p.current() {
            // A line may start with `.member`.
            DOT if p.nth(1).is_word() => {
                p.start_at(start, MEMBER_EXPR);
                p.bump();
                p.bump();
                MEMBER_EXPR
            }
            _ if !p.same_line() => break,
            L_PAREN if p.glued() => {
                p.start_at(start, CALL_EXPR);
                args(p);
                CALL_EXPR
            }
            L_BRACK if p.glued() => {
                p.start_at(start, INDEX_EXPR);
                p.node(INDEX_LIST, |p| items(p, R_BRACK, expr_or_star));
                INDEX_EXPR
            }
            HASH => {
                p.start_at(start, FACT_EXPR);
                fact_id(p);
                FACT_EXPR
            }
            WITH_KW if p.nth(1) == L_BRACE => {
                p.start_at(start, WITH_EXPR);
                p.bump();
                record(p);
                WITH_EXPR
            }
            L_BRACE if !p.no_record && matches!(base, NAME_EXPR | CALL_EXPR) => {
                p.start_at(start, RECORD_EXPR);
                record(p);
                RECORD_EXPR
            }
            IDENT if base == NAME_EXPR && p.at_word("of") && p.nth(1) == IDENT => {
                p.start_at(start, OF_EXPR);
                p.bump();
                postfix(p);
                OF_EXPR
            }
            _ => break,
        };
        p.finish();
    }
}

fn expr_or_star(p: &mut Parser<'_>) {
    if p.at(STAR) && matches!(p.nth(1), R_PAREN | R_BRACK | COMMA) {
        p.node(WILDCARD_EXPR, Parser::bump);
    } else {
        expr(p);
    }
}

fn args(p: &mut Parser<'_>) {
    p.node(ARG_LIST, |p| {
        items(p, R_PAREN, |p| {
            p.attached(ARG, |p| {
                if p.current().is_word() && p.nth(1) == COLON {
                    p.bump();
                    p.bump();
                }
                expr_or_star(p);
            });
        });
    });
}

fn record(p: &mut Parser<'_>) {
    p.node(RECORD, |p| {
        items(p, R_BRACE, |p| p.attached(RECORD_ENTRY, record_entry))
    });
}

fn record_entry(p: &mut Parser<'_>) {
    if p.eat(DOT2) {
        expr(p);
        return;
    }
    if p.current().is_word() && p.nth(1) == COLON {
        // `a: x`: the key stays a plain word; `_: nc` too.
        p.bump();
        p.bump();
        expr(p);
        return;
    }
    let keyword = p.current().is_keyword() && !p.at_any(&[TRUE_KW, FALSE_KW, NC_KW]);
    if keyword && matches!(p.nth(1), COMMA | SEMI | R_BRACE) {
        p.bump();
        return;
    }
    expr(p);
    if !p.recovering && p.at_any(&[COLON, EQ]) {
        p.bump();
        expr(p);
    }
}

/// `#name`, `#facet::name`, `#fn@site(key: value)`.
fn fact_id(p: &mut Parser<'_>) {
    p.bump();
    path(p);
    if p.recovering || !p.eat(AT) {
        return;
    }
    match p.current() {
        STRING => p.node(LITERAL, Parser::bump),
        L_BRACK => p.node(LIST_EXPR, |p| items(p, R_BRACK, expr)),
        _ => {
            let start = p.checkpoint();
            p.node(NAME_EXPR, name);
            while !p.recovering && p.glued() {
                match p.current() {
                    DOT => {
                        p.start_at(start, MEMBER_EXPR);
                        p.bump();
                        name(p);
                    }
                    L_BRACK => {
                        p.start_at(start, INDEX_EXPR);
                        p.node(INDEX_LIST, |p| items(p, R_BRACK, expr));
                    }
                    _ => break,
                }
                p.finish();
            }
        }
    }
    if !p.recovering && p.at(L_PAREN) && p.glued() {
        args(p);
    }
}

/// Parses a primary expression and returns its node kind.
fn primary(p: &mut Parser<'_>) -> SyntaxKind {
    let start = p.checkpoint();
    let kind = match p.current() {
        NUMBER | QUANTITY | DATE | STRING | TRUE_KW | FALSE_KW | NC_KW => {
            p.bump();
            LITERAL
        }
        STRING_START => {
            string(p);
            STRING_EXPR
        }
        HASH => {
            fact_id(p);
            FACT_EXPR
        }
        L_PAREN if closes_before_arrow(p) => {
            p.node(LAMBDA_PARAMS, |p| {
                items(p, R_PAREN, |p| {
                    p.node(LAMBDA_PARAM, |p| {
                        name(p);
                        if p.eat(COLON) {
                            type_(p);
                        }
                    });
                });
            });
            p.with_modes(false, false, arrow);
            LAMBDA
        }
        L_PAREN => {
            let mut count = 0;
            items(p, R_PAREN, |p| {
                expr(p);
                count += 1;
            });
            if count == 1 { PAREN_EXPR } else { TUPLE_EXPR }
        }
        L_BRACK => {
            items(p, R_BRACK, expr);
            LIST_EXPR
        }
        L_BRACE => {
            record(p);
            return RECORD;
        }
        IF_KW => {
            p.bump();
            binary(p, 1);
            if_branches(p);
            IF_EXPR
        }
        MATCH_KW => {
            p.bump();
            condition(p, 1);
            if p.at(L_BRACE) && p.same_line() {
                p.node(ARM_LIST, |p| {
                    items(p, R_BRACE, |p| {
                        p.attached(ARM, |p| {
                            pattern(p);
                            arrow(p);
                        });
                    });
                });
            } else {
                p.expected(codes::UNEXPECTED_TOKEN, "`{` and the arms");
            }
            MATCH_EXPR
        }
        IDENT if p.at_word("sketch") && p.nth(1) == L_BRACE && !p.no_record => {
            p.bump();
            block(p);
            SKETCH_EXPR
        }
        IDENT => {
            path(p);
            NAME_EXPR
        }
        _ => {
            p.expected(codes::EXPECTED_EXPRESSION, "an expression");
            return ERROR;
        }
    };
    p.start_at(start, kind);
    p.finish();
    kind
}

fn string(p: &mut Parser<'_>) {
    p.free_lines.push(true);
    p.with_modes(false, false, |p| {
        loop {
            p.bump();
            expr(p);
            let ends = |p: &Parser<'_>| p.at_any(&[STRING_MIDDLE, STRING_END]);
            if !p.recovering && !ends(p) {
                p.expected(codes::UNEXPECTED_TOKEN, "`}`");
            }
            if p.recovering {
                p.skip_until(ends);
            }
            if !p.at(STRING_MIDDLE) {
                break;
            }
        }
    });
    p.free_lines.pop();
    p.eat(STRING_END);
}

fn closes_before_arrow(p: &Parser<'_>) -> bool {
    p.partners
        .get(p.pos)
        .copied()
        .flatten()
        .is_some_and(|close| p.kind_at(p.after(close as usize, 1)) == FAT_ARROW)
}

/// `=> expr` or `=> { .. }`.
fn arrow(p: &mut Parser<'_>) {
    p.expect(FAT_ARROW, "`=>`");
    if p.at(L_BRACE) { block(p) } else { expr(p) }
}

/// `then a else b`; both may stand on lines of their own.
fn if_branches(p: &mut Parser<'_>) {
    if !p.enter() {
        return;
    }
    p.expect(THEN_KW, "`then`");
    expr(p);
    p.expect(ELSE_KW, "`else`");
    expr(p);
    p.depth -= 1;
}
