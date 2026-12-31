use super::*;
use zs_model::*;

fn claim(id: u64, conn: &str, upstream: Option<&str>, route: Route, prop: &str, value: Value) -> Claim {
    Claim {
        id,
        subject: Id("part-000001".into()),
        property: prop.into(),
        value,
        source: SourceRef {
            connection: conn.into(),
            record: "r".into(),
        },
        upstream: upstream.map(str::to_owned),
        route,
        evidence: vec![],
        confidence: 0.9,
        conditions: vec![],
        valid_from: None,
        recorded: now(),
        change_set: 1,
        terms: TermsRef {
            id: conn.into(),
            version: 1,
        },
        scope: Scope::Public,
        rule: None,
    }
}

#[test]
fn comparisons() {
    let v = |x| Value::qty(x, Unit::Volt);
    assert_eq!(
        compare("supply_voltage.abs_max", &v(6.0), &v(6.05)),
        Agreement::Agree
    );
    assert_eq!(
        compare("supply_voltage.abs_max", &v(6.0), &v(5.5)),
        Agreement::Conflict
    );
    let r = Value::Range {
        min: Some(2.5),
        max: Some(6.0),
        unit: Unit::Volt,
    };
    assert_eq!(compare("forward_voltage.typical", &v(3.3), &r), Agreement::Refine);
    let supply = |min, max| Value::Range {
        min,
        max,
        unit: Unit::Volt,
    };
    let recommended = |a: &Value, b: &Value| compare("supply_voltage.recommended", a, b);
    assert_eq!(recommended(&r, &supply(None, Some(6.0))), Agreement::Refine);
    assert_eq!(
        recommended(&r, &supply(Some(2.5), Some(5.5))),
        Agreement::Conflict
    );
    assert_eq!(
        recommended(&supply(Some(2.5), None), &supply(None, Some(5.5))),
        Agreement::Compatible
    );
    assert_eq!(
        compare("package", &Value::text("SOT-25-5"), &Value::text("SOT-23-5")),
        Agreement::Agree
    );
    assert_eq!(
        compare("package", &Value::text("SOT-23-5"), &Value::text("SOT-23-6")),
        Agreement::Conflict
    );
    let t = Value::text;
    // A name that leaves the pitch open does not contradict one that states another than the usual.
    assert_eq!(
        compare("package", &t("TSSOP-20"), &t("TSSOP-20_P0.5mm")),
        Agreement::Compatible
    );
    assert_eq!(
        compare("package", &t("TSSOP-20_P0.65mm"), &t("TSSOP-20_P0.5mm")),
        Agreement::Conflict
    );
    assert_eq!(
        compare("package", &t("SOP-8"), &t("SOIC-8_3.9x4.9mm")),
        Agreement::Agree
    );
    assert_eq!(
        compare(
            "attr.jlcpcb.features",
            &t("Overcurrent protection、Thermal shutdown"),
            &t("Overcurrent protection, Thermal Shutdown")
        ),
        Agreement::Agree
    );
    assert_eq!(
        compare("attr.jlcpcb.output", &t("3.3V"), &t("3.3 v.")),
        Agreement::Agree
    );
    assert_eq!(
        compare("attr.jlcpcb.output", &t("3.3V"), &t("33V")),
        Agreement::Conflict
    );
}

#[test]
fn package_names_of_one_outline_do_not_conflict() {
    let rel = |a: &str, b: &str| compare("package", &Value::text(a), &Value::text(b));
    for (a, b) in [
        ("LQFP-48", "LQFP-48(7x7)"),
        ("QFN-56-1EP_7x7mm", "QFN-56"),
        ("QFN-56-EP(7x7)", "LQFN-56(7x7)"),
        ("QFN-32_5x5mm", "QFN-32-EP(5x5)"),
    ] {
        assert!(
            matches!(rel(a, b), Agreement::Agree | Agreement::Compatible),
            "{a} and {b}: {:?}",
            rel(a, b)
        );
    }
    for (a, b) in [
        ("0402", "0603"),
        ("SOIC-8-1EP", "MSOP-8-EP"),
        ("TSSOP-8", "TSOT-23-5"),
        ("SOT-23-3", "SOIC-8"),
        // One drawing, but the tab is pin 4 in the first and tied to pin 2 in the second.
        ("SOT-223-4", "SOT-223-3"),
    ] {
        assert_eq!(rel(a, b), Agreement::Conflict, "{a} and {b}");
    }
}

