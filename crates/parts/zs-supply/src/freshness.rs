use chrono::Duration;
use serde::{Deserialize, Serialize};
use zs_model::Time;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Freshness {
    pub age_secs: u64,
    pub fresh: bool,
}

/// How old a fetched value is. A fetch time ahead of our clock counts as just fetched.
pub fn freshness(fetched: Time, lifetime: Duration, now: Time) -> Freshness {
    let age = (now - fetched).max(Duration::zero());
    Freshness {
        age_secs: age.num_seconds().unsigned_abs(),
        fresh: age < lifetime,
    }
}
