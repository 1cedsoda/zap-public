use super::super::super::tests::main;
use super::super::design::check;
use super::super::quantity::Quantity;
use zap_base::num::Bound;

/// The codes of a module body, and the voltages of its nets.
fn fields(body: &str) -> (Vec<String>, Vec<Quantity>) {
    let checked = main(&format!(
        "use std::units::*\nuse std::electrical::*\nmodule Main() {{\n{body}\n}}\n"
    ));
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    let (design, found) = check(&checked);
    let design = design.unwrap();
    let voltages = (0..design.nets.len()).map(|net| design.value(design.net_var(net, 0).unwrap()));
    let codes = found.iter().map(|d| d.code.as_str().to_owned());
    (codes.collect(), voltages.collect())
}
/// The codes of a module body, and what the fields `a`, `b`, .. of its nets settled to.
fn settled(body: &str) -> (Vec<String>, Vec<String>) {
    let (codes, values) = fields(body);
    (codes, values.iter().map(Quantity::to_string).collect())
}

fn sound(body: &str) -> Vec<String> {
    let (codes, values) = settled(body);
    assert_eq!(codes, Vec::<String>::new(), "{values:?}");
    values
}

#[test]
fn a_linear_circle_ends_at_its_exact_fixpoint() {
    let body = "  net a { voltage: 0V .. 100V }\n  net b\n  a.voltage = b.voltage / 2 + 1V\n  b.voltage = a.voltage\n  \
                assert a.voltage == 2V";
    assert_eq!(sound(body), ["2", "2"]);
    // A third is no decimal and no float.
    let body = "  net a { voltage: 0V .. 100V }\n  net b\n  a.voltage = b.voltage / 7 + 1V\n  b.voltage = a.voltage / 3\n  \
                assert a.voltage == 1.05V and b.voltage == 0.35V";
    assert_eq!(sound(body), ["1.05", "0.35"]);
}

#[test]
fn a_circle_with_tolerances_keeps_its_range() {
    // At most 0.5·1.1·x + 1, at least 0.5·0.9·x + 1.
    let body = "  net a { voltage: 0V .. 100V }\n  net b\n  a.voltage in b.voltage * (0.5 ± 10%) + 1V\n  \
                b.voltage = a.voltage";
    let values = sound(body);
    assert_eq!(values[0], format!("{} .. {}", 1.0 / 0.55, 1.0 / 0.45));
}

#[test]
fn a_circle_through_several_nets_and_a_subtraction() {
    let body = "  net a { voltage: -50V .. 50V }\n  net b { voltage: -50V .. 50V }\n  net c\n  \
                a.voltage = 6V - b.voltage / 2\n  b.voltage = c.voltage / 3\n  c.voltage = a.voltage - 1V";
    // a = 6 - (a - 1) / 6
    let a = 37.0 / 7.0;
    assert_eq!(
        sound(body),
        [
            a.to_string(),
            (10.0f64 / 7.0).to_string(),
            (30.0f64 / 7.0).to_string()
        ]
    );
}

#[test]
fn a_circle_without_a_solution_leaves_nothing() {
    let body =
        "  net a { voltage: 0V .. 100V }\n  net b\n  a.voltage = b.voltage + 1mV\n  b.voltage = a.voltage";
    assert_eq!(settled(body).0, ["field.empty"]);
    // Its only solution, -1 V, lies outside.
    let body =
        "  net a { voltage: 0V .. 100V }\n  net b\n  a.voltage = b.voltage * 2 + 1V\n  b.voltage = a.voltage";
    assert_eq!(settled(body).0, ["field.empty"]);
}

/// Circles of relations made around a known solution, with sums, factors, products and quotients: it is never lost.
#[test]
fn a_solution_is_never_narrowed_away() {
    let mut state = 7u64;
    let mut below = |n: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % n
    };
    for _ in 0..150 {
        let at: Vec<i64> = (0..3).map(|_| below(9) as i64 + 1).collect();
        let mut body = String::new();
        for (name, x) in ["a", "b", "c"].iter().zip(&at) {
            let (lo, hi) = (x - below(5) as i64, x + below(20) as i64);
            body += &format!("  net {name} {{ voltage: ({lo}V) .. ({hi}V) }}\n");
        }
        for i in 0..3 {
            let (j, k) = ((i + 1) % 3, (i + 1 + below(2) as usize) % 3);
            let (n, d) = (below(7) as i64 - 3, below(4) as i64 + 1);
            let [x, y, z] = [i, j, k].map(|i| ["a", "b", "c"][i]);
            // The term and `d` times its value at the solution.
            let (term, value) = match below(4) {
                0 => (
                    format!("{y}.voltage * {z}.voltage * ({n}) / 1V / {d}"),
                    n * at[j] * at[k],
                ),
                1 => (
                    format!("{y}.voltage * ({n}) / {d} - {z}.voltage"),
                    n * at[j] - d * at[k],
                ),
                _ => (format!("{y}.voltage * ({n}) / {d}"), n * at[j]),
            };
            let rest = at[i] * d - value;
            body += &format!("  {x}.voltage = {term} + ({rest}V) / {d}\n");
        }
        let (codes, values) = fields(&body);
        assert!(
            codes.iter().all(|c| c == "settle.unconverged"),
            "{codes:?} {values:?}\n{body}"
        );
        for (value, x) in values.iter().zip(&at) {
            assert!(value.has(&Bound::from(*x)), "{x} is not in {value}\n{body}");
        }
    }
}

#[test]
fn a_circle_that_says_nothing_changes_nothing() {
    let body = "  net a { voltage: 1V .. 3V }\n  net b\n  a.voltage = b.voltage\n  b.voltage = a.voltage";
    assert_eq!(sound(body), ["1 .. 3", "1 .. 3"]);
}

#[test]
fn envelopes_enclose_a_circle_that_is_not_linear() {
    // x = x² / 4 + 0.75 has the solutions 1 and 3.
    let body = "  net a { voltage: 0V .. 2V }\n  net b\n  a.voltage = b.voltage * b.voltage / 4V + 0.75V\n  \
                b.voltage = a.voltage\n  assert a.voltage >= 0.999V and a.voltage <= 1.001V";
    sound(body);
    // x = x² / 4 + 1 touches at 2: every step gains less than the one before.
    let body = "  net a { voltage: 0V .. 2V }\n  net b\n  a.voltage = b.voltage * b.voltage / 4V + 1V\n  \
                b.voltage = a.voltage\n  assert a.voltage >= 1.9V";
    assert_eq!(settled(body).0, ["settle.unconverged"]);
}
