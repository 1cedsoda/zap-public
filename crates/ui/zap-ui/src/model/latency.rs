//! Edit to screen: the time from a local edit (a drag released, a value committed, an operation sent) to
//! the first frame a canvas draws of the server's answer. A change is sent ([`EditClock::sent`]), the
//! server's reply names the revision that holds it ([`EditClock::replied`]; the deltas up to it arrived
//! before the reply), and the next frame drawn from a replica at that revision or later completes the
//! sample ([`EditClock::frame`]). Times are milliseconds on any monotonic clock the caller reads.

use zap_protocol::{RequestId, Revision};

/// One measured edit.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    /// What was sent (`place`, `set_argument`, `edit_text`).
    pub what: String,
    pub revision: u64,
    /// From sending to the frame.
    pub total_ms: f64,
    /// From sending to the reply (server and transport).
    pub reply_ms: f64,
}

#[derive(Clone, Debug, Default)]
pub struct EditClock {
    sent: Vec<(RequestId, String, f64)>,
    /// Replied, waiting for a frame: (revision, what, sent at, replied at).
    replied: Vec<(Revision, String, f64, f64)>,
    samples: Vec<Sample>,
}

/// Samples kept; older ones are dropped.
const KEEP: usize = 1000;

impl EditClock {
    pub fn sent(&mut self, id: RequestId, what: impl Into<String>, now_ms: f64) {
        self.sent.push((id, what.into(), now_ms));
    }

    /// The reply to `id`: `Some(revision)` when the change was done, `None` when it was refused (no sample).
    pub fn replied(&mut self, id: RequestId, revision: Option<Revision>, now_ms: f64) {
        let Some(index) = self.sent.iter().position(|(i, _, _)| *i == id) else {
            return;
        };
        let (_, what, at) = self.sent.remove(index);
        if let Some(revision) = revision {
            self.replied.push((revision, what, at, now_ms));
        }
    }

    /// Whether a frame would complete a sample.
    pub fn waiting(&self) -> bool {
        !self.replied.is_empty()
    }

    /// A frame drawn from the replica at `revision`; returns the samples it completes.
    pub fn frame(&mut self, revision: Revision, now_ms: f64) -> Vec<Sample> {
        let mut done = Vec::new();
        self.replied.retain(|(r, what, at, reply)| {
            if *r <= revision {
                done.push(Sample {
                    what: what.clone(),
                    revision: r.0,
                    total_ms: now_ms - at,
                    reply_ms: reply - at,
                });
                false
            } else {
                true
            }
        });
        self.samples.extend(done.iter().cloned());
        if self.samples.len() > KEEP {
            self.samples.drain(..self.samples.len() - KEEP);
        }
        done
    }

    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }
}

/// Median, 95th percentile and maximum of the totals, in milliseconds (`None` without samples).
pub fn summary(samples: &[Sample]) -> Option<(f64, f64, f64)> {
    let mut totals: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    if totals.is_empty() {
        return None;
    }
    totals.sort_by(f64::total_cmp);
    let at = |q: f64| {
        let i = ((totals.len() - 1) as f64 * q).round() as usize;
        totals.get(i).copied().unwrap_or(0.0)
    };
    Some((at(0.5), at(0.95), at(1.0)))
}