#[test]
fn a_mirror_is_not_an_independent_confirmation() {
    let a = claim(
        1,
        "jlcpcb",
        None,
        Route::Import,
        "output_voltage.nominal",
        Value::qty(3.3, Unit::Volt),
    );
    let b = claim(
        2,
        "jlcparts",
        Some("jlcpcb"),
        Route::Import,
        "output_voltage.nominal",
        Value::qty(3.3, Unit::Volt),
    );
    let c = claim(
        3,
        "kicad",
        None,
        Route::Import,
        "output_voltage.nominal",
        Value::qty(3.3, Unit::Volt),
    );
    assert_eq!(roots([&a, &b]).len(), 1);
    assert_eq!(redundant(&[&a, &b]).len(), 1);
    let r = reduce(
        "output_voltage.nominal",
        &[&a, &b, &c],
        &Policy::default(),
        &Reliability::default(),
    )
    .unwrap();
    assert_eq!(r.confirmations, vec!["jlcpcb".to_owned(), "kicad".to_owned()]);
}

#[test]
fn supplier_package_beats_extraction_and_review_always() {
    let jlc = claim(
        1,
        "jlcpcb",
        None,
        Route::Import,
        "package",
        Value::text("SOT-23-6"),
    );
    let ex = claim(
        2,
        "zapsourcing",
        Some("manufacturer:diodes"),
        Route::Extract,
        "package",
        Value::text("SOT-23-5"),
    );
    let r = reduce(
        "package",
        &[&jlc, &ex],
        &Policy::default(),
        &Reliability::default(),
    )
    .unwrap();
    assert_eq!(r.chosen, 1);
    assert_eq!(r.status, Status::Open);
    assert_eq!(r.conflicts, vec![(1, 2)]);
    // Alone, the extraction decides.
    let r = reduce("package", &[&ex], &Policy::default(), &Reliability::default()).unwrap();
    assert_eq!(r.chosen, 2);
    let rev = claim(
        3,
        "review",
        None,
        Route::Review,
        "package",
        Value::text("SOT-23-5"),
    );
    let r = reduce(
        "package",
        &[&jlc, &ex, &rev],
        &Policy::default(),
        &Reliability::default(),
    )
    .unwrap();
    assert_eq!(r.chosen, 3);
    assert_eq!(r.status, Status::Resolved);
}

/// LCSC C6203: an older extractor read `SOT-23-3` from a datasheet covering several packages, JLCPCB sells
/// the SOIC-8. The distributor's `package_text` competes with the extracted `package` and wins.
#[test]
fn distributor_package_text_beats_extracted_package() {
    let jlc = claim(
        1,
        "jlcpcb",
        None,
        Route::Import,
        "package_text",
        Value::text("SOIC-8"),
    );
    let mut ex = claim(
        2,
        "zapsourcing",
        Some("manufacturer:microchip"),
        Route::Extract,
        "package",
        Value::text("SOT-23-3"),
    );
    ex.confidence = 0.95;
    let all = reduce_all(&[&jlc, &ex], &Policy::default(), &Reliability::default());
    let r = &all["package"];
    assert_eq!(r.chosen, 1);
    assert_eq!(r.value, Value::text("SOIC-8"));
    assert_eq!(r.status, Status::Open);
    assert_eq!(r.conflicts, vec![(1, 2)]);
    assert_eq!(all["package_text"].chosen, 1);
    // Agreeing statements confirm each other across the two properties.
    let same = claim(
        3,
        "zapsourcing",
        Some("manufacturer:microchip"),
        Route::Extract,
        "package",
        Value::text("SOP-8"),
    );
    let r = reduce_package(&[&jlc, &same], &Policy::default(), &Reliability::default()).unwrap();
    assert_eq!(r.status, Status::Agreed);
    assert_eq!(r.confirmations.len(), 2);
}

