use zap_base::world::Date;

use super::SessionDate;

const DAY: u64 = 86_400;

#[test]
fn only_the_current_day_follows_the_clock() {
    let day = |d| Date::new(1970, 1, d).unwrap();
    let first = SessionDate::Current(day(1));
    assert_eq!(first.at(DAY - 1), first);
    assert_eq!(first.at(DAY), SessionDate::Current(day(2)));
    assert_eq!(SessionDate::Stated(day(1)).at(DAY), SessionDate::Stated(day(1)));
    assert_eq!(SessionDate::Undated.at(DAY), SessionDate::Undated);
    assert_eq!(first.at(u64::MAX), first, "beyond the calendar");
    assert_eq!(first.inputs().today(), Some(day(1)));
    assert_eq!(SessionDate::Undated.inputs().today(), None);
}
