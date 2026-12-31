use super::Rel;
use crate::sdk::units::{kohm, volt};

fn text(rel: Rel) -> String {
    rel.text().expect("valid")
}

#[test]
fn relations_are_written_as_zap() {
    assert_eq!(text(Rel::equal("a", "b.c")), "a = b.c");
    assert_eq!(
        text(Rel::sum("total", ["r_hi.value", "r_lo.value"])),
        "total = r_hi.value + r_lo.value"
    );
    assert_eq!(text(Rel::difference("v", "a", "b")), "v = a - b");
    assert_eq!(
        text(Rel::linear("v", [(3, "a"), (-2, "b")], volt(1))),
        "v = 3 * a - 2 * b + (1V)"
    );
    assert_eq!(text(Rel::product("p", ["v", "i"])), "p = v * i");
    assert_eq!(text(Rel::quotient("i", "v", "r")), "i = v / r");
    assert_eq!(text(Rel::scale("v", kohm(1), "i")), "v = (1kOhm) * i");
    assert_eq!(
        text(Rel::monomial("p", [(2, "v"), (-1, "r")], volt(1))),
        "p = (1V) * v^2 / r"
    );
    assert_eq!(text(Rel::min("m", ["a", "b", "c"])), "m = min(a, min(b, c))");
    assert_eq!(text(Rel::max("m", ["a", "b"])), "m = max(a, b)");
    assert_eq!(text(Rel::le("a", "b")), "a in <= b");
    assert_eq!(text(Rel::ge("headroom", "dropout")), "headroom in >= dropout");
    assert_eq!(text(Rel::equal("ch[A].x", "ch[A].y")), "ch[A].x = ch[A].y");
}

#[test]
fn a_bad_path_is_misuse() {
    assert_eq!(
        Rel::equal("a..b", "c").text().expect_err("path").code(),
        "sdk.invalid_path"
    );
}
