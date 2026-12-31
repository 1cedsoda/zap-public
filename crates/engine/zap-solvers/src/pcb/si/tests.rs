use super::*;
use zap_base::num::Nm;

fn um(x: f64) -> Nm {
    Nm((x * 1000.0).round() as i64)
}

/// The `i`-th member of the van der Corput sequence of a base: points that fill the unit interval evenly.
fn halton(mut i: usize, base: usize) -> f64 {
    let (mut value, mut scale) = (0.0, 1.0);
    while i > 0 {
        scale /= base as f64;
        value += scale * (i % base) as f64;
        i /= base;
    }
    value
}

/// A line from the space of real cross-sections: coordinate `k` of point `i` picks each dimension.
fn sample(model: Model, i: usize) -> Line {
    let at = |k: usize| halton(i, [2, 3, 5, 7, 11, 13, 17, 19][k]);
    let log = |k: usize, lo: f64, hi: f64| um(lo * (hi / lo).powf(at(k)));
    let height = log(0, 60.0, 1600.0);
    let er = |k: usize| 2.2 + 8.0 * at(k) * at(k);
    let mut line = Line {
        width: log(1, 75.0, 3000.0),
        thickness: um(70.0 * at(2)),
        pair_gap: None,
        coplanar_gap: None,
        below: Dielectric { height, er: er(3) },
        above: Above::Open(None),
    };
    let gap = Some(log(4, 75.0, 2000.0));
    let plane = Above::Plane(Dielectric {
        height: log(5, 60.0, 1600.0),
        er: line.below.er * (0.75 + 0.5 * at(6)),
    });
    match model {
        Model::Microstrip => {}
        Model::CoveredMicrostrip => {
            let er = 2.2 + 3.0 * at(4);
            line.above = Above::Open(Some(if i.is_multiple_of(2) {
                Cover::conformal(log(5, 8.0, 60.0), er)
            } else {
                Cover::embedding(log(5, 50.0, 500.0), line.thickness, er)
            }));
        }
        Model::Stripline => line.above = plane,
        Model::GroundedCoplanar => line.coplanar_gap = gap,
        Model::MicrostripPair => line.pair_gap = gap,
        Model::StriplinePair => {
            line.pair_gap = gap;
            line.above = plane;
        }
    }
    line
}

fn modes(i: &Impedance) -> Vec<Mode> {
    match i.modes {
        Modes::Single(m) => vec![m],
        Modes::Pair { even, odd } => vec![even, odd],
    }
}

/// Relative errors of impedance and delay of the closed form against the field solver, the largest of the modes.
fn errors(line: &Line) -> (f64, f64) {
    let closed = impedance(line, Method::ClosedForm).unwrap();
    let field = impedance(line, Method::Field).unwrap();
    modes(&closed)
        .iter()
        .zip(modes(&field))
        .fold((0.0, 0.0), |worst, (c, f)| {
            let off = |a: Band, b: Band| (a.nominal / b.nominal - 1.0).abs();
            (
                f64::max(worst.0, off(c.impedance, f.impedance)),
                f64::max(worst.1, off(c.delay_per_metre, f.delay_per_metre)),
            )
        })
}

/// Every model holds its stated error over its whole stated range, not only near the usual lines.
fn holds_its_error(model: Model) {
    let info = model.info();
    let lines: Vec<Line> = (1..)
        .map(|i| sample(model, i))
        .filter(|l| model.excursions(l).is_empty())
        .take(40)
        .collect();
    for line in lines {
        let (z, delay) = errors(&line);
        assert!(
            z <= info.impedance_error,
            "{}: impedance off by {z:.4} for {line:?}",
            info.name
        );
        assert!(
            delay <= info.delay_error,
            "{}: delay off by {delay:.4} for {line:?}",
            info.name
        );
    }
}

#[test]
fn microstrip_holds_its_error() {
    holds_its_error(Model::Microstrip);
}

#[test]
fn covered_microstrip_holds_its_error() {
    holds_its_error(Model::CoveredMicrostrip);
}

#[test]
fn stripline_holds_its_error() {
    holds_its_error(Model::Stripline);
}

