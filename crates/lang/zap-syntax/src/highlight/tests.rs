use zap_base::diag::FileId;

use super::{Class, classes};
use crate::parse;

/// The classes of the words `wanted` names, in source order; a word may occur more than once.
fn check(text: &str, wanted: &[(&str, Option<Class>)]) {
    let parsed = parse(FileId(0), text);
    assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
    let tokens = classes(&parsed);
    let mut from = 0;
    for (word, class) in wanted {
        let at = from + text[from..].find(word).unwrap_or_else(|| panic!("no `{word}`"));
        let found = tokens.iter().find(|t| t.start as usize == at);
        assert_eq!(found.map(|t| t.class), *class, "`{word}` at {at} of {text}");
        if let Some(token) = found {
            assert_eq!(&text[at..token.end as usize], *word);
        }
        from = at + word.len();
    }
}

#[test]
fn names_have_the_class_of_their_declaration() {
    check(
        "/// d\nboard Main(n: Int = 2) {\n  port vin: Power is Supply\n  net sw\n  let r = Resistor(value: 10 kΩ)\n}\n",
        &[
            ("/// d", Some(Class::DocComment)),
            ("board", Some(Class::Kind)),
            ("Main", Some(Class::Module)),
            ("n", Some(Class::Parameter)),
            ("Int", Some(Class::Type)),
            ("2", Some(Class::Number)),
            ("port", Some(Class::Keyword)),
            ("vin", Some(Class::Port)),
            ("is", Some(Class::Keyword)),
            ("Supply", Some(Class::Meaning)),
            ("sw", Some(Class::Net)),
            ("r", Some(Class::Variable)),
            ("Resistor", Some(Class::Type)),
            ("value", Some(Class::Parameter)),
            ("10 kΩ", Some(Class::Quantity)),
        ],
    );
    check(
        "component R() {}\nfact(layout) struct place { at: Point }\nfn f(x: Int) -> Int { x }\n",
        &[
            ("component", Some(Class::Kind)),
            ("R", Some(Class::Component)),
            ("fact", Some(Class::Keyword)),
            ("place", Some(Class::Fact)),
            ("at", Some(Class::Member)),
            ("fn", Some(Class::Keyword)),
            ("f", Some(Class::Function)),
            ("x", Some(Class::Parameter)),
        ],
    );
}

#[test]
fn contextual_words_are_keywords_only_in_their_place() {
    check(
        "module A(key key: Int, title: Int) title \"t\" {\n  out out: Int = title\n  let of = pins of key\n}\n",
        &[
            ("key", Some(Class::Keyword)),
            ("key", Some(Class::Parameter)),
            ("title", Some(Class::Parameter)),
            ("title", Some(Class::Keyword)),
            ("out", Some(Class::Keyword)),
            ("out", Some(Class::Member)),
            ("title", None),
            ("of", Some(Class::Variable)),
            ("of", Some(Class::Keyword)),
            ("key", None),
        ],
    );
}

#[test]
fn a_keyword_as_a_label_is_a_name() {
    check(
        "let a = f(from: 1, in: b.or(2)) \nlet c = { when: true, because }\n",
        &[
            ("in", Some(Class::Parameter)),
            ("or", Some(Class::Function)),
            ("when", Some(Class::Member)),
            ("true", Some(Class::Keyword)),
            ("because", Some(Class::Member)),
        ],
    );
}

#[test]
fn a_string_is_coloured_around_its_expressions() {
    check(
        "let a = \"n {b + 1} m\"\n",
        &[
            ("\"n {", Some(Class::String)),
            ("+", Some(Class::Operator)),
            ("1", Some(Class::Number)),
            ("} m\"", Some(Class::String)),
        ],
    );
}

#[test]
fn a_half_typed_file_keeps_its_colours() {
    let text = "module A() {\n  let r = Resistor(value: \n  net x\n}\n";
    let tokens = classes(&parse(FileId(0), text));
    let class_of = |word: &str| {
        let at = text.find(word).unwrap() as u32;
        tokens.iter().find(|t| t.start == at).map(|t| t.class)
    };
    assert_eq!(class_of("net"), Some(Class::Keyword));
    assert_eq!(class_of("x\n"), Some(Class::Net));
}

#[test]
fn class_names_round_trip() {
    for class in Class::ALL {
        assert_eq!(Class::from_name(class.name()), Some(*class));
    }
}
