use super::*;

#[test]
fn package_names() {
    let name = PackageName::parse("zap/passives").unwrap();
    assert_eq!(name.namespace(), "zap");
    assert_eq!(name.name(), "passives");
    assert_eq!(name.to_string(), "zap/passives");
    assert!(PackageName::parse("acme-1/ti_lib").is_ok());
    for bad in ["", "zap", "/x", "x/", "Zap/x", "zap/x/y", "zap/-x", "zap/x y"] {
        assert_eq!(
            PackageName::parse(bad).unwrap_err().code(),
            "world.package_name",
            "{bad}"
        );
    }
}

#[test]
fn package_versions() {
    assert_eq!(
        PackageVersion::parse("1.20.3").unwrap(),
        PackageVersion::new(1, 20, 3)
    );
    assert_eq!(PackageVersion::parse("0.0.0").unwrap().to_string(), "0.0.0");
    for bad in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "01.2.3",
        "1.2.x",
        "1.2.3-rc1",
        "1..3",
        "99999999999.0.0",
    ] {
        assert_eq!(
            PackageVersion::parse(bad).unwrap_err().code(),
            "world.package_version",
            "{bad}"
        );
    }
    assert!(PackageVersion::new(1, 2, 3) < PackageVersion::new(1, 10, 0));
}

#[test]
fn lock_resolves_names_to_specs() {
    let name = PackageName::parse("zap/passives").unwrap();
    let lock = Lock::new().with(name.clone(), PackageVersion::new(1, 0, 0));
    let spec = lock.spec(&name).unwrap();
    assert_eq!(spec.to_string(), "@zap/passives:1.0.0");
    assert!(lock.spec(&PackageName::parse("zap/other").unwrap()).is_none());
}