#[test]
fn grounded_coplanar_holds_its_error() {
    holds_its_error(Model::GroundedCoplanar);
}

#[test]
fn microstrip_pair_holds_its_error() {
    holds_its_error(Model::MicrostripPair);
}

#[test]
fn stripline_pair_holds_its_error() {
    holds_its_error(Model::StriplinePair);
}

fn copper(thickness: f64) -> Layer {
    Layer::Copper {
        thickness: um(thickness),
    }
}

fn laminate(height: f64, er: f64) -> Layer {
    Layer::Dielectric(Dielectric {
        height: um(height),
        er,
    })
}

const MASK: Cover = Cover {
    on_base: Nm(30_480),
    on_trace: Nm(15_240),
    er: 3.8,
};

fn mask() -> Layer {
    let Cover {
        on_base,
        on_trace,
        er,
    } = MASK;
    Layer::Coat {
        on_base,
        on_trace,
        er,
    }
}

/// JLC04161H-7628 with the solder mask of the fab, from <https://jlcpcb.com/impedance> (read 2026-12-24).
fn four_layers() -> Vec<Layer> {
    vec![
        mask(),
        copper(35.0),
        laminate(210.4, 4.4),
        copper(15.2),
        laminate(1065.0, 4.6),
        copper(15.2),
        laminate(210.4, 4.4),
        copper(35.0),
        mask(),
    ]
}

/// A symmetric six-layer board with signals on L3 and L4, off centre between L2 and L5.
fn six_layers() -> Vec<Layer> {
    vec![
        mask(),
        copper(35.0),
        laminate(99.4, 4.1),
        copper(15.2),
        laminate(550.0, 4.6),
        copper(15.2),
        laminate(108.8, 4.2),
        copper(15.2),
        laminate(550.0, 4.6),
        copper(15.2),
        laminate(99.4, 4.1),
        copper(35.0),
        mask(),
    ]
}

fn trace(width: f64, pair_gap: Option<f64>, coplanar_gap: Option<f64>) -> Trace {
    Trace {
        width: um(width),
        pair_gap: pair_gap.map(um),
        coplanar_gap: coplanar_gap.map(um),
    }
}

/// On reference stackups the closed forms stay within their stated error.
#[test]
fn closed_forms_agree_with_the_solver_on_reference_stackups() {
    let bare = |mut layers: Vec<Layer>| {
        layers.retain(|l| !matches!(l, Layer::Coat { .. }));
        layers
    };
    let two = vec![copper(35.0), laminate(1470.0, 4.5), copper(35.0)];
    let cases: Vec<(Vec<Layer>, usize, Vec<usize>)> = vec![
        (four_layers(), 1, vec![3]),
        (four_layers(), 7, vec![5]),
        (bare(four_layers()), 0, vec![2]),
        (six_layers(), 1, vec![3]),
        (bare(six_layers()), 0, vec![2]),
        (six_layers(), 5, vec![3, 9]),
        (six_layers(), 5, vec![3, 7]),
        (two, 0, vec![2]),
    ];
    let mut seen = std::collections::BTreeSet::new();
    for (layers, signal, planes) in cases {
        for width in [120.0, 200.0, 360.0] {
            for (pair, coplanar) in [
                (None, None),
                (Some(130.0), None),
                (Some(200.0), None),
                (None, Some(150.0)),
            ] {
                let line = line_on(&layers, signal, &planes, trace(width, pair, coplanar)).unwrap();
                let Some(model) = Model::of(&line).filter(|m| m.excursions(&line).is_empty()) else {
                    continue;
                };
                let (z, delay) = errors(&line);
                assert!(z <= model.info().impedance_error, "{model:?} {z:.4} {line:?}");
                assert!(delay <= model.info().delay_error, "{model:?} {delay:.4} {line:?}");
                seen.insert(model);
            }
        }
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), Model::ALL);
}

fn section(bounds: [i64; 4], conductors: Vec<field::Conductor>, sides: field::Wall) -> field::Section {
    field::Section {
        bounds: rect(bounds),
        bottom: field::Wall::Ground,
        top: field::Wall::Ground,
        sides,
        regions: Vec::new(),
        conductors,
    }
}

