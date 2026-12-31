//! The supply port: an adapter answers, for one manufacturer part, the offers its distributor makes.
//! Adapters that talk to a service live outside the pure core (`zap::cli`'s JLCPCB adapter); a snapshot is an
//! adapter too ([`SnapshotSource`]), for recorded data and tests.

use crate::parts::PartId;

use crate::supply::error::SupplyError;
use crate::supply::snapshot::{Offer, Snapshot, mpn_matches};
use crate::supply::wanted::WantedPart;

#[cfg(test)]
mod tests;

/// A source of offers (the supply port of `docs/11-architecture.typ`).
pub trait SupplySource {
    /// The adapter's name as recorded in a snapshot (`jlcpcb`).
    fn name(&self) -> &str;

    /// The offers for `part`. A number with `?` or `*` (a family number) asks for every orderable number
    /// it admits ([`mpn_matches`]). The offers of every manufacturer under the number belong to the answer, as a
    /// number is asked for once; the lock tells them apart.
    fn offers(&mut self, part: &PartId) -> Result<Vec<Offer>, SupplyError>;

    /// The parts that will be asked for, said before the first of them: a source with a limit of requests asks for
    /// several at once.
    fn expect(&mut self, _parts: &[&PartId]) {}

    /// What a person should know after the last question: the quota that is left, what the source cannot answer, terms.
    fn notes(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Serves the offers of a recorded snapshot.
#[derive(Clone, Debug)]
pub struct SnapshotSource {
    pub name: String,
    pub snapshot: Snapshot,
}

impl SnapshotSource {
    pub fn new(name: &str, snapshot: Snapshot) -> SnapshotSource {
        SnapshotSource {
            name: name.to_owned(),
            snapshot,
        }
    }
}

impl SupplySource for SnapshotSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn offers(&mut self, part: &PartId) -> Result<Vec<Offer>, SupplyError> {
        if let Some(offers) = self.snapshot.parts.get(&part.mpn) {
            return Ok(offers.clone());
        }
        Ok(self
            .snapshot
            .parts
            .values()
            .flatten()
            .filter(|o| mpn_matches(&part.mpn, &o.mpn))
            .cloned()
            .collect())
    }
}

/// What [`fetch`] could not get.
#[derive(Debug, Default)]
pub struct FetchReport {
    /// Parts a source failed for, with the source's error. What nobody answered for is not in the snapshot.
    pub failed: Vec<(WantedPart, SupplyError)>,
    /// Parts no source had an offer for.
    pub missing: Vec<PartId>,
}

/// Asks every source for every part and collects the answers in a snapshot dated `date`. A failing source
/// does not stop the others.
pub fn fetch<'p>(
    sources: &mut [&mut dyn SupplySource],
    parts: impl IntoIterator<Item = &'p WantedPart>,
    date: &str,
) -> (Snapshot, FetchReport) {
    let mut snapshot = Snapshot::new(date);
    let mut report = FetchReport::default();
    for source in sources.iter() {
        snapshot.add_source(source.name());
    }
    let parts: Vec<&WantedPart> = parts.into_iter().collect();
    let numbers: Vec<&PartId> = parts.iter().map(|wanted| &wanted.part).collect();
    for source in sources.iter_mut() {
        source.expect(&numbers);
    }
    for wanted in parts {
        let part = &wanted.part;
        let mut is_answered = false;
        for source in sources.iter_mut() {
            match offers_of(&mut **source, wanted) {
                Ok(offers) => {
                    is_answered = true;
                    snapshot.insert(&part.mpn, offers);
                }
                Err(error) => report.failed.push((wanted.clone(), error)),
            }
        }
        if is_answered && snapshot.offers(&part.mpn).is_empty() {
            report.missing.push(part.clone());
        }
    }
    (snapshot, report)
}

/// The offers of a part. A source may stop before the end of a long answer, so a number a lock holds is asked for by
/// itself where the answer lacks it.
fn offers_of(source: &mut dyn SupplySource, wanted: &WantedPart) -> Result<Vec<Offer>, SupplyError> {
    let mut offers = source.offers(&wanted.part)?;
    for number in &wanted.held {
        let is_there = offers.iter().any(|o| mpn_matches(number, &o.mpn));
        if !is_there && *number != wanted.part.mpn {
            let mut part = wanted.part.clone();
            part.mpn.clone_from(number);
            offers.extend(source.offers(&part)?);
        }
    }
    Ok(offers)
}
