use super::*;

fn p(text: &str) -> Path {
    Path::parse(text).unwrap()
}

fn sym(passive: bool, names: &[&str]) -> SymIn {
    SymIn {
        passive,
        names: names.iter().map(|n| p(n)).collect(),
    }
}

fn net(terms: &[(usize, usize)]) -> NetInfo {
    NetInfo {
        name: String::new(),
        text: String::new(),
        named: false,
        rail: None,
        bus: None,
        roomy: false,
        terms: terms.iter().map(|&(sym, pin)| Term { sym, pin }).collect(),
    }
}

#[test]
fn a_bus_keeps_one_side_and_faces_its_peer() {
    // The mcu has more pins than the bar, so it drives.
    let syms = [
        sym(false, &["led[0]", "led[1]", "pb6"]),
        sym(false, &["data[0]", "data[1]"]),
    ];
    let nets = [net(&[(0, 0), (1, 0)]), net(&[(0, 1), (1, 1)])];
    let mut roles = vec![vec![None; 3], vec![None; 2]];
    fill(&mut roles, &syms, &nets);
    assert_eq!(roles[0], vec![Some(PinRole::Output), Some(PinRole::Output), None]);
    assert_eq!(roles[1], vec![Some(PinRole::Input); 2]);
}

#[test]
fn an_interface_port_is_one_group() {
    let syms = [
        sym(false, &["pb6", "pb7", "x", "y"]),
        sym(false, &["i2c.scl", "i2c.sda"]),
    ];
    // Only scl is wired; sda follows it.
    let nets = [net(&[(0, 0), (1, 0)])];
    let mut roles = vec![vec![None; 4], vec![None; 2]];
    fill(&mut roles, &syms, &nets);
    assert_eq!(roles[1], vec![Some(PinRole::Input); 2]);
}

#[test]
fn known_roles_vote_and_passives_stay_out() {
    // The pin faces a known output even though its own symbol is bigger.
    let syms = [
        sym(false, &["out"]),
        sym(false, &["a", "b", "c"]),
        sym(true, &["a", "b"]),
    ];
    let nets = [net(&[(0, 0), (1, 0), (2, 0)])];
    let mut roles = vec![vec![Some(PinRole::Output)], vec![None; 3], vec![None; 2]];
    fill(&mut roles, &syms, &nets);
    assert_eq!(roles[1], vec![Some(PinRole::Input), None, None]);
    assert_eq!(roles[2], vec![None; 2]);
}

#[test]
fn equal_sizes_go_by_path_order() {
    let syms = [sym(false, &["a", "b"]), sym(false, &["c", "d"])];
    let nets = [net(&[(0, 0), (1, 0)])];
    let mut roles = vec![vec![None; 2], vec![None; 2]];
    fill(&mut roles, &syms, &nets);
    assert_eq!(roles[0], vec![Some(PinRole::Output), None]);
    assert_eq!(roles[1], vec![Some(PinRole::Input), None]);
}

#[test]
fn a_passive_across_two_open_pins_puts_them_on_one_side() {
    // A crystal on xin and xout, each also on a load capacitor.
    let syms = [
        sym(false, &["adc", "xin", "xout"]),
        sym(true, &["a", "b"]),
        sym(true, &["a", "b"]),
    ];
    let nets = [net(&[(0, 1), (1, 0), (2, 0)]), net(&[(0, 2), (1, 1)])];
    let mut roles = vec![vec![None; 3], vec![None; 2], vec![None; 2]];
    fill(&mut roles, &syms, &nets);
    assert_eq!(roles[0], vec![None, Some(PinRole::Output), Some(PinRole::Output)]);
    assert_eq!(roles[1], vec![None, None]);
}
