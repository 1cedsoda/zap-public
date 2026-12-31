//! From the lossless tree to [`ast`]: one pass that numbers the expressions in order.

use zap_base::diag::{FileId, Span};

use super::ast::*;
use super::kind::SyntaxKind::{self, *};
use super::kind::{SyntaxNode, SyntaxToken};
use super::lexer::{clamp, number_len};
use super::{NodePtr, Parse, span};

/// The owned tree of a parsed file.
pub fn lower(parse: &Parse) -> File {
    let mut l = Lower {
        file: parse.file(),
        next: 0,
        problems: parse
            .diagnostics()
            .iter()
            .map(|d| (d.span.start, false))
            .collect(),
    };
    let stmts = l.stmts(&parse.syntax());
    File {
        file: l.file,
        stmts,
        expr_count: l.next,
    }
}

struct Lower {
    file: FileId,
    next: u32,
    /// Where the syntax errors are, and whether an inner statement has taken one already.
    problems: Vec<(u32, bool)>,
}

fn is_expr(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        LITERAL
            | STRING_EXPR
            | NAME_EXPR
            | PAREN_EXPR
            | TUPLE_EXPR
            | LIST_EXPR
            | RECORD
            | RECORD_EXPR
            | CALL_EXPR
            | INDEX_EXPR
            | MEMBER_EXPR
            | WITH_EXPR
            | FACT_EXPR
            | OF_EXPR
            | PREFIX_EXPR
            | BINARY_EXPR
            | TOLERANCE_EXPR
            | PREFER_EXPR
            | BECAUSE_EXPR
            | WHERE_EXPR
            | IS_EXPR
            | IF_EXPR
            | MATCH_EXPR
            | LAMBDA
            | SKETCH_EXPR
            | WILDCARD_EXPR
    )
}

fn is_type(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        PATH_TYPE | LIST_TYPE | MAP_TYPE | TUPLE_TYPE | FN_TYPE | MODULE_TYPE
    )
}

fn is_pattern(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        WILDCARD_PAT | REST_PAT | LITERAL_PAT | TUPLE_PAT | NAME_PAT | CALL_PAT | RECORD_PAT | OR_PAT
    )
}

fn child(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == kind)
}

fn exprs(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + use<> {
    node.children().filter(|c| is_expr(c.kind()))
}

fn tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + use<> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
}

fn words(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + use<> {
    tokens(node).filter(|t| t.kind().is_word())
}

fn has(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    tokens(node).any(|t| t.kind() == kind)
}

/// The value of a piece of a string, without its delimiters.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => {
                chars.next_if_eq(&c);
                out.push(c);
            }
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') if chars.peek() == Some(&'{') => {
                    chars.next();
                    let hex: String = chars.by_ref().take_while(|c| *c != '}').collect();
                    let code = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                    out.push(code.unwrap_or(char::REPLACEMENT_CHARACTER));
                }
                Some(other) => out.push(other),
                None => {}
            },
            other => out.push(other),
        }
    }
    out
}

fn piece(text: &str, open: char, close: char) -> String {
    let inner = text.strip_prefix(open).unwrap_or(text);
    unescape(inner.strip_suffix(close).unwrap_or(inner))
}

impl Lower {
    // ---- places ---------------------------------------------------------------------------------------------

    /// The span of a node without the comments above it.
    fn span(&self, node: &SyntaxNode) -> Span {
        let mut first = node.first_token();
        while let Some(t) = first.as_ref().filter(|t| t.kind().is_trivia()) {
            first = t.next_token();
        }
        let whole = span(self.file, node.text_range());
        let start = first.map_or(whole.start, |t| u32::from(t.text_range().start()));
        Span::new(self.file, start.min(whole.end), whole.end)
    }

    fn token_span(&self, token: &SyntaxToken) -> Span {
        span(self.file, token.text_range())
    }

    fn ident(&self, token: &SyntaxToken) -> Ident {
        Ident {
            name: token.text().to_owned(),
            span: self.token_span(token),
        }
    }

    /// An empty name at the end of `node`, for one that is missing.
    fn no_name(&self, node: &SyntaxNode) -> Ident {
        let end = self.span(node).end;
        Ident {
            name: String::new(),
            span: Span::new(self.file, end, end),
        }
    }

    fn word(&self, node: &SyntaxNode, index: usize) -> Ident {
        words(node)
            .nth(index)
            .map_or_else(|| self.no_name(node), |t| self.ident(&t))
    }

    /// The word directly behind the first token of kind `mark`.
    fn word_after(&self, node: &SyntaxNode, mark: SyntaxKind) -> Option<Ident> {
        let next = tokens(node).skip_while(|t| t.kind() != mark).nth(1)?;
        next.kind().is_word().then(|| self.ident(&next))
    }

    fn path(&self, node: &SyntaxNode) -> Path {
        words(node).map(|t| self.ident(&t)).collect()
    }

