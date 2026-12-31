//! The generator against real library footprints (`tests/fixtures`, see its README): every package of the
//! footprint report must agree with the KiCad and LibrePCB land of the same package.

use zs_check::{CheckResult, Status, footprint_agreement, outline_of_footprint};
use zs_identity::{Outline, Stated, resolve_name};
use zs_ir::Footprint;

fn fixture(path: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/{path}", env!("CARGO_MANIFEST_DIR")))
        .unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn kicad(name: &str) -> Footprint {
    zs_target::kicad::read_footprint(&fixture(&format!("kicad/{name}.kicad_mod"))).unwrap()
}

fn librepcb(name: &str) -> Footprint {
    zs_target::librepcb::read_package(&fixture(&format!("librepcb/{name}.lp"))).unwrap()
}

fn outline(package: &str) -> Outline {
    resolve_name(package, &Stated::default())
        .chosen()
        .unwrap_or_else(|| panic!("no outline for {package}"))
        .clone()
}

fn generated(package: &str) -> Footprint {
    zs_gen::footprint::generate(&outline(package)).unwrap()
}

fn agreement(package: &str, other: &Footprint) -> CheckResult {
    let r = footprint_agreement("footprint", &generated(package), other);
    eprintln!(
        "{package} vs {}: {:?} {} {}",
        other.name, r.status, r.detail, r.data["per_pad"]
    );
    r
}

fn agrees(package: &str, kicad_name: Option<&str>, librepcb_name: Option<&str>) {
    let mut bad = Vec::new();
    for other in kicad_name
        .map(kicad)
        .into_iter()
        .chain(librepcb_name.map(librepcb))
    {
        let r = agreement(package, &other);
        if r.status != Status::Pass {
            bad.push(format!("{}: {:?} {}", other.name, r.status, r.detail));
        }
    }
    assert!(bad.is_empty(), "{package}: {bad:#?}");
}

#[test]
fn chips() {
    agrees("0402", Some("R_0402_1005Metric"), Some("RESC1005_0402"));
    agrees("0603", Some("R_0603_1608Metric"), Some("RESC1608_0603"));
    agrees("0805", Some("R_0805_2012Metric"), Some("RESC2012_0805"));
}

#[test]
fn quad_packages() {
    agrees("LQFP-48_7x7mm", Some("LQFP-48_7x7mm_P0.5mm"), None);
    agrees("QFN-56-1EP_7x7mm", Some("QFN-56-1EP_7x7mm_P0.4mm_EP4x4mm"), None);
}

#[test]
fn sc70_3() {
    agrees("SC-70-3", Some("SOT-323_SC-70"), None);
}

#[test]
fn soic() {
    agrees(
        "SOIC-8",
        Some("SOIC-8_3.9x4.9mm_P1.27mm"),
        Some("SOIC127P600X175-8"),
    );
    agrees(
        "SOIC-16",
        Some("SOIC-16_3.9x9.9mm_P1.27mm"),
        Some("SOIC127P600X175-16"),
    );
}

#[test]
fn soic_8_exposed_pad() {
    agrees(
        "SOIC-8-1EP",
        Some("SOIC-8-1EP_3.9x4.9mm_P1.27mm_EP2.41x3.3mm"),
        None,
    );
    agrees(
        "SOIC-8-1EP",
        Some("SOIC-8-1EP_3.9x4.9mm_P1.27mm_EP2.29x3mm"),
        None,
    );
}

#[test]
fn tssop_20() {
    agrees("TSSOP-20", Some("TSSOP-20_4.4x6.5mm_P0.65mm"), None);
}

/// JLCPCB's `SOT-23-3` is JEDEC TO-236 (2.4 mm lead span): KiCad `SOT-23`, LibrePCB `SOT23-3P95_230X110`.
#[test]
fn sot23_3() {
    agrees("SOT-23-3", Some("SOT-23"), Some("SOT23-3P95_230X110"));
}

/// LibrePCB `SOT23-3P95_280X145` is the 3-pin MO-178 (2.8 mm lead span, the SOT-23-5 body), another
/// package under the same canonical name: 0.4 mm further out, so it must not agree. KiCad's MO-178
/// `SOT-23-3` has shorter lands placed further out and stays within tolerance.
#[test]
fn sot23_3_is_not_mo178() {
    assert_eq!(
        agreement("SOT-23-3", &librepcb("SOT23-3P95_280X145")).status,
        Status::Fail
    );
    assert_eq!(agreement("SOT-23-3", &kicad("SOT-23-3")).status, Status::Pass);
}

/// KiCad `TSSOP-20_4.4x5mm_P0.4mm` shares the canonical name `TSSOP-20` but has a 0.4 mm pitch.
#[test]
fn tssop_20_is_not_the_fine_pitch_variant() {
    assert_eq!(
        agreement("TSSOP-20", &kicad("TSSOP-20_4.4x5mm_P0.4mm")).status,
        Status::Fail
    );
}

#[test]
fn sot23_5_6() {
    agrees("SOT-23-5", Some("SOT-23-5"), Some("SOT23-5"));
    agrees("SOT-23-6", Some("SOT-23-6"), Some("SOT23-6"));
}

#[test]
fn sot223() {
    // KiCad's lands are wider and longer than IPC-7351 asks for.
    agrees("SOT-223", None, Some("SOT223-4"));
}

#[test]
fn sot89() {
    agrees("SOT-89-3", Some("SOT-89-3"), Some("SOT89-3"));
    agrees("SOT-89-5", Some("SOT-89-5"), None);
}

/// DPAK and D2PAK. The middle lead is cut off at the body and gets no land, as in KiCad's `-2`; its `_TabPin2` has one.
#[test]
fn power_tabs() {
    agrees("TO-252-3", Some("TO-252-2"), None);
    agrees("TO-252-2", Some("TO-252-2"), None);
    agrees("TO-263-3", Some("TO-263-2"), None);
    agrees("TO-263-2", Some("TO-263-2"), None);
}

#[test]
fn msop_8_exposed_pad() {
    agrees("MSOP-8-1EP", Some("MSOP-8-1EP_3x3mm_P0.65mm_EP1.68x1.88mm"), None);
    agrees("MSOP-8-1EP", Some("MSOP-8-1EP_3x3mm_P0.65mm_EP1.73x1.85mm"), None);
}

/// A plain `SSOP-16` (TI `DB`) is MO-150, the 5.3 mm body; the 4.4 mm and 150-mil bodies carry their lead
/// span in the key.
#[test]
fn ssop_16() {
    agrees("SSOP-16", Some("SSOP-16_5.3x6.2mm_P0.65mm"), None);
    for kicad_name in ["SSOP-16_4.4x5.2mm_P0.65mm", "SSOP-16_3.9x4.9mm_P0.635mm"] {
        agrees(kicad_name, Some(kicad_name), None);
        assert_eq!(
            agreement("SSOP-16", &kicad(kicad_name)).status,
            Status::Fail,
            "{kicad_name}"
        );
    }
}

/// LibrePCB names the diode pads `C` and `A`; the comparison maps the cathode onto pad 1.
#[test]
fn diodes() {
    // SMA and SMB have the land pattern of Diodes Incorporated, 0.8 mm longer than LibrePCB's.
    agrees("SMA", Some("D_SMA"), None);
    agrees("SMB", Some("D_SMB"), None);
    agrees("SMC", Some("D_SMC"), Some("DIOM7959X230_SMC"));
    agrees("SOD-123", Some("D_SOD-123"), Some("SOD3717X135_SOD-123"));
    agrees("SOD-323", Some("D_SOD-323"), Some("SOD2514X110_SOD-323"));
}

#[test]
fn small_sots() {
    agrees("SC-70-5", Some("SOT-353_SC-70-5"), None);
    agrees("SC-70-6", Some("SOT-363_SC-70-6"), None);
    agrees("SOT-523", Some("SOT-523"), None);
    agrees("SOT-723", Some("SOT-723"), None);
    agrees("SOT-563", Some("SOT-563"), None);
}

/// JLCPCB writes `SMD3225-4P`, KiCad `Crystal_SMD_3225-4Pin_3.2x2.5mm`: one key, one land pattern.
#[test]
fn crystals() {
    for (jlc, kicad_name) in [
        ("SMD2012-2P", "Crystal_SMD_2012-2Pin_2.0x1.2mm"),
        ("SMD2016-4P", "Crystal_SMD_2016-4Pin_2.0x1.6mm"),
        ("SMD2520-4P", "Crystal_SMD_2520-4Pin_2.5x2.0mm"),
        ("SMD3225-4P", "Crystal_SMD_3225-4Pin_3.2x2.5mm"),
        ("SMD5032-2P", "Crystal_SMD_5032-2Pin_5.0x3.2mm"),
        ("SMD5032-4P", "Crystal_SMD_5032-4Pin_5.0x3.2mm"),
        ("SMD7050-2P", "Crystal_SMD_7050-2Pin_7.0x5.0mm"),
        ("SMD7050-4P", "Crystal_SMD_7050-4Pin_7.0x5.0mm"),
    ] {
        assert_eq!(outline(jlc), outline(kicad_name));
        agrees(jlc, Some(kicad_name), None);
    }
}

/// KiCad's 3215 crystal has pad 1 on the right; the crystal is not polarized, so the land matches turned
/// by 180° and only warns.
#[test]
fn crystal_3215_is_mirrored_in_kicad() {
    let r = agreement("SMD3215-2P", &kicad("Crystal_SMD_3215-2Pin_3.2x1.5mm"));
    assert_eq!(r.status, Status::Warn, "{}", r.detail);
    assert!(r.detail.contains("180"));
}

/// Every fixture's pads give the outline its name can mean, except where the name is wrong or silent.
#[test]
fn pads_give_the_outline() {
    let mut wrong = Vec::new();
    let mut seen = 0;
    for (dir, read) in [
        (
            "kicad",
            zs_target::kicad::read_footprint as fn(&str) -> Result<Footprint, String>,
        ),
        ("librepcb", zs_target::librepcb::read_package),
    ] {
        let path = format!("{}/tests/fixtures/{dir}", env!("CARGO_MANIFEST_DIR"));
        for f in std::fs::read_dir(path).unwrap() {
            let fp = read(&std::fs::read_to_string(f.unwrap().path()).unwrap()).unwrap();
            let o = outline_of_footprint(&fp, &fp.name);
            seen += 1;
            let name = o.name.chosen().map(Outline::label);
            match &o.geometry {
                Err(e) => wrong.push(format!("{}: {e}", fp.name)),
                Ok(g) if o.agrees() == Some(false) => {
                    wrong.push(format!("{}: pads {g}, name {name:?}", fp.name));
                }
                Ok(_) => {}
            }
        }
    }
    assert!(seen > 60, "{seen} fixtures");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// KiCad's stems `SOT-23` and `SOT-23-3` are one name to the alias table; the pads tell them apart.
#[test]
fn geometry_settles_an_ambiguous_name() {
    let by_pads = |fp: Footprint| {
        let o = outline_of_footprint(&fp, &fp.name);
        o.geometry.unwrap().label()
    };
    assert_eq!(by_pads(kicad("SOT-23")), "SOT-23-3");
    assert_eq!(by_pads(kicad("SOT-23-3")), "SOT-23-3_MO-178");
    assert_eq!(by_pads(librepcb("SOT23-3P95_230X110")), "SOT-23-3");
    assert_eq!(by_pads(librepcb("SOT23-3P95_280X145")), "SOT-23-3_MO-178");
    // The generator's own lands lead back to the outline they were made from.
    for name in [
        "SOT-23-3",
        "SOT-23-3_MO-178",
        "SOT-223-3",
        "SOT-223-4",
        "TO-252-2",
        "TO-252-3_TabPin4",
        "TO-263-2",
        "SSOP-16",
        "SSOP-16_4.4x5.2mm",
        "TSSOP-20",
        "TSSOP-20_4.4x5mm_P0.5mm",
        "SOIC-8-1EP",
        "QFN-32-1EP_5x5mm",
        "LQFP-48_7x7mm",
        "XTAL-4_3.2x2.5mm",
        "SOT-89-3",
        "SOT-89-5",
        "SMB",
        "0805",
    ] {
        let fp = generated(name);
        let o = outline_of_footprint(&fp, "");
        let g = o.geometry.unwrap_or_else(|e| panic!("{name}: {e}"));
        // Without a name a two-terminal land pattern is only as good as its body.
        if outline(name).terminals > 2 {
            assert_eq!(g, outline(name), "{name}");
        } else {
            assert_eq!(g.body, outline(name).body, "{name}");
        }
    }
}
