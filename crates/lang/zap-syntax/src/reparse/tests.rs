use zap_base::diag::FileId;

use super::*;

const TEXT: &str = "\
use std::units::*

/// A divider.
module Div(ratio: Ratio = 0.5) {
  port top: Net
  let r = Resistor(value: 10kΩ ± 1%) { a: top, b: top }
}

let a = 1V .. 2V
let b = \"{a} x\"
";

fn edit(start: usize, end: usize, insert: &str) -> TextEdit {
    TextEdit {
        start: start as u32,
        end: end as u32,
        insert: insert.to_owned(),
    }
}

#[test]
fn an_edit_inside_one_declaration_shares_the_others() {
    let old = parse(FileId(1), TEXT);
    let at = TEXT.find("1V ..").unwrap();
    let e = edit(at, at + 2, "1.5V");
    let new_text = e.apply(TEXT).unwrap();
    let fast = incremental(&old, &e, &new_text).expect("fast path");
    assert_eq!(fast, parse(FileId(1), &new_text));
    let module = |p: &Parse| {
        let green = p
            .green()
            .children()
            .filter_map(NodeOrToken::into_node)
            .nth(1)
            .unwrap();
        green as *const rowan::GreenNodeData
    };
    assert_eq!(module(&old), module(&fast));
}

#[test]
fn every_small_edit_equals_a_full_parse() {
    let old = parse(FileId(1), TEXT);
    for (at, c) in TEXT.char_indices() {
        for e in [
            edit(at, at + c.len_utf8(), ""),
            edit(at, at, "{"),
            edit(at, at, "\""),
            edit(at, at, "\n"),
            edit(at, at, "let"),
        ] {
            let new_text = e.apply(TEXT).unwrap();
            assert_eq!(old.reparse(TEXT, &e), parse(FileId(1), &new_text), "{e:?}");
        }
    }
}

#[test]
fn an_edit_outside_the_text_changes_nothing() {
    let old = parse(FileId(1), TEXT);
    assert_eq!(old.reparse(TEXT, &edit(TEXT.len() + 1, TEXT.len() + 2, "x")), old);
}