fn rect([x0, y0, x1, y1]: [i64; 4]) -> field::Rect {
    field::Rect {
        x0: Nm(x0),
        y0: Nm(y0),
        x1: Nm(x1),
        y1: Nm(y1),
    }
}

/// A square in a square of twice its side: the capacitance is known from a conformal map to be 10.2340925 times
/// the vacuum permittivity.
#[test]
fn the_solver_meets_the_exact_square_coaxial_line() {
    let inner = field::Conductor {
        rect: rect([50_000, 50_000, 150_000, 150_000]),
        role: field::Role::Signal(0),
    };
    let c = field::capacitance(&section(
        [0, 0, 200_000, 200_000],
        vec![inner],
        field::Wall::Ground,
    ))
    .unwrap();
    let off = c.air[0][0] / 10.234_092_5 - 1.0;
    assert!(off.abs() < 1e-3, "{off}");
    assert!(off.abs() <= c.error);
}

/// Cohn's forms for thin centred strips are exact, so here they test the solver.
#[test]
fn the_solver_meets_the_exact_thin_stripline() {
    for (width, gap) in [(100.0, 100.0), (200.0, 400.0), (400.0, 150.0)] {
        let side = Dielectric {
            height: um(200.0),
            er: 4.2,
        };
        let mut line = Line {
            width: um(width),
            thickness: Nm(0),
            pair_gap: None,
            coplanar_gap: None,
            below: side,
            above: Above::Plane(side),
        };
        assert!(errors(&line).0 < 3e-3);
        line.pair_gap = Some(um(gap));
        assert!(errors(&line).0 < 3e-3);
    }
}

/// Widths another field solver gives for JLC04161H-7628E (0.4284 mm of er 4.4, 35 µm copper, [`MASK`]):
/// <https://www.indierf.com/tools/stackups/jlc04161h-7628e>, read 2026-12-24.
#[test]
fn published_widths_give_the_published_impedances() {
    let line = |width: f64, pair_gap: Option<f64>, cover: Option<Cover>| Line {
        width: um(width),
        thickness: um(35.0),
        pair_gap: pair_gap.map(um),
        coplanar_gap: None,
        below: Dielectric {
            height: um(428.4),
            er: 4.4,
        },
        above: Above::Open(cover),
    };
    for (line, published) in [
        (line(780.0, None, None), 50.0),
        (line(760.0, None, Some(MASK)), 50.0),
        (line(299.0, Some(127.0), Some(MASK)), 90.0),
        (line(200.0, Some(127.0), Some(MASK)), 100.0),
    ] {
        let i = impedance(&line, Method::Field).unwrap();
        let ohms = i.single().or(i.differential()).unwrap().nominal;
        assert!(
            (ohms / published - 1.0).abs() < 0.01,
            "{ohms} instead of {published}"
        );
    }
}
fn outer(width: f64, pair_gap: Option<f64>) -> Line {
    let mut layers = four_layers();
    layers.retain(|l| !matches!(l, Layer::Coat { .. }));
    line_on(&layers, 0, &[2], trace(width, pair_gap, None)).unwrap()
}

#[test]
fn a_line_outside_the_range_says_so() {
    let line = outer(8000.0, None);
    let closed = impedance(&line, Method::ClosedForm).unwrap();
    assert_eq!(closed.source, Source::Model(Model::Microstrip));
    let [excursion] = closed.excursions[..] else {
        panic!("{closed:?}")
    };
    assert_eq!(excursion.range.parameter, Parameter::WidthToHeight);
    assert!(excursion.value > excursion.range.max);
    assert!(closed.single().unwrap().range.hi().is_infinite());

    let auto = impedance(&line, Method::Auto).unwrap();
    assert_eq!(auto.source, Source::Field);
    assert!(auto.within_range());
    assert!(auto.single().unwrap().range.hi().is_finite());
}

