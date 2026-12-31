use lsp_types::Position;

use crate::lsp::position::LineMap;

#[test]
fn round_trip_ascii() {
    let text = "ab\ncd\n";
    let map = LineMap::new(text);
    assert_eq!(map.position(4), Position::new(1, 1));
    assert_eq!(map.offset(Position::new(1, 1)), 4);
    assert_eq!(map.position(6), Position::new(2, 0));
}

#[test]
fn utf16_columns() {
    // `Ω` is two bytes and one UTF-16 unit, `𝄞` four bytes and two units.
    let text = "aΩb𝄞c\n";
    let map = LineMap::new(text);
    let c = text.find('c').unwrap() as u32;
    assert_eq!(map.position(c), Position::new(0, 5));
    assert_eq!(map.offset(Position::new(0, 5)), c);
    let b = text.find('b').unwrap() as u32;
    assert_eq!(map.offset(Position::new(0, 2)), b);
}

#[test]
fn clamping() {
    let text = "ab\r\ncd";
    let map = LineMap::new(text);
    assert_eq!(map.offset(Position::new(0, 9)), 2);
    assert_eq!(map.offset(Position::new(7, 0)), text.len() as u32);
    assert_eq!(map.full_range().end, Position::new(1, 2));
}
