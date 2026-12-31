use zap_base::world::Date;

use super::{Difference, Inputs, Kind, Manifest, Sums, checksum, differences};

fn sums(all: &[(&str, &str)]) -> Sums {
    let all = all
        .iter()
        .map(|(name, text)| ((*name).to_owned(), checksum(text.as_bytes())));
    all.collect()
}

#[test]
fn a_manifest_reads_back_and_says_the_same_twice() {
    let inputs = Inputs {
        sources: sums(&[("src/main.zap", "a"), ("zap.toml", "b")]),
        locks: sums(&[("zap.lock/select/Main.toml", "c")]),
        ..Inputs::default()
    };
    let date = Date::parse("2026-12-28").unwrap();
    let mut manifest = Manifest::new("board/v1", "Series", (date, "0123abcd"), inputs);
    manifest.outputs = sums(&[("fab/board-F_Cu.gbr", "d"), ("board-fab.zip", "e")]);
    let text = manifest.text().unwrap();
    assert_eq!(Manifest::parse(&text).as_ref(), Ok(&manifest));
    assert_eq!(manifest.text().unwrap(), text);
    assert_eq!(manifest.day(), Some(date));
    assert_eq!(Manifest::path("board/v1"), "releases/board/v1.toml");
    let newer = text.replace("format = 1", "format = 2");
    assert!(Manifest::parse(&newer).unwrap_err().contains("format is 2"));
}

#[test]
fn every_name_with_another_checksum_is_told() {
    let was = sums(&[("a", "1"), ("b", "1"), ("c", "1")]);
    let is = sums(&[("a", "1"), ("b", "2"), ("d", "1")]);
    let told = |name: &str, kind| Difference {
        of: "outputs",
        name: name.to_owned(),
        kind,
    };
    assert_eq!(
        differences("outputs", &was, &is),
        [
            told("b", Kind::Changed),
            told("c", Kind::Gone),
            told("d", Kind::New)
        ]
    );
    assert!(differences("outputs", &was, &was).is_empty());
}