#[test]
fn without_a_model_the_solver_answers() {
    let line = line_on(&four_layers(), 1, &[3], trace(150.0, Some(150.0), Some(200.0))).unwrap();
    assert_eq!(Model::of(&line), None);
    assert!(matches!(
        impedance(&line, Method::ClosedForm).unwrap_err().kind(),
        SiErrorKind::NoModel
    ));
    let auto = impedance(&line, Method::Auto).unwrap();
    assert_eq!(auto.source, Source::Field);
    // Mask and coplanar ground both lower the impedance of the bare pair.
    let bare = impedance(&outer(150.0, Some(150.0)), Method::Auto).unwrap();
    assert!(auto.differential().unwrap().nominal < bare.differential().unwrap().nominal);
}

#[test]
fn a_far_pair_is_two_single_lines() {
    let mut inner = line_on(&six_layers(), 5, &[3, 9], trace(150.0, None, None)).unwrap();
    for line in [outer(300.0, None), inner] {
        let single = impedance(&line, Method::Field).unwrap().single().unwrap().nominal;
        let pair = impedance(
            &Line {
                pair_gap: Some(um(20_000.0)),
                ..line
            },
            Method::Field,
        )
        .unwrap();
        for mode in modes(&pair) {
            assert!((mode.impedance.nominal / single - 1.0).abs() < 0.01);
        }
    }
    inner.pair_gap = Some(um(1.0e5));
    let far = impedance(&inner, Method::ClosedForm).unwrap();
    assert!(modes(&far).iter().all(|m| m.impedance.nominal.is_finite()));
}

#[test]
fn delay_follows_from_the_permittivity() {
    // In a homogeneous dielectric it does not depend on the shape.
    let side = Dielectric {
        height: um(200.0),
        er: 4.0,
    };
    let line = Line {
        width: um(150.0),
        thickness: um(15.0),
        pair_gap: None,
        coplanar_gap: None,
        below: side,
        above: Above::Plane(side),
    };
    for method in [Method::ClosedForm, Method::Field] {
        let result = impedance(&line, method).unwrap();
        let delay = result.signal_mode().delay(um(100_000.0));
        let expected = 0.1 * 2.0 / SPEED_OF_LIGHT;
        assert!((delay.nominal / expected - 1.0).abs() < 1e-9);
        assert!(delay.range.contains(expected));
    }
}

const BOUNDS: (Nm, Nm) = (Nm(75_000), Nm(3_000_000));

#[test]
fn a_width_solves_for_its_impedance() {
    let target = Target {
        quantity: Quantity::Single,
        ohms: 50.0,
    };
    for method in [Method::Auto, Method::Field] {
        let s = solve(&outer(100.0, None), Unknown::Width, target, BOUNDS, method).unwrap();
        assert!((s.impedance.single().unwrap().nominal / 50.0 - 1.0).abs() < 2e-4);
        assert_eq!(s.line.width, s.value);
        // Hammerstad's formulas give 50 Ω at 0.375 mm.
        assert!((350_000..400_000).contains(&s.value.0), "{:?}", s.value);
    }
}

#[test]
fn a_pair_solves_for_width_and_for_gap() {
    let target = Target {
        quantity: Quantity::Differential,
        ohms: 90.0,
    };
    let by_width = solve(
        &outer(100.0, Some(150.0)),
        Unknown::Width,
        target,
        BOUNDS,
        Method::Auto,
    )
    .unwrap();
    assert_eq!(by_width.impedance.source, Source::Model(Model::MicrostripPair));
    let by_gap = solve(&by_width.line, Unknown::PairGap, target, BOUNDS, Method::Auto).unwrap();
    assert!((by_gap.value.0 - 150_000).abs() <= 2, "{:?}", by_gap.value);

    // Solder mask on a pair has no closed form.
    let masked = line_on(&four_layers(), 1, &[3], trace(100.0, Some(150.0), None)).unwrap();
    let s = solve(&masked, Unknown::Width, target, BOUNDS, Method::Auto).unwrap();
    assert_eq!(s.impedance.source, Source::Field);
    assert!(s.value < by_width.value);
}

#[test]
fn an_unreachable_target_names_what_can_be_reached() {
    let target = Target {
        quantity: Quantity::Single,
        ohms: 300.0,
    };
    let error = solve(&outer(100.0, None), Unknown::Width, target, BOUNDS, Method::Auto).unwrap_err();
    let SiErrorKind::Unreachable { low, high, .. } = error.kind() else {
        panic!("{error}")
    };
    assert!(*low < 20.0 && *high > 80.0 && *high < 300.0);
    let gap = solve(
        &outer(100.0, None),
        Unknown::PairGap,
        target,
        BOUNDS,
        Method::Auto,
    );
    assert!(matches!(gap.unwrap_err().kind(), SiErrorKind::NotInLine));
}

