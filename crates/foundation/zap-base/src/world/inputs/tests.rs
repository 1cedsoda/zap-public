use super::*;

#[test]
fn dates() {
    let date = Date::parse("2026-12-14").unwrap();
    assert_eq!((date.year(), date.month(), date.day()), (2026, 12, 14));
    assert_eq!(date.to_string(), "2026-12-14");
    assert!(Date::parse("2024-02-29").is_ok());
    assert!(Date::parse("2000-02-29").is_ok());
    let bad = [
        "2023-02-29",
        "1900-02-29",
        "2026-13-01",
        "2026-00-10",
        "2026-04-31",
        "2026-1-01",
        "26-12-14",
        "2026/12/14",
        "+026-12-14",
    ];
    for bad in bad {
        assert_eq!(Date::parse(bad).unwrap_err().code(), "world.date", "{bad}");
    }
    assert!(Date::new(10000, 1, 1).is_err());
}

#[test]
fn inputs_are_explicit_and_ordered() {
    let inputs = Inputs::new()
        .with_today(Date::new(2026, 1, 2).unwrap())
        .with_input("variant", "b")
        .with_input("fab", "jlc");
    assert_eq!(inputs.today(), Some(Date::new(2026, 1, 2).unwrap()));
    assert_eq!(inputs.get("fab"), Some("jlc"));
    assert_eq!(inputs.get("missing"), None);
    let names: Vec<&str> = inputs.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["fab", "variant"]);
    assert_eq!(Inputs::new().today(), None);
}

#[test]
fn a_date_of_unix_seconds() {
    let day = |seconds| Date::from_unix_seconds(seconds).unwrap().to_string();
    assert_eq!(day(0), "1970-01-01");
    assert_eq!(day(-1), "1969-12-31");
    assert_eq!(day(951_782_399), "2000-02-28");
    assert_eq!(day(951_782_400), "2000-02-29");
    assert_eq!(day(951_868_800), "2000-03-01");
    assert_eq!(day(1_798_070_400), "2026-12-24");
    assert!(Date::from_unix_seconds(i64::MAX).is_err());
}

#[test]
fn days_after_a_date() {
    let after = |text, days| Date::parse(text).unwrap().after_days(days).map(|d| d.to_string());
    assert_eq!(after("2026-12-25", 30).unwrap(), "2027-01-24");
    assert_eq!(after("2024-02-28", 1).unwrap(), "2024-02-29");
    assert_eq!(after("2023-03-01", 0).unwrap(), "2023-03-01");
    assert_eq!(after("0000-01-01", 366).unwrap(), "0001-01-01");
    assert_eq!(after("9999-12-31", 1), None);
}
