use super::*;

#[test]
fn pin_and_net_names() {
    assert_eq!(ident("~{RESET}", true), "reset_n");
    assert_eq!(ident("D+", true), "d_p");
    assert_eq!(ident("D-", true), "d_n");
    assert_eq!(ident("/sheet/SDA", true), "sheet_sda");
    assert_eq!(ident("Net-(R1-Pad1)", true), "net_r1_pad1");
    assert_eq!(ident("~", true), "");
    assert_eq!(ident("+3V3", true), "p_3v3");
    assert_eq!(ident("Device:R_Small", false), "Device_R_Small");
}

#[test]
fn scopes_make_names_unique_and_legal() {
    let mut s = Scope::new();
    assert_eq!(s.fresh("gnd", "n"), "gnd");
    assert_eq!(s.fresh("gnd", "n"), "gnd_2");
    assert_eq!(s.fresh("", "p1"), "p1");
    assert_eq!(s.fresh("3v3", "n"), "_3v3");
    assert_eq!(s.fresh("in", "n"), "in_");
    // The names the written files use.
    assert_eq!(s.fresh("track", "n"), "track_");
}

#[test]
fn strings_escape() {
    assert_eq!(string("a \"b\" \\ c\nd"), "\"a \\\"b\\\" \\\\ c d\"");
    // A brace in the text is no expression.
    assert_eq!(string("{REF}"), "\"{{REF}}\"");
}
