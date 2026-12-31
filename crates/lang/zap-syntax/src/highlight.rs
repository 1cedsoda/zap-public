//! What each token of a file is, for colouring: from the tree alone ([`classes`]), and refined by names and types in
//! `zap_lang::tokens`. The editor colours with the first while it waits for the second.

use super::kind::{SyntaxElement, SyntaxNode, SyntaxToken};
use super::{Parse, SyntaxKind};
use SyntaxKind::*;

#[cfg(test)]
mod tests;

macro_rules! classes {
    ($($(#[$meta:meta])* $class:ident $name:literal),* $(,)?) => {
        /// The class of a token.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Class {
            $($(#[$meta])* $class),*
        }

        impl Class {
            pub const ALL: &'static [Class] = &[$(Class::$class),*];

            /// The name in the editor protocol and in themes.
            pub fn name(self) -> &'static str {
                match self {
                    $(Class::$class => $name),*
                }
            }
        }
    };
}

classes! {
    Comment "comment",
    DocComment "doc_comment",
    /// A hard keyword, or a contextual word where it is one.
    Keyword "keyword",
    String "string",
    Date "date",
    Number "number",
    Quantity "quantity",
    Operator "operator",
    /// The kind of a module: `board`, `component`.
    Kind "kind",
    /// A struct, an enum, an alias, a dimension, a connection kind, a type parameter.
    Type "type",
    Interface "interface",
    /// A module that is no component.
    Module "module",
    Component "component",
    /// A name that holds an instance.
    Instance "instance",
    Port "port",
    Net "net",
    Meaning "meaning",
    /// A fact: its type, a call that states it, `#place`.
    Fact "fact",
    Function "function",
    Parameter "parameter",
    /// A field, an `out` or another member of a value.
    Member "member",
    Variant "variant",
    /// A constant of a file.
    Constant "constant",
    Variable "variable",
    Unit "unit",
    /// A file in a path.
    Namespace "namespace",
}

impl Class {
    pub fn from_name(name: &str) -> Option<Class> {
        Class::ALL.iter().copied().find(|c| c.name() == name)
    }
}

/// A token and its class; a token without one is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub start: u32,
    pub end: u32,
    pub class: Class,
}

/// The classes of the tokens of a file in source order. Declared names have the class of their declaration. Of a used
/// name only its place is known: an unqualified name that starts with a capital counts as a type, another one has no class.
pub fn classes(parse: &Parse) -> Vec<Token> {
    parse
        .syntax()
        .descendants_with_tokens()
        .filter_map(SyntaxElement::into_token)
        .filter_map(|token| {
            let range = token.text_range();
            Some(Token {
                start: range.start().into(),
                end: range.end().into(),
                class: class(&token)?,
            })
        })
        .collect()
}

fn class(token: &SyntaxToken) -> Option<Class> {
    Some(match token.kind() {
        COMMENT => Class::Comment,
        DOC_COMMENT => Class::DocComment,
        STRING | STRING_START | STRING_MIDDLE | STRING_END => Class::String,
        DATE => Class::Date,
        NUMBER => Class::Number,
        QUANTITY => Class::Quantity,
        EQ2 | NEQ | LTE | GTE | PLUS | MINUS | STAR | SLASH | CARET | AMP | PIPE | PLUS_MINUS | DOT2
        | FAT_ARROW | THIN_ARROW | BI_ARROW | HASH | AT => Class::Operator,
        // Around type arguments they are brackets.
        LT | GT if token.parent().is_some_and(|p| p.kind() == BINARY_EXPR) => Class::Operator,
        PERCENT => Class::Unit,
        IDENT => word(token)?,
        kind if kind.is_keyword() => {
            if is_label(token) {
                word(token)?
            } else {
                Class::Keyword
            }
        }
        _ => return None,
    })
}

/// The next or previous element beside `token` that is no white space or comment.
fn beside(token: &SyntaxToken, forward: bool) -> Option<SyntaxElement> {
    let step = |e: &SyntaxElement| {
        if forward {
            e.next_sibling_or_token()
        } else {
            e.prev_sibling_or_token()
        }
    };
    let mut at = step(&token.clone().into())?;
    while at.kind().is_trivia() {
        at = step(&at)?;
    }
    Some(at)
}

fn follows(token: &SyntaxToken, kind: SyntaxKind) -> bool {
    beside(token, false).is_some_and(|e| e.kind() == kind)
}

fn precedes(token: &SyntaxToken, kind: SyntaxKind) -> bool {
    beside(token, true).is_some_and(|e| e.kind() == kind)
}

/// A keyword that is a name here: a label, a member, the shorthand entry of a record, a word of a text key.
fn is_label(token: &SyntaxToken) -> bool {
    match token.parent().map(|p| p.kind()) {
        Some(RECORD_ENTRY | ARG | PARAM | FIELD_DEF | KIND_PROPERTY | TEXT_KEY) => true,
        Some(MEMBER_EXPR) => follows(token, DOT),
        _ => false,
    }
}

/// The contextual words that are keywords directly in a node of this kind.
fn contextual(parent: SyntaxKind) -> &'static [&'static str] {
    match parent {
        OUT => &["out"],
        KIND_DECL => &["kind"],
        EXTERN => &["extern"],
        DIM => &["dim"],
        UNIT => &["unit"],
        UNIT_CLAUSE => &["offset", "prefixes"],
        PREFIXES => &["prefixes"],
        SKETCH_EXPR => &["sketch"],
        TITLE_CLAUSE => &["title"],
        LET => &["sealed"],
        PARAM => &["ambient", "resolved", "key"],
        EXCLUSIVE => &["exclusive"],
        PAIRS => &["pairs"],
        FACT_MARKER => &["fact"],
        OF_EXPR => &["of"],
        FROM_CLAUSE => &["from"],
        EXTENDS_CLAUSE => &["extends"],
        THROUGH_CLAUSE => &["through"],
        MEMBER_DEF => &["field", "across", "through"],
        DISCONNECT => &["disconnect"],
        MODULE_TYPE => &["module"],
        _ => &[],
    }
}

