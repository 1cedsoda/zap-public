//! How well footprint names and pads agree, over library checkouts: `outline_survey <upstream dir>`, the
//! directory that holds `kicad-footprints` and `LibrePCB_Base.lplib`. Prints a table per name word and every
//! footprint whose name cannot mean its geometry, and how the generated land compares with KiCad's.

use std::collections::BTreeMap;
use std::path::Path;
use zs_check::{Status, footprint_agreement, outline_of_footprint};
use zs_identity::PackageName;
use zs_ir::Footprint;

#[derive(Default)]
struct Tally {
    named: usize,
    agree: usize,
    settled: usize,
    differ: usize,
    no_geometry: usize,
    pass: usize,
    warn: usize,
    fail: usize,
    refused: usize,
}

fn files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| Some(e.ok()?.path())).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn survey(title: &str, footprints: Vec<(String, Footprint)>) {
    let mut by: BTreeMap<String, Tally> = BTreeMap::new();
    let mut unnamed = 0;
    let mut notes = Vec::new();
    for (path, fp) in &footprints {
        let o = outline_of_footprint(fp, &fp.name);
        let Some(chosen) = o.name.chosen() else {
            unnamed += 1;
            continue;
        };
        let word = PackageName::parse(&fp.name).map_or_else(|| "?".into(), |n| n.family);
        let t = by.entry(word).or_default();
        t.named += 1;
        match (&o.geometry, o.agrees()) {
            (Ok(g), Some(true)) => {
                t.agree += 1;
                t.settled += usize::from(!o.name.is_unique());
                match zs_gen::footprint::generate(g) {
                    Ok(made) => {
                        let r = footprint_agreement("survey", &made, fp);
                        match r.status {
                            Status::Pass => t.pass += 1,
                            Status::Warn => t.warn += 1,
                            _ => {
                                t.fail += 1;
                                notes.push(format!("LAND {path}: {}", r.detail));
                            }
                        }
                    }
                    Err(e) => {
                        t.refused += 1;
                        notes.push(format!("REFUSED {path}: {e}"));
                    }
                }
            }
            (Ok(g), _) => {
                t.differ += 1;
                notes.push(format!(
                    "DIFFER {path}: pads {} ({}), name {} ({})",
                    g.label(),
                    g.form(),
                    chosen.label(),
                    chosen.form()
                ));
            }
            (Err(e), _) => {
                t.no_geometry += 1;
                notes.push(format!("NONE {path}: {e}; name {}", chosen.label()));
            }
        }
    }
    println!(
        "== {title}: {} footprints, {unnamed} with a name no rule reads",
        footprints.len()
    );
    println!("word      named agree settled differ none | generated pass warn fail refused");
    let mut sum = Tally::default();
    for (w, t) in &by {
        println!(
            "{w:9} {:5} {:5} {:7} {:6} {:4} | {:14} {:4} {:4} {:7}",
            t.named, t.agree, t.settled, t.differ, t.no_geometry, t.pass, t.warn, t.fail, t.refused
        );
        sum.named += t.named;
        sum.agree += t.agree;
        sum.differ += t.differ;
        sum.no_geometry += t.no_geometry;
    }
    println!(
        "total {} named, {} agree ({:.1} %), {} differ, {} without geometry",
        sum.named,
        sum.agree,
        100.0 * sum.agree as f64 / sum.named.max(1) as f64,
        sum.differ,
        sum.no_geometry
    );
    for n in notes {
        println!("{n}");
    }
}

fn main() {
    let up = std::env::args().nth(1).expect("upstream directory");
    let up = Path::new(&up);
    let mut kicad = Vec::new();
    for lib in [
        "Package_SO",
        "Package_TO_SOT_SMD",
        "Package_DFN_QFN",
        "Package_SON",
        "Package_QFP",
        "Diode_SMD",
        "Crystal",
        "Resistor_SMD",
        "Capacitor_SMD",
        "Inductor_SMD",
        "LED_SMD",
    ] {
        for f in files(&up.join(format!("kicad-footprints/{lib}.pretty"))) {
            let Ok(text) = std::fs::read_to_string(&f) else {
                continue;
            };
            if let Ok(fp) = zs_target::kicad::read_footprint(&text) {
                kicad.push((format!("{lib}:{}", fp.name), fp));
            }
        }
    }
    survey("KiCad", kicad);
    let mut librepcb = Vec::new();
    for d in files(&up.join("LibrePCB_Base.lplib/pkg")) {
        let Ok(text) = std::fs::read_to_string(d.join("package.lp")) else {
            continue;
        };
        if let Ok(fp) = zs_target::librepcb::read_package(&text) {
            librepcb.push((fp.name.clone(), fp));
        }
    }
    survey("LibrePCB", librepcb);
}