#[test]
fn reliability_counts_against_gold() {
    let jlc = claim(
        1,
        "jlcpcb",
        None,
        Route::Import,
        "output_voltage.nominal",
        Value::qty(3.3, Unit::Volt),
    );
    let gold = claim(
        2,
        "review",
        None,
        Route::Review,
        "output_voltage.nominal",
        Value::qty(3.3, Unit::Volt),
    );
    let rel = Reliability::measure([&jlc, &gold]);
    assert_eq!(rel.counts["jlcpcb/Import/output_voltage.nominal"], (1, 1));
    assert!(rel.score(&jlc, 0.5) > 0.5);
}

fn volts(min: Option<f64>, max: Option<f64>) -> Value {
    Value::Range {
        min,
        max,
        unit: Unit::Volt,
    }
}

/// A distributor's field as it reaches the reducer, beside what the datasheet's tables say.
fn supply_claims(jlc: Value, abs_max: f64, recommended: Option<Value>) -> Vec<Claim> {
    let m = zs_schema::JLCPCB.map("Voltage - Supply", jlc, vec![]).unwrap();
    let mut out = vec![
        claim(1, "jlcpcb", None, Route::Import, &m.property, m.value),
        claim(
            2,
            "zapsourcing",
            Some("manufacturer:x"),
            Route::Extract,
            "supply_voltage.abs_max",
            Value::qty(abs_max, Unit::Volt),
        ),
    ];
    out.extend(recommended.map(|v| {
        claim(
            3,
            "zapsourcing",
            Some("manufacturer:x"),
            Route::Extract,
            "supply_voltage.recommended",
            v,
        )
    }));
    out
}

fn open(claims: &[Claim]) -> Vec<String> {
    let refs: Vec<&Claim> = claims.iter().collect();
    reduce_all(&refs, &Policy::default(), &Reliability::default())
        .into_iter()
        .filter(|(_, r)| r.status == Status::Open)
        .map(|(p, _)| p)
        .collect()
}

#[test]
fn an_operating_range_does_not_contradict_an_absolute_maximum() {
    // NE555DR: 4.5 … 16 V at JLCPCB, 18 V absolute maximum in the datasheet.
    let ne555 = supply_claims(volts(Some(4.5), Some(16.0)), 18.0, None);
    assert_eq!(open(&ne555), Vec::<String>::new());
    // AP2112K: `6V` at JLCPCB, 2.5 … 6 V recommended and 6.5 V absolute maximum in the datasheet.
    let ap2112 = supply_claims(
        Value::qty(6.0, Unit::Volt),
        6.5,
        Some(volts(Some(2.5), Some(6.0))),
    );
    assert_eq!(open(&ap2112), Vec::<String>::new());
    let refs: Vec<&Claim> = ap2112.iter().collect();
    let all = reduce_all(&refs, &Policy::default(), &Reliability::default());
    assert_eq!(all["supply_voltage.recommended"].confirmations.len(), 2);
}

#[test]
fn two_sources_that_disagree_conflict() {
    let claims = supply_claims(
        Value::qty(5.5, Unit::Volt),
        6.5,
        Some(volts(Some(2.5), Some(6.0))),
    );
    assert_eq!(open(&claims), vec!["supply_voltage.recommended"]);
}

