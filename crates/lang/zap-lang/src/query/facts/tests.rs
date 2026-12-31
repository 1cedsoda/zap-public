use std::sync::Arc;

use super::super::super::program::{DefId, FileIx};
use super::super::path::Path;
use super::super::value::{Loc, Struct};
use super::{Fact, Facts, Identity, Site, Subject};

fn site(function: &str, subject: &str, keys: &[(&str, Option<&str>)]) -> Identity {
    Identity::Site(Arc::new(Site {
        function: function.into(),
        subject: Some(Subject::Path(Path::name(subject))),
        keys: keys
            .iter()
            .map(|(n, v)| ((*n).into(), v.map(Into::into)))
            .collect(),
        element: None,
    }))
}

fn fact(facet: &str, identity: Identity, start: u32) -> Fact {
    Fact {
        meaning: None,
        identity,
        facet: facet.into(),
        value: Arc::new(Struct {
            def: DefId::NONE,
            fields: Vec::new(),
            site: None,
            call: None,
        }),
        loc: Loc {
            file: FileIx(0),
            stmt: 0,
            start,
            end: start + 1,
        },
        guard: None,
        patched: Vec::new(),
        by: None,
    }
}

#[test]
fn identities_read_as_the_spec_writes_them() {
    assert_eq!(Identity::Named(Path::name("gnd_top")).to_string(), "#gnd_top");
    assert_eq!(site("place", "r_fb", &[]).to_string(), "#place@r_fb");
    let near = site("near", "c", &[("b", Some("u1.vdd"))]);
    assert_eq!(near.to_string(), "#near@c(b: u1.vdd)");
    let align = Site {
        function: "align".into(),
        subject: Some(Subject::List([Path::name("a"), Path::name("b")].into())),
        keys: Vec::new(),
        element: None,
    };
    assert_eq!(align.to_string(), "align@[a, b]");
}

#[test]
fn one_name_per_facet() {
    let mut facts = Facts::default();
    assert!(facts.emit(fact("layout", site("place", "r", &[]), 1)).is_ok());
    assert!(facts.emit(fact("schematic", site("place", "r", &[]), 2)).is_ok());
    let again = facts.emit(fact("layout", site("place", "r", &[]), 3));
    assert_eq!(again.map_err(|loc| loc.start), Err(1));
    assert_eq!(facts.len(), 2);
    assert_eq!(facts.find(None, &site("place", "r", &[])).len(), 2);
    assert_eq!(facts.find(Some("layout"), &site("place", "r", &[])).len(), 1);
}

#[test]
fn keys_may_be_left_out() {
    let mut facts = Facts::default();
    for other in ["x", "y"] {
        let near = site("near", "c", &[("b", Some(other))]);
        assert!(facts.emit(fact("any", near, 0)).is_ok());
    }
    assert_eq!(facts.find(None, &site("near", "c", &[])).len(), 2);
    assert_eq!(facts.find(None, &site("near", "c", &[("b", Some("y"))])).len(), 1);
}
