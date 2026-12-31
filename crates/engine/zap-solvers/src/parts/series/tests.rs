use super::{Made, SHIPPED, read};

#[test]
fn every_series_that_ships_can_be_read() {
    for (file, text) in SHIPPED {
        let series = read(text).unwrap_or_else(|e| panic!("{file}: {}", e.told()));
        let count = match &series.made {
            Made::Resistors(of) => of.sizes.len().min(of.grades.len()),
            Made::Capacitors(of) => of.ratings.len(),
        };
        assert!(count > 0, "{file} makes nothing");
    }
}

#[test]
fn a_wrong_value_is_named() {
    let (_, yageo) = SHIPPED[0];
    for (from, to, named) in [
        ("I0402", "I0403", "I0403"),
        ("62.5m", "62.5x", "62.5x"),
        ("\"E96\"", "\"E97\"", "E97"),
        ("format = 1", "format = 2", "format"),
    ] {
        let error = read(&yageo.replace(from, to)).expect_err(to);
        assert!(error.told().contains(named), "{to}: {}", error.told());
    }
}
