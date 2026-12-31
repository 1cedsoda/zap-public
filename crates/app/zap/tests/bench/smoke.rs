//! The small size once through every phase: the generated design must compile without errors, so the
//! baseline measures real work and not an early exit.

use crate::suite::Args;
use crate::suite::run::{Phase, Size, measure};

#[test]
fn small_size_runs_every_phase_without_errors() {
    let m = match measure(&Size::small(), 1, false) {
        Ok(m) => m,
        Err(error) => panic!("{error}"),
    };
    assert!(m.errors.is_empty(), "{:#?}", m.errors);
    for phase in Phase::ALL {
        assert_eq!(m.samples.get(&phase).map(Vec::len), Some(1), "{}", phase.name());
    }
    assert!(m.instances >= 45, "{} instances", m.instances);
    assert!(m.nets > 0);
    // The edit of one block file is a change that something has to follow.
    assert!(m.runs.fragments >= 1);
}

#[test]
fn json_and_table_name_every_phase() {
    let m = match measure(&Size::small(), 1, false) {
        Ok(m) => m,
        Err(error) => panic!("{error}"),
    };
    let measurements = [m];
    let table = crate::suite::report::table(&measurements);
    let json = crate::suite::report::json(&measurements);
    for phase in Phase::ALL {
        assert!(table.contains(phase.name()), "{table}");
        assert!(json.contains(&format!("\"{}\":", phase.name())), "{json}");
    }
}

#[test]
fn arguments() {
    let parse = |args: &[&str]| Args::parse(args.iter().map(|s| (*s).to_owned()));
    let all = parse(&[]).ok().map(|a| a.sizes.len());
    assert_eq!(all, Some(3));
    let some = parse(&["--size", "small,large", "--repeat=3", "--json"]).ok();
    assert_eq!(
        some.as_ref().map(|a| (a.sizes.len(), a.repeat, a.json)),
        Some((2, 3, true))
    );
    let custom = parse(&["--blocks", "20", "--files", "3"]).ok();
    assert_eq!(
        custom.map(|a| a.sizes.iter().map(|s| s.name.clone()).collect::<Vec<_>>()),
        Some(vec!["custom".to_owned()])
    );
    assert!(parse(&["--size", "huge"]).is_err());
    assert!(parse(&["--files", "3"]).is_err());
}
