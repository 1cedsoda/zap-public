use super::*;

#[test]
fn roles_from_names() {
    assert_eq!(role_from_name("GND"), Some(PinRole::Return));
    assert_eq!(role_from_name("agnd"), Some(PinRole::Return));
    assert_eq!(role_from_name("vss"), Some(PinRole::Return));
    assert_eq!(role_from_name("vcc"), Some(PinRole::Supply));
    assert_eq!(role_from_name("3v3"), Some(PinRole::Supply));
    assert_eq!(role_from_name("+5v"), Some(PinRole::Supply));
    assert_eq!(role_from_name("v5"), Some(PinRole::Supply));
    assert_eq!(role_from_name("vin"), Some(PinRole::Input));
    assert_eq!(role_from_name("en"), Some(PinRole::Input));
    assert_eq!(role_from_name("vout"), Some(PinRole::Output));
    assert_eq!(role_from_name("out"), Some(PinRole::Output));
    assert_eq!(role_from_name("a"), None);
    assert_eq!(role_from_name("mid"), None);
    assert_eq!(role_from_name("v"), None);
}

#[test]
fn passives_by_component_name() {
    assert_eq!(passive_kind("Resistor"), Some(PassiveKind::Resistor));
    assert_eq!(passive_kind("R"), Some(PassiveKind::Resistor));
    assert_eq!(passive_kind("Capacitor0402"), Some(PassiveKind::Capacitor));
    assert_eq!(passive_kind("Led"), Some(PassiveKind::Led));
    assert_eq!(passive_kind("Diode"), Some(PassiveKind::Diode));
    assert_eq!(passive_kind("Inductor"), Some(PassiveKind::Inductor));
    assert_eq!(passive_kind("Ldo"), None);
    assert_eq!(passive_kind("Rp2040"), None);
    assert_eq!(passive_kind("Reset"), None);
}

#[test]
fn rails_from_names() {
    assert_eq!(rail_from_name("gnd"), Some(RailKind::Ground));
    assert_eq!(rail_from_name("vdd"), Some(RailKind::Supply));
    assert_eq!(rail_from_name("vin"), None);
}

#[test]
fn roles_need_a_whole_word_at_an_end() {
    for name in [
        "drain",
        "gain",
        "pin",
        "main",
        "domain",
        "interrupt",
        "inhibit_n",
        "index",
        "layout",
        "timeout",
        "nc",
        "dnc",
    ] {
        assert_eq!(role_from_name(name), None, "{name}");
    }
    assert_eq!(role_from_name("en_n"), Some(PinRole::Input));
    assert_eq!(role_from_name("in_p"), Some(PinRole::Input));
    assert_eq!(role_from_name("VinSense"), Some(PinRole::Input));
    assert_eq!(role_from_name("out1"), Some(PinRole::Output));
    assert_eq!(role_from_name("spi_tx"), Some(PinRole::Output));
    assert_eq!(role_from_name("gnd_sense"), Some(PinRole::Return));
    assert_eq!(role_from_name("vee"), Some(PinRole::Supply));
    assert_eq!(role_from_name("com"), None);
}

#[test]
fn an_led_is_led_and_nothing_after_it() {
    assert_eq!(passive_kind("Led0603"), Some(PassiveKind::Led));
    assert_eq!(passive_kind("Led_Red"), Some(PassiveKind::Led));
    assert_eq!(passive_kind("LedDriver"), None);
    assert_eq!(passive_kind("Ledger"), None);
}
