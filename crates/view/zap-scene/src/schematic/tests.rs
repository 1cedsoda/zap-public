use std::collections::BTreeSet;

use crate::PickId;
use zap_model::Path;

use super::{PickTarget, assign_picks, pick_id};

fn p(text: &str) -> Path {
    Path::parse(text).unwrap()
}

#[test]
fn an_id_is_the_hash_of_what_it_names() {
    // The constants of FNV-1a 64, written out so a change of the hash is seen here.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in b"instance:u1" {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    }
    assert_eq!(pick_id(&PickTarget::Instance(p("u1"))), PickId(h));
}

#[test]
fn an_id_does_not_depend_on_the_other_targets() {
    let u1 = PickTarget::Instance(p("u1"));
    let alone: BTreeSet<PickTarget> = [u1.clone()].into();
    let many: BTreeSet<PickTarget> = [
        u1.clone(),
        PickTarget::Pin(p("u1.a")),
        PickTarget::Net("gnd".to_owned()),
        PickTarget::Instance(p("r9")),
    ]
    .into();
    let (_, a) = assign_picks(alone);
    let (picks, b) = assign_picks(many);
    assert_eq!(a.get(&u1), b.get(&u1));
    assert_eq!(picks.len(), 4);
    assert!(b.iter().all(|(t, id)| picks.get(id) == Some(t)));
}
