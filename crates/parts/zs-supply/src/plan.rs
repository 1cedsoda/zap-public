//! Ask several distributors at once. Each has its own timeout; one that is slow, fails or panics is
//! reported and the others are not held up.

use serde::{Deserialize, Serialize};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zs_connect::{Offer, Provider};

pub type SharedProvider = Arc<Mutex<Box<dyn Provider + Send + Sync>>>;

pub struct Job {
    pub connection: String,
    pub timeout: Duration,
    work: Box<dyn FnOnce() -> Result<Vec<Offer>, String> + Send>,
}

impl Job {
    pub fn new(
        connection: &str,
        timeout: Duration,
        work: impl FnOnce() -> Result<Vec<Offer>, String> + Send + 'static,
    ) -> Job {
        Job {
            connection: connection.to_owned(),
            timeout,
            work: Box::new(work),
        }
    }

    /// Offers for a manufacturer part number. Calls to one provider queue on its lock, so a call that
    /// hangs makes the next one to the same provider time out too, and no other.
    pub fn offers_for(connection: &str, provider: &SharedProvider, number: &str, timeout: Duration) -> Job {
        let (provider, number) = (Arc::clone(provider), number.to_owned());
        Job::new(connection, timeout, move || {
            // A provider holds no state a panic could leave half written, so a poisoned lock is usable.
            let mut p = provider.lock().unwrap_or_else(|e| e.into_inner());
            p.offers_for(&number).map_err(|e| e.to_string())
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Outcome {
    Answered { offers: Vec<Offer> },
    Failed { error: String },
    TimedOut { after_ms: u64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub connection: String,
    pub outcome: Outcome,
}

/// Run all jobs and report each one as soon as it is decided, so a page can fill in row by row. Returns
/// after the longest timeout at the latest. A thread that timed out is left to end by itself: the
/// transport's own timeout bounds it, so give that one a similar length.
pub fn run(jobs: Vec<Job>, mut on_report: impl FnMut(&Report)) -> Vec<Report> {
    let start = Instant::now();
    let (send, receive) = channel();
    let mut open: Vec<Option<(String, Duration)>> = Vec::new();
    for (i, job) in jobs.into_iter().enumerate() {
        open.push(Some((job.connection, job.timeout)));
        let send = send.clone();
        let work = job.work;
        std::thread::spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err("the connection crashed".to_owned()));
            // Nobody listens any more after a timeout.
            let _ = send.send((i, result));
        });
    }
    let mut reports: Vec<Option<Report>> = open.iter().map(|_| None).collect();
    let mut decide = |i: usize, connection: String, outcome: Outcome| {
        let r = Report { connection, outcome };
        on_report(&r);
        reports[i] = Some(r);
    };
    while let Some(next) = open.iter().flatten().map(|(_, t)| *t).min() {
        match receive.recv_timeout(next.saturating_sub(start.elapsed())) {
            Ok((i, result)) => {
                if let Some((connection, _)) = open[i].take() {
                    let outcome = match result {
                        Ok(offers) => Outcome::Answered { offers },
                        Err(error) => Outcome::Failed { error },
                    };
                    decide(i, connection, outcome);
                }
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                for (i, slot) in open.iter_mut().enumerate() {
                    if slot.as_ref().is_some_and(|(_, t)| *t <= start.elapsed())
                        && let Some((connection, t)) = slot.take()
                    {
                        let after_ms = u64::try_from(t.as_millis()).unwrap_or(u64::MAX);
                        decide(i, connection, Outcome::TimedOut { after_ms });
                    }
                }
            }
        }
    }
    reports.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_connect::providers::{fake::Fake, terms};

    #[test]
    fn slow_failing_and_crashing_distributors_do_not_block_the_others() {
        // The slow one waits for the end of the test, so no clock decides whether it is slow enough.
        let (release, wait) = channel::<()>();
        let ms = Duration::from_millis;
        let jobs = vec![
            Job::new("slow", ms(200), move || {
                let _ = wait.recv();
                Ok(vec![])
            }),
            Job::new("down", ms(60_000), || Err("status 500".into())),
            Job::new("crash", ms(60_000), || panic!("bug")),
            Job::new("good", ms(60_000), || {
                Ok(vec![Offer::new("good", "s", "acme", "X1")])
            }),
        ];
        let mut arrived = Vec::new();
        let r = run(jobs, |r| arrived.push(r.connection.clone()));
        drop(release);
        assert_eq!(arrived.len(), 4);
        let names: Vec<&str> = r.iter().map(|r| r.connection.as_str()).collect();
        assert_eq!(names, ["slow", "down", "crash", "good"]);
        assert_eq!(r[0].outcome, Outcome::TimedOut { after_ms: 200 });
        assert_eq!(
            r[1].outcome,
            Outcome::Failed {
                error: "status 500".into()
            }
        );
        assert!(matches!(r[2].outcome, Outcome::Failed { .. }));
        assert!(matches!(&r[3].outcome, Outcome::Answered { offers } if offers.len() == 1));
        assert_eq!(run(vec![], |_| {}), vec![]);
    }

    #[test]
    fn a_provider_is_asked_by_part_number() {
        let mut f = Fake::new("fake", terms("x"));
        f.offers
            .insert("S1".into(), vec![Offer::new("fake", "S1", "acme", "X1")]);
        let p: SharedProvider = Arc::new(Mutex::new(Box::new(f)));
        let job = Job::offers_for("fake", &p, "x1", Duration::from_secs(60));
        let r = run(vec![job], |_| {});
        assert!(matches!(&r[0].outcome, Outcome::Answered { offers } if offers[0].sku == "S1"));
    }
}