/// Whether no other name stands before `token` in its node.
fn is_first_name(token: &SyntaxToken) -> bool {
    let mut before = token.siblings_with_tokens(rowan::Direction::Prev).skip(1);
    !before.any(|e| e.kind() == IDENT)
}

fn word(token: &SyntaxToken) -> Option<Class> {
    let parent = token.parent()?;
    let kind = parent.kind();
    if contextual(kind).contains(&token.text())
        && !precedes(token, COLON)
        && (kind == PARAM || is_first_name(token))
    {
        return Some(Class::Keyword);
    }
    let capital = token.text().starts_with(char::is_uppercase);
    Some(match kind {
        USE | USE_LIST => {
            if capital {
                Class::Type
            } else {
                Class::Namespace
            }
        }
        MODULE if is_first_name(token) => Class::Kind,
        MODULE if follows(token, COLON) => Class::Constant,
        MODULE => {
            if is_component(&parent) {
                Class::Component
            } else {
                Class::Module
            }
        }
        KIND_DECL => Class::Kind,
        STRUCT if is_fact(&parent) => Class::Fact,
        STRUCT | ENUM | TYPE_ALIAS | CONNECTION | DIM | GENERICS | PATH_TYPE => Class::Type,
        INTERFACE => Class::Interface,
        MEANING | MEANING_MEMBER | MEANING_REF | PAIR => Class::Meaning,
        UNIT | UNIT_CLAUSE | PREFIXES => Class::Unit,
        VARIANT => Class::Variant,
        FN => Class::Function,
        PARAM | LAMBDA_PARAM | ARG => Class::Parameter,
        PORT => Class::Port,
        NET => Class::Net,
        THROUGH_CLAUSE => Class::Port,
        // `d: Net` is a net of the interface, `field speed: Frequency` a field.
        MEMBER_DEF if is_first_name(token) => Class::Net,
        FACT_EXPR if precedes(token, COLON2) => Class::Namespace,
        FACT_EXPR => Class::Fact,
        WITH | OUT | FIELD_DEF | KIND_PROPERTY | FACT_MARKER | FACETS_CLAUSE | SIGNATURE_PART
        | SIGNATURE_ITEM | ENTRY | TEXT_KEY | RECORD_ENTRY => Class::Member,
        MEMBER_EXPR if parent.parent().is_some_and(|p| p.kind() == CALL_EXPR) && is_callee(&parent) => {
            Class::Function
        }
        MEMBER_EXPR => Class::Member,
        PAT_FIELD if precedes(token, COLON) => Class::Member,
        NAME_EXPR | NAME_PAT | CALL_PAT | RECORD_PAT if precedes(token, COLON2) => {
            if capital {
                Class::Type
            } else {
                Class::Namespace
            }
        }
        NAME_PAT | CALL_PAT | RECORD_PAT if capital => Class::Variant,
        NAME_PAT | PAT_FIELD => Class::Variable,
        NAME_EXPR if capital => Class::Type,
        NAME_EXPR if is_callee(&parent) => Class::Function,
        _ => return None,
    })
}

fn is_callee(node: &SyntaxNode) -> bool {
    node.parent()
        .is_some_and(|p| p.kind() == CALL_EXPR && p.first_child().as_ref() == Some(node))
}

fn is_component(module: &SyntaxNode) -> bool {
    let mut names = module
        .children_with_tokens()
        .filter_map(SyntaxElement::into_token);
    names
        .find(|t| t.kind() == IDENT)
        .is_some_and(|t| t.text() == "component")
}

fn is_fact(node: &SyntaxNode) -> bool {
    node.children().any(|c| c.kind() == FACT_MARKER)
}
