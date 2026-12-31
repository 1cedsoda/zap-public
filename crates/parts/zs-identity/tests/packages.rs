//! Package names against the outline and alias tables: what is unique, what is assumed, what is unknown.

use zs_identity::{
    Family, Numbering, Outline, PackageName, Resolved, Stated, migrate_package_key, resolve_name,
};

fn resolve(name: &str) -> Resolved {
    resolve_name(name, &Stated::default())
}

fn chosen(name: &str) -> Outline {
    resolve(name)
        .chosen()
        .unwrap_or_else(|| panic!("{name} resolves to nothing"))
        .clone()
}

/// Every name resolves to the labelled outline, without an assumption.
fn unique(label: &str, names: &[&str]) {
    for name in names {
        match resolve(name) {
            Resolved::Unique(o) => assert_eq!(o.label(), label, "{name}"),
            other => panic!("{name}: {other:?}"),
        }
    }
}

/// The label a name is assumed to mean, and the others it could.
fn assumed(name: &str) -> (String, Vec<String>) {
    match resolve(name) {
        Resolved::Default { chosen, others, .. } => {
            (chosen.label(), others.iter().map(Outline::label).collect())
        }
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
fn sot23_3_is_to236_or_mo178() {
    let (label, others) = assumed("SOT-23-3");
    assert_eq!(label, "SOT-23-3");
    assert_eq!(others, ["SOT-23-3_MO-178"]);
    for name in ["SOT-23", "SOT23-3", "SOT-23-3L", "SOT23 (Standard)"] {
        assert_eq!(resolve(name), resolve("SOT-23-3"), "{name}");
    }
    let to236 = chosen("SOT-23-3");
    assert_eq!(to236.standard(), Some("JEDEC TO-236"));
    assert_eq!(to236.key().to_string(), "outline:sot-3_1.3x2.9_p0.95_s2.35_ccw");
    // The standard, or the lead span, decides.
    unique(
        "SOT-23-3",
        &["TO-236AB", "SOT-23(TO-236)", "SOT23-3P95_230X110L50X40"],
    );
    unique(
        "SOT-23-3_MO-178",
        &[
            "SOT-23-3 (MO-178)",
            "SOT23-3P95_280X145L60X40",
            "SOT-23-3_span2.8mm",
            "SC-59",
            "TSOT-23",
        ],
    );
    // Five and six leads exist in one outline only.
    unique(
        "SOT-23-5",
        &[
            "SOT-25-5",
            "SOT25",
            "SOT23-5",
            "TSOT-23-5",
            "SOT23-5P95_280X145L60X40",
        ],
    );
    unique(
        "SOT-23-6",
        &[
            "SOT-26",
            "SOT-23-THIN-6",
            "TPS5632-SOT-23-6_L2.9-W1.6-P0.95-LS2.8-BL",
        ],
    );
}

#[test]
fn ssop_16_has_three_bodies() {
    let (label, others) = assumed("SSOP-16");
    assert_eq!((label.as_str(), others.len()), ("SSOP-16", 2));
    for (name, span) in [
        ("SSOP-16_5.3x6.2mm_P0.65mm", 7.8),
        ("SSOP-16_4.4x5.2mm_P0.65mm", 6.4),
        ("SSOP-16_3.9x4.9mm_P0.635mm", 6.0),
        ("SSOP-16-150mil", 6.0),
        ("QSOP-16", 6.0),
    ] {
        assert!(resolve(name).is_unique(), "{name}");
        assert_eq!(chosen(name).lead_span, span, "{name}");
    }
    // An SSOP 5.0 mm long on the 4.4 mm body has the lands of the TSSOP; only its height differs.
    assert_eq!(chosen("SSOP16P65_500X640X200L100X25"), chosen("TSSOP-16"));
}

#[test]
fn tssop_names_cover_pitches_and_the_msop_body() {
    let (label, others) = assumed("TSSOP-20");
    assert_eq!((label.as_str(), others.len()), ("TSSOP-20", 2));
    for name in ["TSSOP-20_4.4x6.5mm_P0.65mm", "TSSOP-20-175mil"] {
        assert_eq!(chosen(name), chosen("TSSOP-20"), "{name}");
    }
    let fine = resolve_name("TSSOP-20", &Stated::pitch(Some(0.5)));
    assert_eq!(fine, resolve("TSSOP-20_4.4x5mm_P0.5mm"));
    assert!(fine.is_unique());
    // A pitch no TSSOP-20 has is another package's.
    let other = resolve_name("TSSOP-20", &Stated::pitch(Some(1.27)));
    assert_eq!(other, resolve("TSSOP-20"));
    // KiCad files the 3 mm body as TSSOP: it is the MSOP outline.
    unique("MSOP-8", &["TSSOP-8_3x3mm_P0.65mm", "VSSOP-8_3x3mm_P0.65mm"]);
    assert_ne!(chosen("TSSOP-8"), chosen("MSOP-8"));
}

#[test]
fn a_tab_is_a_numbering_of_one_geometry() {
    let (own, tied) = (chosen("SOT-223"), chosen("SOT-223-3"));
    assert_eq!(own.numbering, Numbering::TabIs(4));
    assert_eq!(tied.numbering, Numbering::TabIs(2));
    assert!(own != tied && own.same_geometry(&tied));
    assert_eq!((own.pins(), tied.pins()), (4, 3));
    assert!(!resolve("SOT-223").is_unique());
    unique("SOT-223-4", &["SOT-223-4", "SOT223-4P230_700X180L175X75T175X300"]);
    unique("SOT-223-3", &["SOT-223-3", "SOT-223-3_TabPin2"]);
    for word in ["TO-252", "TO-263"] {
        let two = chosen(&format!("{word}-3_TabPin2"));
        let four = chosen(&format!("{word}-3_TabPin4"));
        assert!(two != four && two.same_geometry(&four));
        assert_eq!(chosen(word), two);
        assert!(resolve(&format!("{word}-3")).admits(&four));
        // Without the middle lead there is one land less.
        let bare = chosen(&format!("{word}-2"));
        assert_eq!((bare.terminals, bare.pins()), (3, 3));
    }
}

#[test]
fn small_outline_bodies() {
    unique(
        "SOIC-8",
        &[
            "SO-8",
            "SOP8",
            "SOIC-8_3.9x4.9mm_P1.27mm",
            "SOIC127P600X175-8",
            "SOIC−8",
            "SOP-8-150mil",
        ],
    );
    unique(
        "SOIC-8-1EP",
        &[
            "ESOP-8",
            "HSOP-8",
            "SOP-8-EP",
            "SOIC-8-1EP_3.9x4.9mm_P1.27mm_EP2.41x3.3mm",
        ],
    );
    unique("MSOP-8-1EP", &["MSOP-8-EP"]);
    for (name, span) in [
        ("SOIC-8_5.3x5.3mm_P1.27mm", 7.9),
        ("SOP-8-208mil", 7.9),
        ("SOIC-16W_7.5x10.3mm_P1.27mm", 10.3),
        ("SOIC-20", 10.3),
    ] {
        assert_eq!(chosen(name).lead_span, span, "{name}");
    }
}

#[test]
fn no_lead_and_quad_bodies() {
    unique(
        "QFN-32-1EP_5x5mm",
        &["QFN-32-EP(5x5)", "QFN-32-1EP_5x5mm_P0.5mm_EP3.45x3.45mm"],
    );
    // A 5 × 5 mm QFN-32 also exists without the pad; a name that does not say leaves that open.
    let (label, others) = assumed("VQFN-32_5x5mm");
    assert_eq!((label.as_str(), others.len()), ("QFN-32-1EP_5x5mm", 1));
    let small = chosen("QFN-32-1EP_5x5mm_P0.5mm_EP3.1x3.1mm");
    assert_eq!(small.exposed_pad, Some((3.1, 3.1)), "a stated size is kept");

    unique(
        "LQFP-48_7x7mm",
        &[
            "LQFP-48(7x7)",
            "LQFP-48_7x7x05P",
            "TQFP-48_7x7mm_P0.5mm",
            "TQFP50P900X900X100-48",
        ],
    );
    // Eight terminals come in many bodies: none is assumed, but the name still rules others out.
    let open = resolve("DFN-8");
    assert_eq!(open.chosen(), None);
    assert!(open.assumed().is_some_and(|why| why.contains("could be")));
    assert!(open.admits(&chosen("DFN-8-1EP_2x2mm_P0.5mm")));
    assert!(!open.admits(&chosen("DFN-6-1EP_2x2mm_P0.65mm")));
    assert_eq!(PackageName::parse("DFN-8_P0.8mm").unwrap().name(), "DFN-8_P0.8mm");
    assert_eq!(chosen("DFN2X2-6L").body, (2.0, 2.0));
    // Not in the table, but the name states all of it.
    let own = chosen("QFN-36-1EP_4.7x4.7mm_P0.4mm");
    assert_eq!((own.family, own.lead_span), (Family::Qfn, 4.7));
    assert_eq!(resolve("QFN-36_4.7x4.7mm"), Resolved::Unknown, "no pitch");
}

#[test]
fn leads_count_a_tab_that_is_a_pin() {
    let leads = |name: &str| PackageName::parse(name).unwrap().leads();
    for (name, n) in [
        ("TO-252-2", 3),
        ("TO-252-3", 3),
        ("SOT-223-3", 3),
        ("SOT-223-4", 4),
        ("SOIC-8-1EP", 8),
        ("QFN-24", 24),
        ("TO-263-5", 5),
    ] {
        assert_eq!(leads(name), n, "{name}");
    }
}

#[test]
fn families_without_an_outline_have_a_word_and_a_count() {
    for (raw, family, count) in [
        ("DIP-8_W7.62mm", "DIP", 8),
        ("PDIP-14", "DIP", 14),
        ("TO-220-3_Vertical", "TO-220", 3),
        ("TO-220AB", "TO-220", 3),
        ("TO-220F-5", "TO-220F", 5),
        ("TO-247AC", "TO-247", 3),
        ("TO-92_Inline", "TO-92", 3),
        ("TO-92S", "TO-92S", 3),
        ("TO-269AA", "TO-269AA", 4),
        ("DO-204AL", "DO-41", 2),
        ("DO-201AD", "DO-201", 2),
        ("DO-219AB", "SMF", 2),
        ("LFPAK88", "LFPAK88", 5),
        ("TDSON-8-1", "TDSON", 8),
        ("PowerPAK SO-8", "PowerPAK-SO", 8),
        ("PowerPAK_1212-8_Single", "PowerPAK-1212", 8),
        ("PowerPAK SC-70", "PowerPAK-SC-70", 6),
        ("DirectFET_L8", "DirectFET", 3),
        ("TFBGA-100_9.0x9.0mm_Layout10x10_P0.8mm", "BGA", 100),
        ("MAPBGA-144", "BGA", 144),
        ("DSBGA-8", "WLCSP", 8),
        ("TSOP-II-44", "TSOP-II", 44),
        ("TSOP-6", "TSOP", 6),
        ("SOT-143", "SOT-143", 4),
        ("SOT-23W", "SOT-23W", 3),
        ("MiniMELF", "MiniMELF", 2),
    ] {
        let n = PackageName::parse(raw).unwrap_or_else(|| panic!("{raw}"));
        assert_eq!((n.family.as_str(), n.terminals), (family, count), "{raw}");
        assert_eq!(resolve(raw), Resolved::Unknown, "{raw}");
        let again = PackageName::parse(&n.name()).unwrap_or_else(|| panic!("{}", n.name()));
        assert_eq!(again.name(), n.name(), "{raw}");
        assert!(again.agrees(&n), "{raw}");
    }
    for part in ["SMF05C", "SMF5.0A", "SIP32431", "DIP", "BGA"] {
        assert_eq!(PackageName::parse(part), None, "{part}");
    }
    assert!(resolve("VSON-10-1EP_3x3mm_P0.5mm").is_unique());
}

#[test]
fn two_terminals() {
    unique("0402", &["0402", "R0402", "C_0402_1005Metric", "RESC1005 (0402)"]);
    unique("01005", &["CAPC0402 (01005)"]);
    unique("0603", &["0603(1608 Metric)"]);
    unique("SMA", &["DO-214AC", "SMA(DO-214AC)", "D_SMA"]);
    unique("SMB", &["SMB(DO-214AA)"]);
    unique("SMC", &["DO-214AB"]);
    unique("SOD-123", &["SOD123"]);
    unique("SOD-123F", &["SOD-123FL"]);
    unique("SOD-323", &["D_SOD-323"]);
    assert_eq!(chosen("SMA").numbering, Numbering::Polarized { cathode: 1 });
    assert_eq!(chosen("0402").numbering, Numbering::Row);
    // Flat leads (DO-221), not the DO-214 outline.
    unique("SMAF", &["SMAF", "DO-221AC", "D_SMAF"]);
    unique("SMBF", &["SMBF"]);
    assert_ne!(chosen("SMAF"), chosen("SMA"));
    unique(
        "XTAL-4_3.2x2.5mm",
        &["SMD3225-4P", "Crystal_SMD_3225-4Pin_3.2x2.5mm"],
    );
    unique("XTAL-2_2x1.2mm", &["SMD2012-2P"]);
    assert_eq!(resolve("SMD5050-4P"), Resolved::Unknown);
}

#[test]
fn text_that_names_no_outline() {
    for name in [
        "weird thing",
        "",
        "-",
        "SOIC",
        "TSSOP",
        "Tube of 75",
        "DT-26",
        "DIP-8",
        "Micro8",
        "LGA-14_2.5x3mm",
        "LED-SMD_3P-L3.5-W3.5-R-RD_XHP35-H0",
        "-40 °C to +125 °C",
        "SOT-5X3",
    ] {
        assert_eq!(resolve(name), Resolved::Unknown, "{name}");
    }
}

#[test]
fn names_have_one_spelling() {
    for (raw, name) in [
        ("SO-8", "SOIC-8"),
        ("SOIC-8_3.9x4.9mm_P1.27mm", "SOIC-8"),
        ("SOT25", "SOT-23-5"),
        ("SOT-363", "SC-70-6"),
        ("SOT-523", "SOT-523-3"),
        ("TSSOP-20", "TSSOP-20"),
        ("TSSOP-20_4.4x5mm_P0.5mm", "TSSOP-20_4.4x5mm_P0.5mm"),
        ("LQFP48 7 × 7 mm", "LQFP-48_7x7mm"),
        ("QFN-56", "QFN-56"),
        ("C_0402_1005Metric", "0402"),
        ("DO-214AC", "SMA"),
    ] {
        let n = PackageName::parse(raw).unwrap_or_else(|| panic!("{raw}"));
        assert_eq!(n.name(), name, "{raw}");
        let again = PackageName::parse(&n.name()).unwrap();
        assert_eq!(again.name(), name, "{raw}");
        assert!(again.agrees(&n), "{raw}");
    }
}

/// The `package:` keys of the first model's store, as main wrote them.
#[test]
fn old_package_keys_migrate() {
    for (old, label) in [
        ("XTAL-4_3.2x2.5mm", "XTAL-4_3.2x2.5mm"),
        ("XTAL-2_2x1.2mm", "XTAL-2_2x1.2mm"),
        ("TSSOP-8_span4.9mm", "MSOP-8"),
        ("TSSOP-8", "TSSOP-8"),
        ("TO-252-3", "TO-252-3"),
        ("SSOP-16", "SSOP-16"),
        ("SOT-89-5", "SOT-89-5"),
        ("SOT-723-3", "SOT-723-3"),
        ("SOT-23-3", "SOT-23-3"),
        ("SOT-23-3_span2.8mm", "SOT-23-3_MO-178"),
        ("SOT-223-4", "SOT-223-4"),
        ("SOT-223-3", "SOT-223-3"),
        ("SOIC-8-1EP", "SOIC-8-1EP"),
        ("SOD-323", "SOD-323"),
        ("SMC", "SMC"),
        ("SC-70-6", "SC-70-6"),
        ("QFN-56-1EP_7x7mm_P0.4mm", "QFN-56-1EP_7x7mm"),
        ("MSOP-8_P0.5mm", "VSSOP-8_2.3x2mm"),
        ("LQFP-48_7x7mm", "LQFP-48_7x7mm"),
        ("0402", "0402"),
    ] {
        let o = migrate_package_key(old).unwrap_or_else(|| panic!("{old}"));
        assert_eq!(o.label(), label, "{old}");
    }
    let span = |old: &str| migrate_package_key(old).map(|o| o.lead_span);
    assert_eq!(span("SSOP-16_span6mm"), Some(6.0));
    assert_eq!(span("SSOP-16_span6.4mm"), Some(6.4));
    for (old, pitch) in [
        ("TSSOP-20_P0.5mm", 0.5),
        ("TSSOP-16_P0.4mm", 0.4),
        // The one no-lead body with eight terminals at this pitch.
        ("DFN-8_P0.8mm", 0.8),
    ] {
        let o = migrate_package_key(old).unwrap_or_else(|| panic!("{old}"));
        assert_eq!(o.pitch, Some(pitch), "{old}");
    }
    for old in [
        "QFN-56",
        "DFN-8",
        "DFN-8_P0.5mm",
        "DFN-2_2x2mm",
        "SOIC-8_P2.54mm",
        "TSSOPW-28",
        "nonsense",
    ] {
        assert_eq!(migrate_package_key(old), None, "{old}");
    }
}
