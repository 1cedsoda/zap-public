use core::fmt;
use std::collections::BTreeMap;

use crate::world::ParseError;

#[cfg(test)]
mod tests;

/// A calendar day (proleptic Gregorian), years 0 to 9999.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    pub fn new(year: u16, month: u8, day: u8) -> Result<Date, ParseError> {
        if year <= 9999 && (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month) {
            Ok(Date { year, month, day })
        } else {
            Err(ParseError::date(format!("{year:04}-{month:02}-{day:02}")))
        }
    }

    /// The day `seconds` after the start of 1970 (UTC) are in; add a zone's offset for the day there.
    pub fn from_unix_seconds(seconds: i64) -> Result<Date, ParseError> {
        // Days are counted from the first of March of the year 0, so that a leap day ends its year; an era is the
        // 400 years after which the calendar repeats.
        let days = seconds.div_euclid(86_400) + 719_468;
        let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
        let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
        let day = day - (365 * year + year / 4 - year / 100);
        let month = (5 * day + 2) / 153;
        let first = (153 * month + 2) / 5;
        let (year, month) = match month {
            0..=9 => (year, month + 3),
            _ => (year + 1, month - 9),
        };
        let year = era * 400 + year;
        match (
            u16::try_from(year),
            u8::try_from(month),
            u8::try_from(day - first + 1),
        ) {
            (Ok(year), Ok(month), Ok(day)) => Date::new(year, month, day),
            _ => Err(ParseError::date(format!("{year}-{month:02}"))),
        }
    }

    /// Parses `YYYY-MM-DD`.
    pub fn parse(text: &str) -> Result<Date, ParseError> {
        let bytes = text.as_bytes();
        let shaped = bytes.len() == 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes
                .iter()
                .enumerate()
                .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
        if !shaped {
            return Err(ParseError::date(text.to_owned()));
        }
        match (text[0..4].parse(), text[5..7].parse(), text[8..10].parse()) {
            (Ok(year), Ok(month), Ok(day)) => Date::new(year, month, day),
            _ => Err(ParseError::date(text.to_owned())),
        }
    }

    pub const fn year(&self) -> u16 {
        self.year
    }

    pub const fn month(&self) -> u8 {
        self.month
    }

    pub const fn day(&self) -> u8 {
        self.day
    }

    /// The day `days` later; `None` beyond the year 9999.
    pub fn after_days(self, days: u32) -> Option<Date> {
        // The inverse of the count in `from_unix_seconds`: the year starts in March.
        let (year, month) = (i64::from(self.year), i64::from(self.month));
        let (year, month) = match month {
            3.. => (year, month - 3),
            _ => (year - 1, month + 9),
        };
        let of_year = (153 * month + 2) / 5 + i64::from(self.day) - 1;
        let since = 365 * year + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + of_year;
        Date::from_unix_seconds((since - 719_468 + i64::from(days)) * 86_400).ok()
    }
}

fn days_in_month(year: u16, month: u8) -> u8 {
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Everything a build may observe that is not a file: the date used for sourcing snapshots and title blocks,
/// and named build inputs (`sys.inputs`). The caller sets them; nothing reads a clock or the environment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    today: Option<Date>,
    values: BTreeMap<String, String>,
}

impl Inputs {
    pub fn new() -> Inputs {
        Inputs::default()
    }

    pub fn with_today(mut self, today: Date) -> Inputs {
        self.today = Some(today);
        self
    }

    pub fn with_input(mut self, name: impl Into<String>, value: impl Into<String>) -> Inputs {
        self.values.insert(name.into(), value.into());
        self
    }

    /// `None` when the build is not tied to a day; time-dependent features must then say so.
    pub fn today(&self) -> Option<Date> {
        self.today
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    /// Inputs in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }
}
