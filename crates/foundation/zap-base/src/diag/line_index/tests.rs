use super::{LineCol, LineIndex};

#[test]
fn lines_and_columns() {
    let index = LineIndex::new("ab\ncd\n");
    assert_eq!(index.line_count(), 3);
    assert_eq!(index.line_col(0), LineCol { line: 0, column: 0 });
    assert_eq!(index.line_col(2), LineCol { line: 0, column: 2 });
    assert_eq!(index.line_col(3), LineCol { line: 1, column: 0 });
    assert_eq!(index.line_col(4), LineCol { line: 1, column: 1 });
    assert_eq!(index.line_col(6), LineCol { line: 2, column: 0 });
    assert_eq!(index.line_col(99), LineCol { line: 2, column: 0 });
    assert_eq!(index.line_col(4).to_string(), "2:2");
}

#[test]
fn columns_count_chars() {
    let index = LineIndex::new("äb\nc");
    assert_eq!(index.line_col(2), LineCol { line: 0, column: 1 });
    // Inside `ä` clamps to its first byte.
    assert_eq!(index.line_col(1), LineCol { line: 0, column: 0 });
    assert_eq!(index.offset(LineCol { line: 0, column: 1 }), Some(2));
}

#[test]
fn line_text_excludes_line_break() {
    let index = LineIndex::new("one\r\ntwo\n\nlast");
    assert_eq!(index.line_text(0), Some("one"));
    assert_eq!(index.line_text(1), Some("two"));
    assert_eq!(index.line_text(2), Some(""));
    assert_eq!(index.line_text(3), Some("last"));
    assert_eq!(index.line_text(4), None);
    assert_eq!(index.line_start(1), Some(5));
    assert_eq!(index.line_range(0), Some(0..3));
}

#[test]
fn offset_round_trips_and_clamps_column() {
    let text = "let a = 1\n  b\n";
    let index = LineIndex::new(text);
    for offset in 0..=u32::try_from(text.len()).unwrap_or(0) {
        assert_eq!(index.offset(index.line_col(offset)), Some(offset));
    }
    assert_eq!(index.offset(LineCol { line: 1, column: 40 }), Some(13));
    assert_eq!(index.offset(LineCol { line: 5, column: 0 }), None);
}

#[test]
fn empty_text() {
    let index = LineIndex::new("");
    assert_eq!(index.line_count(), 1);
    assert_eq!(index.line_col(5), LineCol { line: 0, column: 0 });
    assert_eq!(index.line_text(0), Some(""));
}

#[test]
fn columns_in_each_encoding() {
    use super::Encoding;
    // `ä` is 2 UTF-8 bytes and 1 UTF-16 unit, `😀` 4 bytes and 2 units.
    let text = "ä😀b\nc";
    let index = LineIndex::new(text);
    assert_eq!(index.text(), text);
    let b = u32::try_from(text.find('b').unwrap()).unwrap();
    let cases = [(Encoding::Utf8, 6), (Encoding::Utf16, 3), (Encoding::Chars, 2)];
    for (encoding, column) in cases {
        let position = LineCol { line: 0, column };
        assert_eq!(index.line_col_in(b, encoding), position, "{encoding:?}");
        assert_eq!(index.offset_in(position, encoding), Some(b), "{encoding:?}");
    }
    assert_eq!(index.line_of(0), 0);
    assert_eq!(index.line_of(b + 2), 1);
    assert_eq!(index.line_of(99), 1);
}
