//! Semantic tokens: the classes of `zap_syntax::highlight` as standard LSP token types, so
//! that every client colours them, with a modifier that tells the kinds of names apart that LSP has no type for (a theme
//! can select `variable.net` or `class.component`).

use lsp_types::{
    SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokens, SemanticTokensFullOptions,
    SemanticTokensLegend, SemanticTokensOptions,
};
use zap_syntax::highlight::{Class, Token};

use crate::lsp::position::{LineMap, to_u32};

const TYPES: [SemanticTokenType; 16] = [
    SemanticTokenType::COMMENT,
    SemanticTokenType::KEYWORD,
    SemanticTokenType::STRING,
    SemanticTokenType::NUMBER,
    SemanticTokenType::OPERATOR,
    SemanticTokenType::TYPE,
    SemanticTokenType::INTERFACE,
    SemanticTokenType::CLASS,
    SemanticTokenType::VARIABLE,
    SemanticTokenType::DECORATOR,
    SemanticTokenType::FUNCTION,
    SemanticTokenType::PARAMETER,
    SemanticTokenType::PROPERTY,
    SemanticTokenType::ENUM_MEMBER,
    SemanticTokenType::NAMESPACE,
    SemanticTokenType::MACRO,
];

const MODIFIERS: [SemanticTokenModifier; 10] = [
    SemanticTokenModifier::DOCUMENTATION,
    SemanticTokenModifier::READONLY,
    SemanticTokenModifier::new("module"),
    SemanticTokenModifier::new("component"),
    SemanticTokenModifier::new("instance"),
    SemanticTokenModifier::new("port"),
    SemanticTokenModifier::new("net"),
    SemanticTokenModifier::new("meaning"),
    SemanticTokenModifier::new("fact"),
    SemanticTokenModifier::new("unit"),
];

/// What the server says about its tokens when a client connects.
pub fn options() -> SemanticTokensOptions {
    SemanticTokensOptions {
        legend: SemanticTokensLegend {
            token_types: TYPES.to_vec(),
            token_modifiers: MODIFIERS.to_vec(),
        },
        full: Some(SemanticTokensFullOptions::Bool(true)),
        ..SemanticTokensOptions::default()
    }
}

fn kind(class: Class) -> (SemanticTokenType, Option<SemanticTokenModifier>) {
    use SemanticTokenType as T;
    let own = |ty, name| (ty, Some(SemanticTokenModifier::new(name)));
    match class {
        Class::Comment => (T::COMMENT, None),
        Class::DocComment => (T::COMMENT, Some(SemanticTokenModifier::DOCUMENTATION)),
        Class::Keyword | Class::Kind => (T::KEYWORD, None),
        Class::String => (T::STRING, None),
        Class::Date | Class::Number | Class::Quantity => (T::NUMBER, None),
        Class::Operator => (T::OPERATOR, None),
        Class::Type => (T::TYPE, None),
        Class::Interface => (T::INTERFACE, None),
        Class::Module => own(T::CLASS, "module"),
        Class::Component => own(T::CLASS, "component"),
        Class::Instance => own(T::VARIABLE, "instance"),
        Class::Port => own(T::VARIABLE, "port"),
        Class::Net => own(T::VARIABLE, "net"),
        Class::Meaning => own(T::DECORATOR, "meaning"),
        Class::Fact => own(T::MACRO, "fact"),
        Class::Function => (T::FUNCTION, None),
        Class::Parameter => (T::PARAMETER, None),
        Class::Member => (T::PROPERTY, None),
        Class::Variant => (T::ENUM_MEMBER, None),
        Class::Constant => (T::VARIABLE, Some(SemanticTokenModifier::READONLY)),
        Class::Variable => (T::VARIABLE, None),
        Class::Unit => own(T::TYPE, "unit"),
        Class::Namespace => (T::NAMESPACE, None),
    }
}

/// `tokens` of `text` (in source order, each on one line) as LSP sends them: relative to the token before, in UTF-16.
pub fn semantic_tokens(text: &str, tokens: &[Token]) -> SemanticTokens {
    let map = LineMap::new(text);
    let mut data = Vec::with_capacity(tokens.len());
    let (mut line, mut column) = (0, 0);
    for token in tokens {
        let range = map.range(token.start, token.end);
        let (ty, modifier) = kind(token.class);
        let Some(token_type) = TYPES.iter().position(|t| *t == ty) else {
            continue;
        };
        let modifier = modifier.and_then(|m| MODIFIERS.iter().position(|other| *other == m));
        if range.start.line != line {
            column = 0;
        }
        data.push(SemanticToken {
            delta_line: range.start.line - line,
            delta_start: range.start.character - column,
            length: range.end.character.saturating_sub(range.start.character),
            token_type: to_u32(token_type),
            token_modifiers_bitset: modifier.map_or(0, |bit| 1 << bit),
        });
        (line, column) = (range.start.line, range.start.character);
    }
    SemanticTokens {
        result_id: None,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::{Class, MODIFIERS, TYPES, kind};

    #[test]
    fn the_legend_has_every_type_and_modifier() {
        for class in Class::ALL {
            let (ty, modifier) = kind(*class);
            assert!(TYPES.contains(&ty), "{class:?}");
            assert!(modifier.is_none_or(|m| MODIFIERS.contains(&m)), "{class:?}");
        }
    }
}
