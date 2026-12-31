use proptest::prelude::*;

use super::{Key, Path, Segment, Sym};

fn p(text: &str) -> Path {
    Path::parse(text).expect("valid path")
}

#[test]
fn display_and_parse_round_trip() {
    for text in [
        "",
        "a",
        "a.b",
        "led[3]",
        "tap[\"mid\"]",
        "chan[Ch::A].x",
        "a.b[0][1].c",
        "[0].a",
        "board[(0, 1)].r1",
        "via[(-2, 1)][-3]",
        "[\"x\"]",
        "u#decouple.c[\"vdd\"]",
        "led[2]#a.b#c.d",
    ] {
        assert_eq!(p(text).to_string(), text);
    }
}

#[test]
fn parse_rejects_malformed_text() {
    for text in [
        ".a",
        "a.",
        "a..b",
        "a[",
        "a[]",
        "a b",
        "a[\"x]",
        "[0]a",
        "a[\"x\"y]",
        "a[\"x",
        "#a.b",
        "a#b",
        "a[()]",
        "a[(0,1)]",
        "a[(0, x)]",
        "a[-]",
        "a#.b",
        "a.#b.c",
    ] {
        assert!(Path::parse(text).is_none(), "{text}");
    }
}

#[test]
fn what_a_transform_made_stands_beside_its_origin() {
    assert_eq!(p("m.u[2]#decouple.c[\"vdd\"]").scope(), Some(p("m")));
    assert_eq!(p("u#a.b#c.d").scope(), Some(Path::root()));
    assert_eq!(p("u#a.b.c").scope(), Some(p("u#a.b")));
    assert_eq!(p("m.u#a.b.c").name_depth(), 3);
    assert!(!p("u#a.b").starts_with(&p("u")));
    assert!(p("u#a.b.c").starts_with(&p("u#a.b")));
    assert_eq!(Path::root().scope(), None);
}
/// Values that printed to text reading back as another path, or not at all (review finding 2).
#[test]
fn awkward_keys_and_leading_selectors_read_back() {
    for path in [
        Path::root().child("t").key(Key::Name("a]b".into())),
        Path::root().child("t").key(Key::Name("x\"y".into())),
        Path::root().child("t").key(Key::Name("back\\slash".into())),
        Path::root().child("t").key(Key::Name(String::new().into())),
        Path::root().index(0).child("a"),
        Path::root().key(Key::Atom("A".into())),
    ] {
        assert_eq!(Path::parse(&path.to_string()), Some(path.clone()), "{path}");
    }
}

#[test]
fn segments_that_cannot_read_back_are_rejected() {
    assert!(Segment::atom("3").is_err());
    assert!(Segment::name("a.b").is_err());
    assert!(Segment::name("").is_err());
    assert!(Path::root().try_child("x y").is_err());
    assert!(Path::try_from_segments(vec![Segment::Key(Key::Atom("12".into()))]).is_err());
    assert!(!Path::root().child("a.b").is_valid());
    let ok = Path::try_from_segments(vec![
        Segment::name("a").expect("name"),
        Segment::atom("Ch::A").expect("atom"),
        Segment::Index(7),
    ])
    .expect("valid");
    assert_eq!(ok.to_string(), "a[Ch::A][7]");
}

fn segment() -> impl Strategy<Value = Segment> {
    prop_oneof![
        "[a-zA-Z_][a-zA-Z0-9_]{0,6}".prop_map(|s| Segment::Name(s.into())),
        "[0-9]{1,3}".prop_map(|s| Segment::Name(s.into())),
        any::<u32>().prop_map(Segment::Index),
        "[A-Za-z_:][A-Za-z0-9_:]{0,6}".prop_map(|a| Segment::Key(Key::Atom(a.into()))),
        any::<String>().prop_map(|n| Segment::Key(Key::Name(n.into()))),
    ]
}

proptest! {
    #[test]
    fn display_then_parse_is_the_identity(segments in proptest::collection::vec(segment(), 0..6)) {
        let path = Path::try_from_segments(segments).expect("generated segments are valid");
        prop_assert_eq!(Path::parse(&path.to_string()), Some(path));
    }
}

#[test]
fn builders_produce_segments() {
    let path = Path::root()
        .child("psu")
        .index(2)
        .key(Key::Name("mid".into()))
        .child("r");
    assert_eq!(path.to_string(), "psu[2][\"mid\"].r");
    assert_eq!(path.last(), Some(&Segment::Name("r".into())));
    assert_eq!(
        path.parent().map(|q| q.to_string()),
        Some("psu[2][\"mid\"]".to_owned())
    );
    assert_eq!(path.name_depth(), 2);
    assert!(Path::root().parent().is_none());
}

#[test]
fn a_path_sorts_before_everything_below_it() {
    let mut paths = [p("b"), p("a.z"), p("a[1]"), p("a"), p("a[0].x"), p("a[0]")];
    paths.sort();
    let printed: Vec<String> = paths.iter().map(ToString::to_string).collect();
    assert_eq!(printed, ["a", "a.z", "a[0]", "a[0].x", "a[1]", "b"]);
    assert!(p("a[0].x").starts_with(&p("a[0]")));
    assert!(!p("ab").starts_with(&p("a")));
}

#[test]
fn indices_order_numerically_and_keys_by_name() {
    assert!(p("x[2]") < p("x[10]"));
    assert!(p("x[\"a\"]") < p("x[\"b\"]"));
    assert_eq!(p("a").join(&p("b[1]")), p("a.b[1]"));
}

#[test]
fn texts_order_as_strings_whatever_their_length() {
    let texts = [
        "",
        "a",
        "a\0",
        "a\0b",
        "ab",
        "abcdefg",
        "abcdefgh",
        "abcdefgh\0",
        "abcdefgha",
        "abcdefgi",
        "ä",
        "z",
    ];
    for a in texts {
        for b in texts {
            let (x, y) = (Sym::from(a), Sym::from(b));
            assert_eq!(x.cmp(&y), a.cmp(b), "{a:?} {b:?}");
            assert_eq!(x == y, a == b, "{a:?} {b:?}");
        }
    }
}

#[test]
fn paths_are_joined_and_cut_segment_by_segment() {
    let path = p("a.b[0].c");
    assert_eq!(p("a").join(&p("b[0].c")), path);
    assert_eq!(
        (Path::root().join(&path), path.join(&Path::root())),
        (path.clone(), path.clone())
    );
    assert_eq!(path.parent(), Some(p("a.b[0]")));
    for (of, scope) in [
        ("a.b[0].c", Some("a.b[0]")),
        ("a.b[0][1]", Some("a")),
        ("a", Some("")),
        ("", None),
    ] {
        assert_eq!(p(of).scope(), scope.map(p), "{of}");
    }
    let made = p("a.b").with(Segment::Made("f".into())).child("c");
    // What a function made stands beside the object it was made for.
    assert_eq!(made.scope(), Some(p("a")));
}
