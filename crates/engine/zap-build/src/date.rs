//! The date of a build is an input (docs/11, "Determinism"): the application states it, nothing here reads a clock.

use zap_base::world::{Date, Inputs};

#[cfg(test)]
mod tests;

/// The date of a session that stays open, which may see the next day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionDate {
    /// None: what depends on the date, such as the expiry of a waiver, does not act.
    #[default]
    Undated,
    /// Somebody stated it; it stays.
    Stated(Date),
    /// The day it is now, as the application said last.
    Current(Date),
}

impl SessionDate {
    pub fn date(self) -> Option<Date> {
        match self {
            SessionDate::Undated => None,
            SessionDate::Stated(date) | SessionDate::Current(date) => Some(date),
        }
    }

    /// The date when it is `now`, in seconds since 1970.
    #[must_use]
    pub fn at(self, now: u64) -> SessionDate {
        let day = i64::try_from(now).ok().map(Date::from_unix_seconds);
        match (self, day) {
            (SessionDate::Current(_), Some(Ok(date))) => SessionDate::Current(date),
            _ => self,
        }
    }

    pub fn inputs(self) -> Inputs {
        inputs(self.date())
    }
}

pub fn inputs(date: Option<Date>) -> Inputs {
    date.map_or_else(Inputs::new, |date| Inputs::new().with_today(date))
}
