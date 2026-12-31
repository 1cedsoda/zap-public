use std::fs;
use std::path::PathBuf;

use zap_solvers::supply::{Lifecycle, Offer, Snapshot};

use super::keep_out;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zap-private-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn snapshot(source: &str, seller: &str) -> Snapshot {
    let mut snapshot = Snapshot::new("2026-12-28");
    snapshot.sources = vec![source.to_owned()];
    let offer = Offer {
        distributor: seller.to_owned(),
        layer: String::new(),
        sku: "1".to_owned(),
        manufacturer: "Maker".to_owned(),
        mpn: "X".to_owned(),
        stock: 1,
        moq: 1,
        currency: "USD".to_owned(),
        price_breaks: Vec::new(),
        lifecycle: Lifecycle::default(),
        package: String::new(),
        attributes: std::collections::BTreeMap::new(),
    };
    snapshot.parts.insert("X".to_owned(), vec![offer]);
    snapshot
}

#[test]
fn a_snapshot_of_mouser_stays_out_of_git_until_the_project_allows_it() {
    let dir = dir("mouser");
    let (file, ignore) = (dir.join("2026-12-28.json"), dir.join(".gitignore"));
    fs::write(&ignore, "/other.json").unwrap();

    let mouser = snapshot("mouser", "Mouser");
    let told = keep_out(&file, &mouser, &[]).unwrap().unwrap();
    assert!(told.contains("commit = [\"mouser\"]"), "{told}");
    let named = "/other.json\n/2026-12-28.json\n";
    assert_eq!(fs::read_to_string(&ignore).unwrap(), named);
    assert!(
        keep_out(&file, &mouser, &["digikey".to_owned()])
            .unwrap()
            .is_some()
    );
    assert_eq!(fs::read_to_string(&ignore).unwrap(), named, "named once");

    assert_eq!(keep_out(&file, &mouser, &["mouser".to_owned()]).unwrap(), None);
    assert_eq!(fs::read_to_string(&ignore).unwrap(), "/other.json\n");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_offer_copied_from_another_snapshot_counts_by_its_seller() {
    let dir = dir("copied");
    let file = dir.join("a.json");
    assert_eq!(keep_out(&file, &snapshot("jlcpcb", "JLCPCB"), &[]).unwrap(), None);
    assert!(!dir.join(".gitignore").exists());
    let told = keep_out(&file, &snapshot("snapshot", "DigiKey"), &[]).unwrap();
    assert!(told.is_some_and(|t| t.contains("terms of digikey:")));
    // Nexar answers for it, not the seller it names.
    let told = keep_out(&file, &snapshot("nexar", "Mouser"), &[]).unwrap();
    assert!(told.is_some_and(|t| t.contains("terms of nexar:")));
    fs::remove_dir_all(dir).unwrap();
}
