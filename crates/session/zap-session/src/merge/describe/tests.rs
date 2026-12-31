use std::sync::Arc;

use super::super::{Files, difference};
use super::describe;

fn described(before: &str, after: &str) -> Vec<String> {
    let one = |text: &str| Files::from([("main.pcb.zap".to_owned(), Arc::from(text))]);
    let found = difference("Main", &one(before), &one(after));
    found.changes.iter().map(describe).collect()
}

#[test]
fn changes_read_by_object_and_property() {
    let before = "\
module Main() {
    let r_hi = Resistor(value: 24kΩ) { a: vin }
    let n = 1
    port p: Net
}
place(c3, at: (1mm, 2mm), rot: 90deg)
place(c4, at: (1mm, 2mm))
";
    let after = "\
module Main() {
    let r_hi = Resistor(value: 27kΩ, power: 1W) { a: vin }
    let n = 2
    let r3 = Resistor(value: 1kΩ)
}
place(c3, at: (2.2mm, 2mm), rot: 180deg)
place(c4, at: (4mm, 6mm))
";
    assert_eq!(
        described(before, after),
        [
            "~ Main.r_hi.value: 24kΩ becomes 27kΩ",
            "+ Main.r_hi.power: 1W",
            "~ Main.n: 1 becomes 2",
            "+ Main.r3: let r3 = Resistor(value: 1kΩ)",
            "- Main.p: port p: Net",
            "~ c3 moved by 1.2mm: (1mm, 2mm) becomes (2.2mm, 2mm)",
            "~ place c3 rot: 90deg becomes 180deg",
            "~ c4 moved by 5mm: (1mm, 2mm) becomes (4mm, 6mm)",
        ]
    );
}

#[test]
fn text_of_several_lines_stands_below() {
    let after = "module A() {\n    let x = 1\n}\n";
    assert_eq!(
        described("use a::b\n", &format!("use a::b\n{after}")),
        ["+ A\n    + module A() {\n    +     let x = 1\n    + }"]
    );
}
