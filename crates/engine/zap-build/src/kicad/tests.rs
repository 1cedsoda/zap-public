use zap_io::gerber::value::value_text;

use super::{Comp, Net, quote, write};

#[test]
fn quoting() {
    assert_eq!(quote("r1"), "\"r1\"");
    assert_eq!(quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
    assert_eq!(quote("10kΩ"), "\"10kΩ\"");
}

/// A string value is quoted once in the file, not once by `Display` and again by the writer.
#[test]
fn string_values_are_quoted_once() {
    let text = value_text(&zap_model::Value::Str("10k".to_owned()));
    assert_eq!(text, "10k");
    assert_eq!(quote(&text), "\"10k\"");
    assert_eq!(value_text(&zap_model::Value::Int(3)), "3");
}

#[test]
fn file_shape() {
    let comps = vec![Comp {
        reference: "r1".to_owned(),
        value: "10kΩ".to_owned(),
        part: "Resistor".to_owned(),
    }];
    let nets = vec![
        Net {
            name: "out".to_owned(),
            nodes: vec![("r1".to_owned(), "a".to_owned())],
        },
        Net {
            name: "gnd".to_owned(),
            nodes: vec![("r1".to_owned(), "b".to_owned())],
        },
    ];
    let expected = "(export (version \"E\")
  (design
    (source \"src/main.zap\")
    (tool \"zap\"))
  (components
    (comp (ref \"r1\")
      (value \"10kΩ\")
      (libsource (lib \"zap\") (part \"Resistor\") (description \"\"))))
  (nets
    (net (code \"1\") (name \"out\")
      (node (ref \"r1\") (pin \"a\")))
    (net (code \"2\") (name \"gnd\")
      (node (ref \"r1\") (pin \"b\")))))
";
    assert_eq!(write("src/main.zap", &comps, &nets), expected);
}

#[test]
fn empty_design_is_balanced() {
    let text = write("x.zap", &[], &[]);
    assert_eq!(text.matches('(').count(), text.matches(')').count());
    assert!(text.contains("(components)"));
    assert!(text.contains("(nets))"));
}
