use super::*;

#[test]
fn fields_are_read_whatever_their_case_and_code_page() {
    let r = Record::parse(
        b"|RECORD=1|Text=220\xD6|%UTF8%Text=220\xCE\xA9|UNICODE=EXISTS|UNICODE__NAME=65,937|Name=A?\0",
    );
    assert_eq!(r.int("RECORD"), 1);
    assert_eq!(r.text("TEXT"), "220Ω");
    assert_eq!(r.text("NAME"), "AΩ");
    assert_eq!(decode(b"1\x80 \xB5F"), "1€ µF");
}

#[test]
fn lengths_are_exact() {
    let r = Record::parse(b"|X=39.3701mil|Y=-0.00005mil|Z=1E1|C=1,5mil|W=44|W_FRAC=35626|BAD=mil");
    assert_eq!(r.length("X"), Some(Units(393_701)));
    assert_eq!(r.length("X").unwrap().nm(), Nm(1_000_001));
    assert_eq!(r.length("Y"), Some(Units(-1)));
    assert_eq!(r.length("Z"), Some(Units(100_000)));
    assert_eq!(r.length("C"), Some(Units(15_000)));
    assert_eq!(r.length("BAD"), None);
    assert_eq!(r.grid("W"), Units(4_435_626));
    assert_eq!(Units(100_000).nm(), Nm(254_000));
}

#[test]
fn blocks_end_where_they_say() {
    let mut reader = Reader::new("Nets6", b"\x03\0\0\0abc\x05\0\0\0de");
    assert_eq!(reader.block().unwrap().0, b"abc");
    assert_eq!(
        reader.block().unwrap_err(),
        AltiumError::record("Nets6".to_owned(), 11)
    );
    let block = Block(b"\x02AB\x10\x27\0\0");
    assert_eq!(block.short_text(), "AB");
    assert_eq!(block.units(3), Some(Units(10_000)));
    assert_eq!(block.units(4), None);
    assert!(block.after(20).0.is_empty());
}
