//! Which day a build is of (docs/11, "Determinism"): what `SOURCE_DATE_EPOCH` states, else the date of the commit, else
//! today. A session of an editor shows the working tree, so without the variable it is of today, also after midnight.
//! The core is told and never reads a clock.

use std::path::Path;
use std::time::{Duration, SystemTime};

use zap_base::world::{Date, Vcs as _};
use zap_build::date::SessionDate;
use zap_fs::GitRepository;

/// Seconds since 1970, as <https://reproducible-builds.org/specs/source-date-epoch/> has it.
pub const VARIABLE: &str = "SOURCE_DATE_EPOCH";

/// How long a session waits at most before it looks at the clock: a new day may have begun, or rights have ended. A
/// computer that slept does not count that time as waiting, so the wait does not aim at midnight.
pub const CLOCK: Duration = Duration::from_secs(5 * 60);

/// Why there is no date.
#[inception::error]
pub enum DateError {
    #[code("date.source_date_epoch")]
    #[description("`SOURCE_DATE_EPOCH` must be a whole number of seconds since 1970, before the year 10000.")]
    SourceDateEpoch { value: String },
}

/// Seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The day it is (UTC); `None` for a clock beyond the calendar.
pub fn today() -> Option<Date> {
    Date::from_unix_seconds(i64::try_from(now()).ok()?).ok()
}

/// The value of [`VARIABLE`] in this process.
pub fn from_process() -> Option<String> {
    std::env::var(VARIABLE).ok().filter(|v| !v.is_empty())
}

fn stated(epoch: Option<&str>) -> Result<Option<Date>, DateError> {
    let Some(value) = epoch else { return Ok(None) };
    let date = value.parse().ok().and_then(|s| Date::from_unix_seconds(s).ok());
    match date {
        Some(date) => Ok(Some(date)),
        None => Err(DateError::source_date_epoch(value.to_owned())),
    }
}

/// The date of a build of the project in `dir`; `epoch` is the value of [`VARIABLE`].
pub fn of_build(dir: &Path, epoch: Option<&str>) -> Result<Option<Date>, DateError> {
    if let Some(date) = stated(epoch)? {
        return Ok(Some(date));
    }
    let commit = GitRepository::open(dir).and_then(|git| git.commit("HEAD").ok());
    Ok(commit.map(|c| c.date).or_else(today))
}

/// The date of a session that stays open.
pub fn of_session(epoch: Option<&str>) -> Result<SessionDate, DateError> {
    Ok(match stated(epoch)? {
        Some(date) => SessionDate::Stated(date),
        None => today().map_or(SessionDate::Undated, SessionDate::Current),
    })
}