    fn doc(&self, node: &SyntaxNode) -> Option<String> {
        let lines: Vec<String> = node
            .children_with_tokens()
            .map_while(|e| e.into_token().filter(|t| t.kind().is_trivia()))
            .filter(|t| t.kind() == DOC_COMMENT)
            .map(|t| {
                let text = t.text().trim_start_matches('/');
                text.strip_prefix(' ').unwrap_or(text).trim_end().to_owned()
            })
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    // ---- statements -------------------------------------------------------------------------------------------

    fn stmts(&mut self, parent: &SyntaxNode) -> Vec<Stmt> {
        let mut out: Vec<Stmt> = Vec::new();
        for node in parent.children() {
            let skipped = node.kind() == ERROR;
            let stmt = self.stmt(&node);
            match out.last_mut() {
                // What was skipped behind a statement belongs to it.
                Some(last) if skipped && last.broken => {}
                Some(last) if skipped && !starts_line(&node) => last.broken = true,
                _ => out.push(stmt),
            }
        }
        out
    }

    fn block(&mut self, node: &SyntaxNode) -> Vec<Stmt> {
        child(node, BLOCK).map_or_else(Vec::new, |b| self.stmts(&b))
    }

    fn stmt(&mut self, node: &SyntaxNode) -> Stmt {
        let kind = self.stmt_kind(node);
        let range = span(self.file, node.text_range());
        let mut broken = false;
        for (at, taken) in &mut self.problems {
            if !*taken && (range.start..=range.end).contains(at) {
                *taken = true;
                broken = true;
            }
        }
        Stmt {
            node: NodePtr::new(node),
            span: self.span(node),
            broken: broken || kind == StmtKind::Error,
            doc: self.doc(node),
            kind,
        }
    }

    fn stmt_kind(&mut self, node: &SyntaxNode) -> StmtKind {
        match node.kind() {
            USE => StmtKind::Use(self.use_(node)),
            MODULE => StmtKind::Module(Box::new(self.module(node, false))),
            EXTERN => match (child(node, MODULE), child(node, FN)) {
                (Some(module), _) => StmtKind::Module(Box::new(self.module(&module, true))),
                (_, Some(function)) => {
                    let mut function = self.function(&function);
                    function.external = true;
                    function.from = child(node, FROM_CLAUSE).map(|c| self.expr_in(&c));
                    StmtKind::Fn(function)
                }
                _ => StmtKind::Error,
            },
            FN => StmtKind::Fn(self.function(node)),
            KIND_DECL => StmtKind::Kind(KindDecl {
                name: self.word(node, 1),
                properties: node
                    .children()
                    .filter(|c| c.kind() == KIND_PROPERTY)
                    .map(|c| (self.word(&c, 0), self.expr_in(&c)))
                    .collect(),
            }),
            STRUCT => {
                let fact = child(node, FACT_MARKER).map(|m| self.word(&m, 1));
                StmtKind::Struct(Struct {
                    fact,
                    name: self.word(node, 1),
                    generics: self.generics(node),
                    fields: self.params(child(node, FIELD_LIST)),
                })
            }
            ENUM => StmtKind::Enum(Enum {
                name: self.word(node, 1),
                generics: self.generics(node),
                variants: child(node, VARIANT_LIST)
                    .into_iter()
                    .flat_map(|l| l.children())
                    .filter(|c| c.kind() == VARIANT)
                    .map(|c| self.variant(&c))
                    .collect(),
            }),
            TYPE_ALIAS => StmtKind::Alias(Alias {
                name: self.word(node, 1),
                generics: self.generics(node),
                ty: self.type_in(node),
            }),
            INTERFACE => StmtKind::Interface(self.interface(node)),
            CONNECTION => StmtKind::Connection(self.connection(node)),
            MEANING => StmtKind::Meaning(self.meaning(node)),
            EXCLUSIVE => StmtKind::Exclusive(self.meaning_refs(node)),
            PAIRS => StmtKind::Pairs(
                node.children()
                    .filter(|c| c.kind() == PAIR)
                    .map(|c| (self.word(&c, 0), self.word(&c, 1)))
                    .collect(),
            ),
            DIM => StmtKind::Dim {
                name: self.word(node, 1),
                value: self.opt_expr(node),
            },
            UNIT => StmtKind::Unit(self.unit(node)),
            PREFIXES => StmtKind::Prefixes {
                name: self.word(node, 1),
                value: self.expr_in(node),
            },
            PORT => StmtKind::Port(Port {
                name: self.word(node, 1),
                ty: self.type_in(node),
                attach: self.attach(node),
                unused: has(node, NC_KW),
                record: self.opt_record(node),
            }),
            PORT_ALL => StmtKind::PortAll(self.expr_in(node)),
            NET => StmtKind::Net(self.net(node)),
            LET => StmtKind::Let(self.let_(node)),
            CONNECT if has(node, THIN_ARROW) => StmtKind::Chain(self.exprs(node)),
            CONNECT => StmtKind::Connect(self.exprs(node)),
            ASSERT => StmtKind::Assert(self.expr_in(node)),
            OUT => StmtKind::Out(Out {
                name: self.word(node, 1),
                ty: self.type_in(node),
                title: self.title(node),
                value: self.opt_expr(node),
            }),
            WHEN => StmtKind::When {
                condition: self.expr_in(node),
                body: self.block(node),
            },
            WITH => StmtKind::With {
                name: self.word(node, 1),
                value: self.expr_in(node),
                body: child(node, BLOCK).map(|b| self.stmts(&b)),
            },
            DEFAULT => {
                let mut parts = self.exprs(node).into_iter();
                StmtKind::Default {
                    call: parts.next().unwrap_or_else(|| self.missing(node)),
                    filter: parts.next(),
                }
            }
            OVERRIDE => {
                let mut parts = exprs(node);
                let target = parts.next().map(|n| self.expr(&n));
                let change = parts.next();
                let target = target.unwrap_or_else(|| self.missing(node));
                let change = match change {
                    Some(record) if record.kind() == RECORD && !has(node, EQ) => {
                        Change::Set(self.record(&record))
                    }
                    Some(value) => Change::Replace(self.expr(&value)),
                    None => Change::Replace(self.missing(node)),
                };
                StmtKind::Override { target, change }
            }
            DISCONNECT => StmtKind::Disconnect(self.args(node).unwrap_or_default()),
            TRANSFORM | MOVED => {
                let mut parts = self.exprs(node).into_iter();
                let first = parts.next().unwrap_or_else(|| self.missing(node));
                let second = parts.next().unwrap_or_else(|| self.missing(node));
                if node.kind() == TRANSFORM {
                    StmtKind::Transform {
                        target: first,
                        function: second,
                    }
                } else {
                    StmtKind::Moved {
                        old: first,
                        new: second,
                    }
                }
            }
            GEN => StmtKind::Gen(self.block(node)),
            IF => {
                let condition = self.expr_in(node);
                let then = self.block(node);
                let otherwise = node
                    .children()
                    .filter(|c| matches!(c.kind(), BLOCK | IF))
                    .nth(1)
                    .map_or_else(Vec::new, |c| {
                        if c.kind() == IF {
                            vec![self.stmt(&c)]
                        } else {
                            self.stmts(&c)
                        }
                    });
                StmtKind::If {
                    condition,
                    then,
                    otherwise,
                }
            }
            FOR => StmtKind::For {
                bindings: node
                    .children()
                    .filter(|c| c.kind() == BINDING)
                    .map(|c| {
                        let pattern = self.pattern_in(&c);
                        let mut parts = self.exprs(&c).into_iter();
                        ForBinding {
                            pattern,
                            over: parts.next().unwrap_or_else(|| self.missing(&c)),
                            filter: parts.next(),
                        }
                    })
                    .collect(),
                body: self.block(node),
            },
            ENTRY => StmtKind::Entry {
                name: self.word(node, 0),
                value: self.expr_in(node),
            },
            TEXT_ENTRY => StmtKind::Text {
                key: child(node, TEXT_KEY).map_or_else(
                    || TextKey {
                        text: String::new(),
                        span: self.span(node),
                        quoted: false,
                    },
                    |k| {
                        let written: String = tokens(&k).map(|t| t.text().to_owned()).collect();
                        let quoted = written.starts_with('"');
                        TextKey {
                            text: if quoted {
                                piece(&written, '"', '"')
                            } else {
                                written
                            },
                            span: self.span(&k),
                            quoted,
                        }
                    },
                ),
                value: self.expr_in(node),
            },
            RELATION => StmtKind::Relation(self.relation(node)),
            EXPR_STMT => {
                let inner = exprs(node).next();
                match inner {
                    Some(e) if is_membership(&e) => {
                        let mut parts = self.exprs(&e).into_iter();
                        StmtKind::Relation(Relation {
                            left: parts.next().unwrap_or_else(|| self.missing(&e)),
                            op: RelationOp::In,
                            right: parts.next().unwrap_or_else(|| self.missing(&e)),
                        })
                    }
                    Some(e) => match self.expr(&e) {
                        // `c.voltage in 1V .. 2V because ".."`: the reason belongs to the bound.
                        Expr {
                            id,
                            span,
                            kind: kind @ (ExprKind::Because { .. } | ExprKind::Prefer { .. }),
                        } => annotated_relation(Expr { id, span, kind }),
                        e => StmtKind::Expr(e),
                    },
                    None => StmtKind::Error,
                }
            }
            _ => StmtKind::Error,
        }
    }

    fn relation(&mut self, node: &SyntaxNode) -> Relation {
        let mut parts = self.exprs(node).into_iter();
        Relation {
            left: parts.next().unwrap_or_else(|| self.missing(node)),
            op: RelationOp::Equal,
            right: parts.next().unwrap_or_else(|| self.missing(node)),
        }
    }

    fn use_(&mut self, node: &SyntaxNode) -> Use {
        let ups = tokens(node).filter(|t| t.kind() == DOT2).count();
        let root = if ups > 0 {
            UseRoot::Relative(clamp(ups))
        } else if has(node, DOT) {
            UseRoot::Relative(0)
        } else {
            UseRoot::Named
        };
        let mut path: Path = words(node).skip(1).map(|t| self.ident(&t)).collect();
        let star = tokens(node).find(|t| t.kind() == STAR);
        let names = if let Some(star) = star {
            UseNames::All(self.token_span(&star))
        } else if let Some(list) = child(node, USE_LIST) {
            UseNames::List(self.path(&list))
        } else {
            UseNames::List(path.pop().into_iter().collect())
        };
        Use { root, path, names }
    }

    fn module(&mut self, node: &SyntaxNode, external: bool) -> Module {
        let clause = |l: &mut Lower, kind| child(node, kind).map(|c| l.expr_in(&c));
        let body = if let Some(block) = child(node, BLOCK) {
            ModuleBody::Block(self.stmts(&block))
        } else if let Some(table) = child(node, TABLE) {
            ModuleBody::Table(self.stmts(&table))
        } else if has(node, EQ) {
            ModuleBody::Derived(self.expr_in(node))
        } else {
            ModuleBody::None
        };
        Module {
            external,
            kind: self.word(node, 0),
            name: self.word(node, 1),
            language: self.word_after(node, COLON),
            params: child(node, PARAM_LIST).map(|l| self.params(Some(l))),
            extends: clause(self, EXTENDS_CLAUSE),
            subject: clause(self, FOR_CLAUSE),
            facets: child(node, FACETS_CLAUSE).map(|c| self.path(&c)),
            through: child(node, THROUGH_CLAUSE).map(|c| (self.word(&c, 1), self.word(&c, 2))),
            title: self.title(node),
            is: self.is(node),
            from: clause(self, FROM_CLAUSE),
            body,
        }
    }

    fn function(&mut self, node: &SyntaxNode) -> Fn {
        Fn {
            name: self.word(node, 1),
            generics: self.generics(node),
            params: self.params(child(node, PARAM_LIST)),
            result: child(node, RET_TYPE).map(|c| self.type_in(&c)),
            body: child(node, BLOCK).map(|b| self.stmts(&b)),
            from: None,
            external: false,
        }
    }

    fn generics(&self, node: &SyntaxNode) -> Vec<Ident> {
        child(node, GENERICS).map_or_else(Vec::new, |g| self.path(&g))
    }

    fn params(&mut self, list: Option<SyntaxNode>) -> Vec<Param> {
        list.into_iter()
            .flat_map(|l| l.children())
            .filter(|c| matches!(c.kind(), PARAM | FIELD_DEF))
            .map(|c| self.param(&c))
            .collect()
    }

    fn param(&mut self, node: &SyntaxNode) -> Param {
        let mut before: Vec<SyntaxToken> = tokens(node)
            .take_while(|t| t.kind() != COLON)
            .filter(|t| t.kind().is_word())
            .collect();
        let name = has(node, COLON).then(|| before.pop()).flatten();
        let marked = |word: &str| before.iter().any(|t| t.text() == word);
        Param {
            name: name.map(|t| self.ident(&t)),
            ambient: marked("ambient"),
            resolved: marked("resolved"),
            key: marked("key"),
            rest: has(node, DOT2),
            ty: self.type_in(node),
            default: self.opt_expr(node),
            span: self.span(node),
            doc: self.doc(node),
        }
    }

    fn variant(&mut self, node: &SyntaxNode) -> Variant {
        Variant {
            name: self.word(node, 0),
            data: if let Some(list) = child(node, PARAM_LIST) {
                VariantData::Call(self.params(Some(list)))
            } else if let Some(list) = child(node, FIELD_LIST) {
                VariantData::Record(self.params(Some(list)))
            } else {
                VariantData::None
            },
            doc: self.doc(node),
        }
    }

    fn interface(&mut self, node: &SyntaxNode) -> Interface {
        let mut out = Interface {
            name: self.word(node, 1),
            params: self.params(child(node, PARAM_LIST)),
            nets: Vec::new(),
            members: Vec::new(),
            relations: Vec::new(),
        };
        for member in child(node, MEMBER_LIST).into_iter().flat_map(|l| l.children()) {
            match member.kind() {
                NET => out.nets.push(self.net(&member)),
                MEMBER_DEF => {
                    let first = self.word(&member, 0);
                    let is_field = words(&member).nth(1).is_some();
                    out.members.push(InterfaceMember {
                        is_field,
                        name: if is_field { self.word(&member, 1) } else { first },
                        ty: self.type_in(&member),
                        attach: self.attach(&member),
                        default: self.opt_expr(&member),
                        doc: self.doc(&member),
                    });
                }
                RELATION | EXPR_STMT => {
                    if let StmtKind::Relation(relation) = self.stmt_kind(&member) {
                        out.relations.push(relation);
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn connection(&mut self, node: &SyntaxNode) -> Connection {
        Connection {
            name: self.word(node, 1),
            medium: self.word_after(node, COLON),
            fields: child(node, MEMBER_LIST)
                .into_iter()
                .flat_map(|l| l.children())
                .filter(|c| c.kind() == MEMBER_DEF)
                .map(|c| {
                    let first = self.word(&c, 0);
                    let marked = words(&c).nth(1).is_some();
                    ConnectionField {
                        role: match first.name.as_str() {
                            "across" if marked => FieldRole::Across,
                            "through" if marked => FieldRole::Through,
                            _ => FieldRole::Field,
                        },
                        name: if marked { self.word(&c, 1) } else { first },
                        ty: self.type_in(&c),
                        title: self.title(&c),
                        default: self.opt_expr(&c),
                        doc: self.doc(&c),
                    }
                })
                .collect(),
        }
    }

    fn meaning(&mut self, node: &SyntaxNode) -> Meaning {
        let parents = child(node, MEANINGS).map_or_else(Vec::new, |m| self.meaning_refs(&m));
        let (members, body) = self.meaning_body(node);
        Meaning {
            name: self.word(node, 1),
            params: self.params(child(node, PARAM_LIST)),
            parents,
            title: self.title(node),
            derived: self.opt_expr(node),
            members,
            body,
        }
    }

    fn meaning_body(&mut self, node: &SyntaxNode) -> (Vec<MeaningMember>, Vec<Stmt>) {
        let mut members = Vec::new();
        let mut body = Vec::new();
        for item in child(node, MEANING_BODY).into_iter().flat_map(|b| b.children()) {
            if item.kind() == MEANING_MEMBER {
                let parents = child(&item, MEANINGS).map_or_else(Vec::new, |m| self.meaning_refs(&m));
                let (inner, stmts) = self.meaning_body(&item);
                members.push(MeaningMember {
                    name: self.word(&item, 0),
                    parents,
                    members: inner,
                    body: stmts,
                });
            } else {
                body.push(self.stmt(&item));
            }
        }
        (members, body)
    }

    fn meaning_refs(&mut self, node: &SyntaxNode) -> Vec<MeaningRef> {
        node.children()
            .filter(|c| c.kind() == MEANING_REF)
            .map(|c| {
                let mut path = Vec::new();
                let mut members = Vec::new();
                let mut in_members = false;
                for t in tokens(&c) {
                    match t.kind() {
                        DOT => in_members = true,
                        IDENT if in_members => members.push(self.ident(&t)),
                        IDENT => path.push(self.ident(&t)),
                        _ => {}
                    }
                }
                MeaningRef {
                    path,
                    args: self.args(&c),
                    members,
                    span: self.span(&c),
                }
            })
            .collect()
    }

    fn is(&mut self, node: &SyntaxNode) -> Vec<MeaningRef> {
        node.children()
            .filter(|c| c.kind() == IS_CLAUSE)
            .filter_map(|c| child(&c, MEANINGS))
            .flat_map(|m| self.meaning_refs(&m))
            .collect()
    }

    fn title(&mut self, node: &SyntaxNode) -> Option<Expr> {
        child(node, TITLE_CLAUSE).map(|c| self.expr_in(&c))
    }

    fn attach(&mut self, node: &SyntaxNode) -> Attach {
        Attach {
            is: self.is(node),
            can: child(node, CAN_CLAUSE).map(|c| self.meaning_refs(&c)),
            title: self.title(node),
        }
    }

    fn net(&mut self, node: &SyntaxNode) -> Net {
        Net {
            name: self.word(node, 1),
            ty: self.opt_type(node),
            attach: self.attach(node),
            record: self.opt_record(node),
            doc: self.doc(node),
        }
    }

    fn let_(&mut self, node: &SyntaxNode) -> Let {
        Let {
            sealed: words(node).next().is_some_and(|t| t.kind() == IDENT),
            pattern: self.pattern_in(node),
            ty: self.opt_type(node),
            value: self.expr_in(node),
        }
    }

    fn unit(&mut self, node: &SyntaxNode) -> Unit {
        let name = tokens(node).nth(1);
        let mut unit = Unit {
            name: name.map_or_else(|| self.no_name(node), |t| self.ident(&t)),
            ty: self.opt_type(node),
            value: self.expr_in(node),
            offset: None,
            prefixes: Vec::new(),
        };
        for clause in node.children().filter(|c| c.kind() == UNIT_CLAUSE) {
            if words(&clause).next().is_some_and(|t| t.text() == "prefixes") {
                unit.prefixes.push(self.word(&clause, 1));
            } else {
                unit.offset = Some(self.expr_in(&clause));
            }
        }
        unit
    }

    // ---- types ------------------------------------------------------------------------------------------------

    fn opt_type(&mut self, node: &SyntaxNode) -> Option<TypeExpr> {
        let found = node.children().find(|c| is_type(c.kind()))?;
        Some(self.type_(&found))
    }

    fn type_in(&mut self, node: &SyntaxNode) -> TypeExpr {
        self.opt_type(node).unwrap_or_else(|| TypeExpr {
            span: self.no_name(node).span,
            kind: TypeKind::Error,
        })
    }

    fn types(&mut self, node: &SyntaxNode) -> Vec<TypeExpr> {
        node.children()
            .filter(|c| is_type(c.kind()))
            .map(|c| self.type_(&c))
            .collect()
    }

    fn type_(&mut self, node: &SyntaxNode) -> TypeExpr {
        let kind = match node.kind() {
            PATH_TYPE => TypeKind::Path {
                path: self.path(node),
                types: child(node, TYPE_ARGS).map_or_else(Vec::new, |a| self.types(&a)),
                args: self.args(node),
            },
            LIST_TYPE => TypeKind::List {
                element: Box::new(self.type_in(node)),
                len: self.opt_expr(node).map(Box::new),
            },
            MAP_TYPE => {
                let mut types = self.types(node).into_iter();
                let key = match self.opt_expr(node) {
                    Some(keys) => MapKey::Keys(keys),
                    None => MapKey::Type(types.next().unwrap_or_else(|| self.type_error(node))),
                };
                TypeKind::Map {
                    key: Box::new(key),
                    value: Box::new(types.next().unwrap_or_else(|| self.type_error(node))),
                }
            }
            TUPLE_TYPE => TypeKind::Tuple(self.types(node)),
            FN_TYPE => {
                let mut types = self.types(node).into_iter();
                let params = match types.next() {
                    Some(TypeExpr {
                        kind: TypeKind::Tuple(params),
                        ..
                    }) => params,
                    _ => Vec::new(),
                };
                TypeKind::Fn {
                    params,
                    result: Box::new(types.next().unwrap_or_else(|| self.type_error(node))),
                }
            }
            MODULE_TYPE => TypeKind::Module(
                node.children()
                    .filter(|c| c.kind() == SIGNATURE_PART)
                    .map(|c| SignaturePart {
                        name: self.word(&c, 0),
                        value: if has(&c, L_BRACK) {
                            SignatureValue::Items(
                                c.children()
                                    .filter(|i| i.kind() == SIGNATURE_ITEM)
                                    .map(|i| (self.word(&i, 0), self.opt_type(&i)))
                                    .collect(),
                            )
                        } else {
                            SignatureValue::Kind(self.word(&c, 1))
                        },
                    })
                    .collect(),
            ),
            _ => TypeKind::Error,
        };
        TypeExpr {
            span: self.span(node),
            kind,
        }
    }

    fn type_error(&self, node: &SyntaxNode) -> TypeExpr {
        TypeExpr {
            span: self.span(node),
            kind: TypeKind::Error,
        }
    }

    // ---- patterns ---------------------------------------------------------------------------------------------

    fn pattern_in(&mut self, node: &SyntaxNode) -> Pattern {
        match node.children().find(|c| is_pattern(c.kind())) {
            Some(found) => self.pattern(&found),
            None => Pattern {
                span: self.no_name(node).span,
                kind: PatternKind::Error,
            },
        }
    }

    fn patterns(&mut self, node: &SyntaxNode) -> Vec<Pattern> {
        node.children()
            .filter(|c| is_pattern(c.kind()))
            .map(|c| self.pattern(&c))
            .collect()
    }

    fn pattern(&mut self, node: &SyntaxNode) -> Pattern {
        let kind = match node.kind() {
            WILDCARD_PAT => PatternKind::Wildcard,
            REST_PAT => PatternKind::Rest,
            LITERAL_PAT => PatternKind::Literal(self.signed_literal(node)),
            TUPLE_PAT => PatternKind::Tuple(self.patterns(node)),
            NAME_PAT => match child(node, INDEX_LIST) {
                Some(keys) => PatternKind::Indexed {
                    name: self.word(node, 0),
                    keys: self.exprs(&keys),
                },
                None => PatternKind::Name(self.path(node)),
            },
            CALL_PAT | RECORD_PAT => {
                let fields = node
                    .children()
                    .filter(|c| c.kind() == PAT_FIELD)
                    .map(|c| {
                        let name = words(&c).next().map(|t| self.ident(&t));
                        let written = c.children().any(|p| is_pattern(p.kind()));
                        let pattern = match &name {
                            Some(name) if !written => Pattern {
                                span: name.span,
                                kind: PatternKind::Name(vec![name.clone()]),
                            },
                            _ => self.pattern_in(&c),
                        };
                        PatternField { name, pattern }
                    })
                    .collect();
                if node.kind() == CALL_PAT {
                    PatternKind::Call {
                        path: self.path(node),
                        fields,
                    }
                } else {
                    PatternKind::Record {
                        path: self.path(node),
                        fields,
                        rest: child(node, REST_PAT).is_some(),
                    }
                }
            }
            OR_PAT => PatternKind::Or(self.patterns(node)),
            _ => PatternKind::Error,
        };
        Pattern {
            span: self.span(node),
            kind,
        }
    }

    fn signed_literal(&mut self, node: &SyntaxNode) -> Expr {
        let token = tokens(node).find(|t| t.kind() != MINUS);
        let value = match token {
            Some(token) => self.literal(&token),
            None => self.missing(node),
        };
        if has(node, MINUS) {
            let span = self.span(node);
            self.make(
                span,
                ExprKind::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(value),
                },
            )
        } else {
            value
        }
    }

    // ---- expressions ------------------------------------------------------------------------------------------

    fn make(&mut self, span: Span, kind: ExprKind) -> Expr {
        let id = ExprId(self.next);
        self.next += 1;
        Expr { id, span, kind }
    }

    /// Stands for an expression that is not there.
    fn missing(&mut self, node: &SyntaxNode) -> Expr {
        let span = self.no_name(node).span;
        self.make(span, ExprKind::Error)
    }

    fn opt_expr(&mut self, node: &SyntaxNode) -> Option<Expr> {
        let found = exprs(node).next()?;
        Some(self.expr(&found))
    }

    /// The first expression directly in `node`.
    fn expr_in(&mut self, node: &SyntaxNode) -> Expr {
        self.opt_expr(node).unwrap_or_else(|| self.missing(node))
    }

    fn exprs(&mut self, node: &SyntaxNode) -> Vec<Expr> {
        exprs(node).map(|n| self.expr(&n)).collect()
    }

    fn boxed_pair(&mut self, node: &SyntaxNode) -> (Box<Expr>, Box<Expr>) {
        let mut parts = self.exprs(node).into_iter();
        let first = parts.next().unwrap_or_else(|| self.missing(node));
        let second = parts.next().unwrap_or_else(|| self.missing(node));
        (Box::new(first), Box::new(second))
    }

    fn expr(&mut self, node: &SyntaxNode) -> Expr {
        let kind = match node.kind() {
            PAREN_EXPR => return self.expr_in(node),
            LITERAL => match tokens(node).next() {
                Some(token) => return self.literal(&token),
                None => ExprKind::Error,
            },
            _ => self.expr_kind(node),
        };
        let span = self.span(node);
        self.make(span, kind)
    }

    fn literal(&mut self, token: &SyntaxToken) -> Expr {
        let text = token.text();
        let span = self.token_span(token);
        let kind = match token.kind() {
            NUMBER => ExprKind::Number(text.to_owned()),
            QUANTITY => {
                let (number, rest) = text.split_at(number_len(text).min(text.len()));
                let suffix = rest.trim_start();
                ExprKind::Quantity {
                    number: number.to_owned(),
                    suffix: Ident {
                        name: suffix.to_owned(),
                        span: Span::new(self.file, span.end - clamp(suffix.len()), span.end),
                    },
                }
            }
            DATE => ExprKind::Date(text.to_owned()),
            TRUE_KW => ExprKind::Bool(true),
            FALSE_KW => ExprKind::Bool(false),
            NC_KW => ExprKind::Nc,
            STRING => ExprKind::String(vec![StringPart::Text(piece(text, '"', '"'))]),
            _ => ExprKind::Error,
        };
        self.make(span, kind)
    }

    fn string(&mut self, node: &SyntaxNode) -> ExprKind {
        let mut parts = Vec::new();
        let push = |parts: &mut Vec<StringPart>, text: String| {
            if !text.is_empty() {
                parts.push(StringPart::Text(text));
            }
        };
        for element in node.children_with_tokens() {
            match element {
                rowan::NodeOrToken::Node(n) if is_expr(n.kind()) => {
                    parts.push(StringPart::Expr(self.expr(&n)));
                }
                rowan::NodeOrToken::Token(t) => match t.kind() {
                    STRING_START => push(&mut parts, piece(t.text(), '"', '{')),
                    STRING_MIDDLE => push(&mut parts, piece(t.text(), '}', '{')),
                    STRING_END => push(&mut parts, piece(t.text(), '}', '"')),
                    _ => {}
                },
                rowan::NodeOrToken::Node(_) => {}
            }
        }
        ExprKind::String(parts)
    }

    fn expr_kind(&mut self, node: &SyntaxNode) -> ExprKind {
        match node.kind() {
            STRING_EXPR => self.string(node),
            NAME_EXPR => ExprKind::Name(self.path(node)),
            TUPLE_EXPR => ExprKind::Tuple(self.exprs(node)),
            LIST_EXPR => ExprKind::List(self.exprs(node)),
            RECORD => ExprKind::Record(self.record(node)),
            RECORD_EXPR | WITH_EXPR => ExprKind::With {
                base: Box::new(self.expr_in(node)),
                record: match child(node, RECORD) {
                    Some(record) => self.record(&record),
                    None => Record {
                        span: self.span(node),
                        entries: Vec::new(),
                    },
                },
                update: node.kind() == WITH_EXPR,
            },
            CALL_EXPR => ExprKind::Call {
                callee: Box::new(self.expr_in(node)),
                args: self.args(node).unwrap_or_default(),
            },
            INDEX_EXPR => ExprKind::Index {
                base: Box::new(self.expr_in(node)),
                keys: child(node, INDEX_LIST).map_or_else(Vec::new, |l| self.exprs(&l)),
            },
            MEMBER_EXPR => ExprKind::Member {
                base: Box::new(self.expr_in(node)),
                member: self.word(node, 0),
            },
            FACT_EXPR => ExprKind::Fact(Box::new(self.fact(node))),
            OF_EXPR => {
                let (query, of) = self.boxed_pair(node);
                ExprKind::Of { query, of }
            }
            PREFIX_EXPR => ExprKind::Unary {
                op: match tokens(node).next().map(|t| t.kind()) {
                    Some(NOT_KW) => UnaryOp::Not,
                    Some(GTE) => UnaryOp::AtLeast,
                    Some(LTE) => UnaryOp::AtMost,
                    _ => UnaryOp::Neg,
                },
                operand: Box::new(self.expr_in(node)),
            },
            BINARY_EXPR => self.binary(node),
            TOLERANCE_EXPR => self.tolerance(node),
            PREFER_EXPR => {
                let (value, wish) = self.boxed_pair(node);
                ExprKind::Prefer { value, wish }
            }
            BECAUSE_EXPR => {
                let (value, reason) = self.boxed_pair(node);
                ExprKind::Because { value, reason }
            }
            WHERE_EXPR => {
                let (query, condition) = self.boxed_pair(node);
                ExprKind::Where { query, condition }
            }
            IS_EXPR => ExprKind::Is {
                value: self.opt_expr(node).map(Box::new),
                meanings: child(node, MEANINGS).map_or_else(Vec::new, |m| self.meaning_refs(&m)),
            },
            IF_EXPR => {
                let mut parts = self.exprs(node).into_iter();
                let mut next = |l: &mut Lower| Box::new(parts.next().unwrap_or_else(|| l.missing(node)));
                ExprKind::If {
                    condition: next(self),
                    then: next(self),
                    otherwise: next(self),
                }
            }
            MATCH_EXPR => ExprKind::Match {
                value: Box::new(self.expr_in(node)),
                arms: child(node, ARM_LIST)
                    .into_iter()
                    .flat_map(|l| l.children())
                    .filter(|c| c.kind() == ARM)
                    .map(|c| Arm {
                        pattern: self.pattern_in(&c),
                        body: self.body(&c),
                        span: self.span(&c),
                    })
                    .collect(),
            },
            LAMBDA => ExprKind::Lambda {
                params: child(node, LAMBDA_PARAMS)
                    .into_iter()
                    .flat_map(|l| l.children())
                    .filter(|c| c.kind() == LAMBDA_PARAM)
                    .map(|c| (self.word(&c, 0), self.opt_type(&c)))
                    .collect(),
                body: Box::new(self.body(node)),
            },
            SKETCH_EXPR => ExprKind::Sketch(self.block(node)),
            WILDCARD_EXPR => ExprKind::All,
            _ => ExprKind::Error,
        }
    }

    fn body(&mut self, node: &SyntaxNode) -> Body {
        match child(node, BLOCK) {
            Some(block) => Body::Block(self.stmts(&block)),
            None => Body::Expr(self.expr_in(node)),
        }
    }

    fn binary(&mut self, node: &SyntaxNode) -> ExprKind {
        let (left, right) = self.boxed_pair(node);
        let Some(token) = tokens(node).next() else {
            return ExprKind::Error;
        };
        let op = match token.kind() {
            OR_KW => BinaryOp::Or,
            AND_KW => BinaryOp::And,
            EQ2 => BinaryOp::Eq,
            NEQ => BinaryOp::Ne,
            LT => BinaryOp::Lt,
            LTE => BinaryOp::Le,
            GT => BinaryOp::Gt,
            GTE => BinaryOp::Ge,
            IN_KW => BinaryOp::In,
            PIPE => BinaryOp::Union,
            DOT2 => BinaryOp::Range,
            PLUS_MINUS => BinaryOp::PlusMinus,
            PLUS => BinaryOp::Add,
            MINUS => BinaryOp::Sub,
            STAR => BinaryOp::Mul,
            SLASH => BinaryOp::Div,
            AMP => BinaryOp::Intersect,
            CARET => BinaryOp::Pow,
            _ => return ExprKind::Error,
        };
        ExprKind::Binary {
            op,
            op_span: self.token_span(&token),
            left,
            right,
        }
    }

    fn tolerance(&mut self, node: &SyntaxNode) -> ExprKind {
        let nominal = Box::new(self.expr_in(node));
        let (mut plus, mut minus) = (None, None);
        let mut sign = PLUS;
        for token in tokens(node) {
            match token.kind() {
                kind @ (PLUS | MINUS) => sign = kind,
                QUANTITY if sign == PLUS => plus = Some(self.literal(&token)),
                QUANTITY => minus = Some(self.literal(&token)),
                _ => {}
            }
        }
        ExprKind::Tolerance {
            nominal,
            plus: Box::new(plus.unwrap_or_else(|| self.missing(node))),
            minus: Box::new(minus.unwrap_or_else(|| self.missing(node))),
        }
    }

    fn args(&mut self, node: &SyntaxNode) -> Option<Vec<Arg>> {
        let list = child(node, ARG_LIST)?;
        Some(
            list.children()
                .filter(|c| c.kind() == ARG)
                .map(|c| Arg {
                    name: words(&c).next().map(|t| self.ident(&t)),
                    value: self.expr_in(&c),
                    span: self.span(&c),
                })
                .collect(),
        )
    }

    fn opt_record(&mut self, node: &SyntaxNode) -> Option<Record> {
        child(node, RECORD).map(|r| self.record(&r))
    }

    fn record(&mut self, node: &SyntaxNode) -> Record {
        Record {
            span: self.span(node),
            entries: node
                .children()
                .filter(|c| c.kind() == RECORD_ENTRY)
                .map(|c| self.entry(&c))
                .collect(),
        }
    }

    fn entry(&mut self, node: &SyntaxNode) -> Entry {
        let word = words(node).next();
        let kind = if has(node, DOT2) {
            EntryKind::Spread(self.expr_in(node))
        } else if let Some(word) = word {
            let name = self.ident(&word);
            if !has(node, COLON) {
                // The shorthand of a field that is spelled like a keyword.
                let span = name.span;
                EntryKind::Value(self.make(span, ExprKind::Name(vec![name])))
            } else if name.name == "_" {
                EntryKind::Rest
            } else {
                EntryKind::Named {
                    name,
                    value: self.expr_in(node),
                }
            }
        } else if has(node, COLON) || has(node, EQ) {
            let (key, value) = self.boxed_pair(node);
            if has(node, COLON) {
                EntryKind::Keyed {
                    key: *key,
                    value: *value,
                }
            } else {
                EntryKind::Replace {
                    target: *key,
                    value: *value,
                }
            }
        } else {
            EntryKind::Value(self.expr_in(node))
        };
        Entry {
            span: self.span(node),
            kind,
        }
    }

    fn fact(&mut self, node: &SyntaxNode) -> FactRef {
        let hash = tokens(node).find(|t| t.kind() == HASH);
        let at = hash.map_or_else(|| node.text_range().end(), |t| t.text_range().start());
        let (mut instance, mut site) = (None, None);
        for part in exprs(node) {
            if part.text_range().start() < at {
                instance = Some(self.expr(&part));
                continue;
            }
            let value = self.expr(&part);
            site = Some(match value.kind {
                ExprKind::List(items) => Site::List(items),
                ExprKind::String(parts) => Site::Text(
                    parts
                        .into_iter()
                        .filter_map(|p| match p {
                            StringPart::Text(text) => Some(text),
                            StringPart::Expr(_) => None,
                        })
                        .collect(),
                ),
                _ => Site::Path(value),
            });
        }
        let mut path = self.path(node);
        let name = path.pop().unwrap_or_else(|| self.no_name(node));
        FactRef {
            instance,
            facet: path.pop(),
            name,
            site,
            keys: self.args(node).unwrap_or_default(),
        }
    }
}

fn is_membership(node: &SyntaxNode) -> bool {
    node.kind() == BINARY_EXPR && has(node, IN_KW)
}

/// A statement `left in right because reason`: binds looser than `in`, but annotates the bound.
fn annotated_relation(expr: Expr) -> StmtKind {
    fn split(expr: Expr) -> Result<(Expr, Expr), Expr> {
        let Expr { id, span, kind } = expr;
        match kind {
            ExprKind::Binary {
                op: BinaryOp::In,
                left,
                right,
                ..
            } => Ok((*left, *right)),
            ExprKind::Because { value, reason } => match split(*value) {
                Ok((left, right)) => Ok((
                    left,
                    Expr {
                        id,
                        span: Span::new(span.file, right.span.start, span.end),
                        kind: ExprKind::Because {
                            value: Box::new(right),
                            reason,
                        },
                    },
                )),
                Err(value) => Err(Expr {
                    id,
                    span,
                    kind: ExprKind::Because {
                        value: Box::new(value),
                        reason,
                    },
                }),
            },
            ExprKind::Prefer { value, wish } => match split(*value) {
                Ok((left, right)) => Ok((
                    left,
                    Expr {
                        id,
                        span: Span::new(span.file, right.span.start, span.end),
                        kind: ExprKind::Prefer {
                            value: Box::new(right),
                            wish,
                        },
                    },
                )),
                Err(value) => Err(Expr {
                    id,
                    span,
                    kind: ExprKind::Prefer {
                        value: Box::new(value),
                        wish,
                    },
                }),
            },
            kind => Err(Expr { id, span, kind }),
        }
    }
    match split(expr) {
        Ok((left, right)) => StmtKind::Relation(Relation {
            left,
            op: RelationOp::In,
            right,
        }),
        Err(expr) => StmtKind::Expr(expr),
    }
}

/// Whether a line end lies before `node`.
fn starts_line(node: &SyntaxNode) -> bool {
    match node.prev_sibling_or_token() {
        Some(rowan::NodeOrToken::Token(t)) => t.kind().is_comment() || t.text().contains('\n'),
        Some(rowan::NodeOrToken::Node(_)) => false,
        None => true,
    }
}