#[test]
fn conditions_decide_whether_values_compare() {
    let dropout = |id, conn: &str, v: f64, load: Option<f64>| {
        let mut c = claim(
            id,
            conn,
            None,
            Route::Import,
            "dropout_voltage.typical",
            Value::qty(v, Unit::Volt),
        );
        c.conditions = load
            .map(|a| Condition {
                name: "load_current".into(),
                value: Value::qty(a, Unit::Ampere),
            })
            .into_iter()
            .collect();
        c
    };
    let at_600 = dropout(1, "a", 0.25, Some(0.6));
    let rel = |b: &Claim| compare_claims("dropout_voltage.typical", &at_600, b);
    assert_eq!(rel(&dropout(2, "b", 0.4, Some(0.6))), Agreement::Conflict);
    assert_eq!(rel(&dropout(3, "b", 0.125, Some(0.3))), Agreement::Incomparable);
    // Without its load a dropout confirms but never contradicts.
    assert_eq!(rel(&dropout(4, "b", 0.25, None)), Agreement::Agree);
    assert_eq!(rel(&dropout(5, "b", 0.4, None)), Agreement::Compatible);
}

#[test]
fn free_attributes_stay_with_their_source() {
    let free = |id, conn: &str, text: &str| {
        let m = zs_schema::source(conn)
            .unwrap()
            .map("Output Type", Value::text(text), vec![])
            .unwrap();
        claim(id, conn, None, Route::Import, &m.property, m.value)
    };
    assert_eq!(
        open(&[free(1, "jlcpcb", "Fixed"), free(2, "jlcparts", "Adjustable")]),
        Vec::<String>::new()
    );
}

#[test]
fn names_compare_by_their_normalized_form_and_many_valued_facts_never_conflict() {
    let two = |property: &str, a: &str, b: &str| {
        open(&[
            claim(1, "a", None, Route::Import, property, Value::text(a)),
            claim(2, "b", None, Route::Import, property, Value::text(b)),
        ])
        .len()
    };
    assert_eq!(two("mpn", "bss138", "BSS138"), 0);
    assert_eq!(two("manufacturer", "Nexperia", "onsemi"), 1);
    assert_eq!(two("rel.footprint", "pkg-000001", "pkg-000002"), 0);
    assert_eq!(two("description", "LDO, 600 mA", "Regulator"), 0);
}

#[test]
fn a_range_inside_a_family_datasheets_range_refines_it() {
    let property = "ambient_temperature.recommended";
    let celsius = |min, max| Value::Range {
        min: Some(min),
        max: Some(max),
        unit: Unit::Celsius,
    };
    let jlc = |min, max| claim(1, "jlcpcb", None, Route::Import, property, celsius(min, max));
    let datasheet = |min, max, family: bool| {
        let mut c = claim(
            2,
            "zapsourcing",
            Some("manufacturer:x"),
            Route::Extract,
            property,
            celsius(min, max),
        );
        c.conditions.extend(family.then(zs_schema::several_grades));
        c
    };
    // One grade of several: no conflict, and the grade's range is the part's.
    let (grade, family) = (jlc(-40.0, 85.0), datasheet(-40.0, 125.0, true));
    let r = reduce(
        property,
        &[&grade, &family],
        &Policy::default(),
        &Reliability::default(),
    )
    .unwrap();
    assert_eq!((r.status, r.chosen), (Status::Agreed, 1));
    // The distributor promises more than the datasheet, family or not.
    for family in [true, false] {
        assert_eq!(
            open(&[jlc(-40.0, 125.0), datasheet(-40.0, 85.0, family)]),
            vec![property]
        );
    }
    // Inside, but the datasheet states one range for the part.
    assert_eq!(
        open(&[jlc(-40.0, 85.0), datasheet(-40.0, 125.0, false)]),
        vec![property]
    );
    // Overlapping is neither inside the other.
    assert_eq!(
        open(&[jlc(-55.0, 85.0), datasheet(-40.0, 125.0, true)]),
        vec![property]
    );
}