#[test]
fn layers_give_the_line() {
    let layers = four_layers();
    let t = trace(200.0, None, None);
    // Top and bottom of a symmetric board are the same line.
    let top = line_on(&layers, 1, &[3, 5], t).unwrap();
    assert_eq!(top, line_on(&layers, 7, &[3, 5], t).unwrap());
    assert_eq!(top.above, Above::Open(Some(MASK)));

    // Over L3 with L2 etched away: 210.4 + 15.2 + 1065 µm in series.
    let over = line_on(&layers, 1, &[5], t).unwrap();
    assert_eq!(over.below.height, um(1290.6));
    assert!((over.below.er - 1290.6 / (225.6 / 4.4 + 1065.0 / 4.6)).abs() < 1e-9);

    let inner = line_on(&layers, 3, &[1, 5], t).unwrap();
    assert_eq!(
        inner.below,
        Dielectric {
            height: um(1065.0),
            er: 1065.0 / (1065.0 / 4.6)
        }
    );
    assert!(matches!(inner.above, Above::Plane(d) if d.height == um(210.4)));

    // An inner trace without a plane above it is embedded.
    let embedded = line_on(&layers, 3, &[5], t).unwrap();
    assert!(matches!(embedded.above, Above::Open(Some(c)) if c.on_trace == um(210.4 + 35.0)));

    assert!(matches!(
        line_on(&layers, 1, &[], t).unwrap_err().kind(),
        SiErrorKind::NoReference { layer: 1, .. }
    ));
    assert!(matches!(
        line_on(&layers, 2, &[3], t).unwrap_err().kind(),
        SiErrorKind::Layer { layer: 2, .. }
    ));
    assert!(matches!(
        line_on(&layers, 1, &[1], t).unwrap_err().kind(),
        SiErrorKind::Layer { layer: 1, .. }
    ));
}

#[test]
fn malformed_input_is_an_error() {
    let mut line = outer(100.0, None);
    line.width = Nm(0);
    assert!(matches!(
        line.check().unwrap_err().kind(),
        SiErrorKind::Geometry { field: "width", .. }
    ));
    line.width = um(100.0);
    line.below.er = 0.5;
    assert!(matches!(
        impedance(&line, Method::Auto).unwrap_err().kind(),
        SiErrorKind::Geometry {
            field: "below.er",
            ..
        }
    ));

    let strip = |x0: i64, i| field::Conductor {
        rect: rect([x0, 100, x0 + 100, 100]),
        role: field::Role::Signal(i),
    };
    let bad = |conductors| field::capacitance(&section([0, 0, 1000, 200], conductors, field::Wall::Open));
    assert!(bad(vec![strip(100, 0), strip(300, 1)]).is_ok());
    assert!(bad(vec![]).is_err());
    assert!(bad(vec![strip(100, 1)]).is_err());
    assert!(bad(vec![strip(100, 0), strip(150, 1)]).is_err());
    assert!(bad(vec![strip(950, 0)]).is_err());
}

#[test]
fn every_model_names_its_sources() {
    for model in Model::ALL {
        let info = model.info();
        assert!(!info.references.is_empty() && !info.ranges.is_empty());
        assert!(info.ranges.iter().all(|r| r.min < r.max));
    }
}

/// The same bits natively and on wasm (`tools/wasm_determinism.sh` runs this under wasmtime).
#[test]
fn results_are_identical_on_every_platform() {
    let line = outer(200.0, Some(150.0));
    let bits: Vec<u64> = [Method::ClosedForm, Method::Field]
        .iter()
        .map(|&m| {
            impedance(&line, m)
                .unwrap()
                .differential()
                .unwrap()
                .nominal
                .to_bits()
        })
        .collect();
    assert_eq!(bits, [4_636_936_454_476_476_648, 4_636_967_951_253_154_974]);
}
