use crate::parts::{PartId, Source};
use std::collections::BTreeSet;

use super::{SnapshotSource, SupplySource, fetch};
use crate::supply::error::SupplyError;
use crate::supply::snapshot::Offer;
use crate::supply::snapshot::Snapshot;
use crate::supply::snapshot::tests::offer;
use crate::supply::wanted::WantedPart;

fn part(manufacturer: &str, mpn: &str) -> PartId {
    PartId {
        manufacturer: manufacturer.to_owned(),
        mpn: mpn.to_owned(),
        datasheet: String::new(),
        source: Source::Unverified,
    }
}

fn wanted<const N: usize>(parts: [PartId; N]) -> [WantedPart; N] {
    parts.map(|part| WantedPart {
        part,
        held: BTreeSet::new(),
    })
}

fn recorded() -> SnapshotSource {
    let mut s = Snapshot::new("2026-01-01");
    s.insert(
        "RC0402FR-0710KL",
        vec![offer(
            "JLCPCB",
            "C60490",
            "YAGEO",
            "RC0402FR-0710KL",
            100,
            &[(1, "0.0011")],
        )],
    );
    s.insert(
        "GRM155R71C104KA88D",
        vec![offer(
            "JLCPCB",
            "C1",
            "Murata",
            "GRM155R71C104KA88D",
            100,
            &[(1, "0.002")],
        )],
    );
    SnapshotSource::new("fixture", s)
}

struct Failing;

impl SupplySource for Failing {
    fn name(&self) -> &str {
        "down"
    }
    fn offers(&mut self, _: &PartId) -> Result<Vec<Offer>, SupplyError> {
        Err(SupplyError::source("down".to_owned(), "unreachable".to_owned()))
    }
}

#[test]
fn a_snapshot_serves_exact_and_family_numbers() {
    let mut source = recorded();
    let exact = source.offers(&part("Yageo", "RC0402FR-0710KL")).expect("offers");
    assert_eq!(exact.len(), 1);
    let family = source
        .offers(&part("Murata", "GRM155R71C104K?*"))
        .expect("offers");
    assert_eq!(family[0].mpn, "GRM155R71C104KA88D");
    assert!(
        source
            .offers(&part("Yageo", "RC0402FR-071KL"))
            .expect("offers")
            .is_empty()
    );
}

#[test]
fn fetch_collects_dated_offers_and_reports_what_failed() {
    let mut fixture = recorded();
    let mut down = Failing;
    let parts = wanted([
        part("Yageo", "RC0402FR-0710KL"),
        part("Murata", "GRM155R71C104K?*"),
        part("Yageo", "RC0402FR-071KL"),
    ]);
    let (snapshot, report) = fetch(&mut [&mut fixture, &mut down], &parts, "2026-12-16");
    assert_eq!(snapshot.date, "2026-12-16");
    assert_eq!(snapshot.sources, ["down", "fixture"]);
    assert_eq!(snapshot.offers("GRM155R71C104K?*").len(), 1);
    assert_eq!(snapshot.offers("RC0402FR-0710KL").len(), 1);
    assert!(snapshot.parts.contains_key("RC0402FR-071KL"));
    assert_eq!(report.failed.len(), 3);
    assert_eq!(report.missing, [part("Yageo", "RC0402FR-071KL")]);
    // The same answers give the same bytes.
    let (again, _) = fetch(&mut [&mut recorded()], &parts, "2026-12-16");
    let mut without_down = snapshot.clone();
    without_down.sources.retain(|s| s != "down");
    assert_eq!(again.to_json(), without_down.to_json());
}

/// Answers with the first offer that fits only, as a service does whose answer has more pages than are read.
struct Short(SnapshotSource, Vec<String>);

impl SupplySource for Short {
    fn name(&self) -> &str {
        "short"
    }
    fn offers(&mut self, part: &PartId) -> Result<Vec<Offer>, SupplyError> {
        self.1.push(part.mpn.clone());
        let mut offers = self.0.offers(part)?;
        offers.truncate(1);
        Ok(offers)
    }
}

#[test]
fn a_number_the_lock_holds_is_asked_for_where_the_answer_lacks_it() {
    let mut snapshot = Snapshot::new("2026-01-01");
    let sold = |sku: &str, mpn: &str| offer("JLCPCB", sku, "Samsung", mpn, 100, &[(1, "0.002")]);
    let offers = vec![sold("C1", "CL05B104KO5NNNC"), sold("C2", "CL05B104KO5VPNC")];
    snapshot.insert("CL05B104KO*", offers);
    let mut source = Short(SnapshotSource::new("short", snapshot), Vec::new());
    let mut parts = wanted([part("Samsung", "CL05B104KO*")]);
    parts[0].held.insert("CL05B104KO5VPNC".to_owned());
    let (fetched, _) = fetch(&mut [&mut source], &parts, "2026-12-16");
    let skus: Vec<&str> = fetched
        .offers("CL05B104KO*")
        .iter()
        .map(|o| o.sku.as_str())
        .collect();
    assert_eq!(skus, ["C1", "C2"]);
    assert_eq!(source.1, ["CL05B104KO*", "CL05B104KO5VPNC"]);
}

#[test]
fn what_nobody_answered_for_is_not_recorded_as_not_offered() {
    let parts = wanted([part("Yageo", "RC0402FR-0710KL")]);
    let (snapshot, report) = fetch(&mut [&mut Failing], &parts, "2026-12-16");
    assert!(snapshot.parts.is_empty());
    assert!(report.missing.is_empty());
    assert_eq!(report.failed.len(), 1);
}
