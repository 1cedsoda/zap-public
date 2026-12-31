//! The waveforms of a test run as the viewer draws them: curves in volts over seconds, the limits of the assertions on
//! them, the part of the time that is shown, and the numbers on the axes.

use gpui::SharedString;
use zap_protocol::testing::{TestOutcome, TestReport, TestRun, WaveInfo, WaveKind};

use crate::theme::{Appearance, Rgba, Severity};

/// No red or green, which are the outcomes of the assertions.
const LIGHT: [u32; 6] = [0x1f6fd6, 0xb75301, 0x8a3ffc, 0x00767a, 0xb8327a, 0x6b5b00];
const DARK: [u32; 6] = [0x6aa8ff, 0xff9d4d, 0xbe95ff, 0x3ddbd9, 0xff7eb6, 0xd6c34a];
/// The most that the time axis is stretched.
const CLOSEST: f64 = 1e-4;

/// The color of the net at a place of [`nets`].
pub fn color(index: usize, appearance: Appearance) -> Rgba {
    let colors = match appearance {
        Appearance::Light => LIGHT,
        Appearance::Dark => DARK,
    };
    Rgba::hex(colors[index % colors.len()])
}

#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub net: String,
    pub kind: WaveKind,
    /// Seconds and volts.
    pub points: Vec<(f64, f64)>,
}

/// Where the seeded samples of a net are.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub net: String,
    /// Seconds and volts, as `high`.
    pub low: Vec<(f64, f64)>,
    pub high: Vec<(f64, f64)>,
}

/// The net with what tells a curve from the nominal one.
pub fn label(net: &str, kind: WaveKind) -> SharedString {
    let what = match kind {
        WaveKind::Nominal => return net.to_owned().into(),
        WaveKind::Highest => t!("waves-highest"),
        WaveKind::Lowest => t!("waves-lowest"),
        WaveKind::Sample => t!("waves-sample"),
        WaveKind::SamplesLow | WaveKind::SamplesHigh => t!("waves-samples"),
    };
    t!("waves-of", net = net, what = what)
}

fn points(wave: &WaveInfo) -> Vec<(f64, f64)> {
    let times = wave.times_ps.iter().map(|t| *t as f64 / 1e12);
    let volts = wave.microvolts.iter().map(|v| *v as f64 / 1e6);
    times.zip(volts).collect()
}

/// Between two times a curve has to stay between two voltages.
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    /// The assertion of the run that says so.
    pub assertion: usize,
    pub net: String,
    pub outcome: TestOutcome,
    pub from: f64,
    /// As `from` for the value at one time.
    pub until: f64,
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// It is about the corners of the tolerances, not about the drawn curve.
    pub corners: bool,
}

/// What the viewer shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot {
    /// The test with its arguments.
    pub title: String,
    /// Net by net, the nominal one first.
    pub curves: Vec<Curve>,
    pub bands: Vec<Band>,
    pub limits: Vec<Limit>,
    /// The end of the simulated time.
    pub stop: f64,
    /// The assertion that is picked out.
    pub picked: Option<usize>,
}

impl Plot {
    /// The simulated run `course` of a test run.
    pub fn new(title: String, run: &TestRun, course: usize) -> Plot {
        let waves = || run.waves.iter().filter(|w| w.run == course);
        let is_band = |w: &&WaveInfo| matches!(w.kind, WaveKind::SamplesLow | WaveKind::SamplesHigh);
        let curves = waves().filter(|w| !is_band(w)).map(|w| Curve {
            net: w.net.clone(),
            kind: w.kind,
            points: points(w),
        });
        let mut curves: Vec<Curve> = curves.collect();
        let mut nets: Vec<&String> = Vec::new();
        for wave in waves() {
            if !nets.contains(&&wave.net) {
                nets.push(&wave.net);
            }
        }
        curves.sort_by_key(|c| (nets.iter().position(|n| **n == c.net), c.kind));
        let bands = nets.iter().filter_map(|net| {
            let of = |kind| waves().find(|w| w.net == **net && w.kind == kind).map(points);
            Some(Band {
                net: (*net).clone(),
                low: of(WaveKind::SamplesLow)?,
                high: of(WaveKind::SamplesHigh)?,
            })
        });
        let limits = run.assertions.iter().enumerate().flat_map(|(assertion, a)| {
            let own = a.marks.iter().filter(|m| m.run == course);
            own.map(move |m| Limit {
                assertion,
                net: m.net.clone(),
                outcome: a.outcome,
                from: m.from_ps as f64 / 1e12,
                until: m.until_ps as f64 / 1e12,
                low: m.low_uv.map(|v| v as f64 / 1e6),
                high: m.high_uv.map(|v| v as f64 / 1e6),
                corners: m.corners,
            })
        });
        Plot {
            title,
            bands: bands.collect(),
            curves,
            limits: limits.collect(),
            stop: waves().map(|w| w.stop_ps).max().unwrap_or(0) as f64 / 1e12,
            picked: None,
        }
    }

    /// The voltages that the axis covers: those of all curves and limits, with some room.
    pub fn volts(&self) -> (f64, f64) {
        let bands = self.bands.iter().flat_map(|b| b.low.iter().chain(&b.high));
        let curves = self.curves.iter().flat_map(|c| &c.points);
        let curves = curves.chain(bands).map(|p| p.1);
        let limits = self.limits.iter().flat_map(|l| [l.low, l.high]).flatten();
        let all = curves.chain(limits);
        let (low, high) = all.fold((f64::MAX, f64::MIN), |(low, high), v| (low.min(v), high.max(v)));
        if low > high {
            return (0.0, 1.0);
        }
        let room = match high - low {
            range if range > 1e-9 => range * 0.06,
            _ => (low.abs() * 0.1).max(1e-3),
        };
        (low - room, high + room)
    }

    /// What a reader without eyes on the curves gets.
    pub fn said(&self) -> SharedString {
        let curves = self.curves.iter().map(|c| {
            let (low, high) = range(&c.points);
            let (low, high) = (amount(low, "V"), amount(high, "V"));
            let end = amount(c.points.last().map_or(0.0, |p| p.1), "V");
            t!(
                "waves-said",
                net = label(&c.net, c.kind),
                low = low,
                high = high,
                end = end
            )
            .to_string()
        });
        let bands = self.bands.iter().map(|b| {
            let net = label(&b.net, WaveKind::SamplesLow);
            let (low, high) = b.at(self.stop).unwrap_or_default();
            t!(
                "waves-said-band",
                net = net,
                low = amount(low, "V"),
                high = amount(high, "V")
            )
            .to_string()
        });
        let curves: Vec<String> = curves.chain(bands).collect();
        format!("{}. {}", self.title, curves.join(". ")).into()
    }
}

impl Band {
    /// Between which voltages the samples are at a time.
    pub fn at(&self, time: f64) -> Option<(f64, f64)> {
        Some((value_at(&self.low, time)?, value_at(&self.high, time)?))
    }

    pub fn range(&self) -> (f64, f64) {
        (range(&self.low).0, range(&self.high).1)
    }
}

/// The words of a limit on the plot: where it starts, its voltage and `v3 ≤ 3.6 V`.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub outcome: TestOutcome,
    pub from: f64,
    pub volts: f64,
    /// The curve has to stay below it.
    pub is_upper: bool,
    pub text: String,
}

impl Plot {
    /// The limits in words, each once although several assertions have it; of the picked assertion alone if there is
    /// one.
    pub fn named_limits(&self) -> Vec<Named> {
        let mut all: Vec<Named> = Vec::new();
        let own = |l: &&Limit| self.picked.is_none_or(|p| p == l.assertion);
        for limit in self.limits.iter().filter(own) {
            let ends = [(limit.high, true), (limit.low, false)];
            for (volts, is_upper) in ends.into_iter().filter_map(|(v, up)| Some((v?, up))) {
                let sign = if is_upper { "≤" } else { "≥" };
                let text = format!("{} {sign} {}", limit.net, amount(volts, "V"));
                match all
                    .iter_mut()
                    .find(|n| n.text == text && n.outcome == limit.outcome)
                {
                    Some(known) => known.from = known.from.min(limit.from),
                    None => all.push(Named {
                        outcome: limit.outcome,
                        from: limit.from,
                        volts,
                        is_upper,
                        text,
                    }),
                }
            }
        }
        all
    }
}
/// The simulated runs of a test run that have waves, by their numbers.
pub fn courses(run: &TestRun) -> Vec<usize> {
    let mut courses: Vec<usize> = run.waves.iter().map(|w| w.run).collect();
    courses.sort_unstable();
    courses.dedup();
    courses
}

/// A net with a curve or a probe, by the names it goes by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    /// As the test names it.
    pub name: String,
    /// On the sheets, where that is another name.
    pub drawn: Option<String>,
}

impl Net {
    pub fn probed(name: &str) -> Net {
        Net {
            name: name.to_owned(),
            drawn: None,
        }
    }

    pub fn is(&self, name: &str) -> bool {
        self.name == name || self.drawn.as_deref() == Some(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        [&self.name].into_iter().chain(&self.drawn)
    }
}
/// The nets with a curve or a probe, in the order of their colors: one keeps its color in every run and in the
/// schematic.
pub fn nets(report: Option<&TestReport>, probes: &[String]) -> Vec<Net> {
    let runs = report.iter().flat_map(|r| &r.tests).flat_map(|t| &t.runs);
    let waves = runs.flat_map(|r| &r.waves).map(|w| Net {
        name: w.net.clone(),
        drawn: w.drawn.clone(),
    });
    let mut nets: Vec<Net> = Vec::new();
    for net in waves {
        if !nets.contains(&net) {
            nets.push(net);
        }
    }
    for probe in probes {
        if !nets.iter().any(|n| n.is(probe)) {
            nets.push(Net::probed(probe));
        }
    }
    nets
}

/// The run to look at first, as places of test and run: the first with curves that did not pass, else the first with
/// curves.
pub fn first(report: &TestReport) -> (usize, usize) {
    let tests = report.tests.iter().enumerate();
    let runs = tests.flat_map(|(t, test)| test.runs.iter().enumerate().map(move |(r, run)| ((t, r), run)));
    let drawn: Vec<_> = runs.filter(|(_, run)| !run.waves.is_empty()).collect();
    let bad = drawn.iter().find(|(_, run)| run.outcome != TestOutcome::Passed);
    bad.or(drawn.first()).map_or((0, 0), |(at, _)| *at)
}

/// The run of the test that `test` and the number `run` (from 1) name.
pub fn named(report: &TestReport, test: Option<&str>, run: Option<usize>) -> Option<(usize, usize)> {
    let first = first(report);
    let at = match test {
        Some(name) => {
            let exact = report.tests.iter().position(|t| t.name == name);
            exact.or_else(|| report.tests.iter().position(|t| t.name.contains(name)))?
        }
        None => first.0,
    };
    let run = match run {
        Some(run) => run.checked_sub(1)?,
        None if at == first.0 => first.1,
        None => 0,
    };
    (run < report.tests.get(at)?.runs.len()).then_some((at, run))
}

/// `Startup(rise: 500µs)`.
pub fn title(report: &TestReport, (test, run): (usize, usize)) -> String {
    let Some(test) = report.tests.get(test) else {
        return String::new();
    };
    match test.runs.get(run).map(|r| arguments(r, run)) {
        Some(arguments) if test.runs.len() > 1 => format!("{} ({arguments})", test.name),
        _ => test.name.clone(),
    }
}

/// What tells a run from the others of its test: its arguments, else its number.
pub fn arguments(run: &TestRun, index: usize) -> String {
    if run.arguments.is_empty() {
        return (index + 1).to_string();
    }
    let all = run
        .arguments
        .iter()
        .map(|(name, value)| format!("{name}: {value}"));
    all.collect::<Vec<_>>().join(", ")
}

pub fn severity(outcome: TestOutcome) -> Severity {
    match outcome {
        TestOutcome::Passed => Severity::Success,
        TestOutcome::Undecided => Severity::Warning,
        TestOutcome::NotRun | TestOutcome::Failed => Severity::Error,
    }
}

pub fn word(outcome: TestOutcome) -> SharedString {
    match outcome {
        TestOutcome::Passed => t!("tests-word-passed"),
        TestOutcome::Undecided => t!("tests-word-undecided"),
        TestOutcome::NotRun => t!("tests-word-not-run"),
        TestOutcome::Failed => t!("tests-word-failed"),
    }
}

pub fn range(points: &[(f64, f64)]) -> (f64, f64) {
    let volts = points.iter().map(|p| p.1);
    let (low, high) = volts.fold((f64::MAX, f64::MIN), |(low, high), v| (low.min(v), high.max(v)));
    if low > high { (0.0, 0.0) } else { (low, high) }
}

/// The voltage of a curve at a time inside it.
pub fn value_at(points: &[(f64, f64)], time: f64) -> Option<f64> {
    let after = points.partition_point(|p| p.0 < time);
    let b = points.get(after)?;
    if b.0 <= time {
        return Some(b.1);
    }
    let a = points.get(after.checked_sub(1)?)?;
    Some(a.1 + (b.1 - a.1) * (time - a.0) / (b.0 - a.0))
}

/// The points of a curve inside a window, with its ends cut at the edges.
pub fn within(points: &[(f64, f64)], window: Window) -> Vec<(f64, f64)> {
    let edge = |time: f64| value_at(points, time).map(|v| (time, v));
    let inner = points.iter().filter(|p| p.0 > window.from && p.0 < window.until);
    let ends = (edge(window.from), edge(window.until));
    ends.0.into_iter().chain(inner.copied()).chain(ends.1).collect()
}

/// The part of the simulated time that is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub from: f64,
    pub until: f64,
}

impl Window {
    pub fn whole(stop: f64) -> Window {
        Window {
            from: 0.0,
            until: stop.max(1e-12),
        }
    }

    pub fn span(self) -> f64 {
        self.until - self.from
    }

    /// Where a time is, 0 at the left edge and 1 at the right one.
    pub fn share(self, time: f64) -> f64 {
        (time - self.from) / self.span()
    }

    pub fn time(self, share: f64) -> f64 {
        self.from + share * self.span()
    }

    /// `factor` times as much time, with `around` where it is now.
    pub fn zoomed(self, factor: f64, around: f64, stop: f64) -> Window {
        let stop = Window::whole(stop).until;
        let span = (self.span() * factor).clamp(stop * CLOSEST, stop);
        let from = around - self.share(around) * span;
        Window {
            from,
            until: from + span,
        }
        .inside(stop)
    }

    pub fn moved(self, by: f64, stop: f64) -> Window {
        Window {
            from: self.from + by,
            until: self.until + by,
        }
        .inside(Window::whole(stop).until)
    }

    fn inside(self, stop: f64) -> Window {
        let span = self.span().min(stop);
        let from = self.from.clamp(0.0, stop - span);
        Window {
            from,
            until: from + span,
        }
    }
}

/// Round values between `low` and `high`, at most `count` steps apart, all with one prefix.
pub fn ticks(low: f64, high: f64, count: usize, unit: &str) -> Vec<(f64, SharedString)> {
    let span = high - low;
    if span <= 0.0 || !span.is_finite() || count == 0 {
        return Vec::new();
    }
    let raw = span / count as f64;
    let power = raw.log10().floor() as i32;
    let size = 10f64.powi(power);
    let step = [1.0, 2.0, 5.0, 10.0].map(|n| n * size);
    let step = step.into_iter().find(|s| *s >= raw * (1.0 - 1e-9)).unwrap_or(raw);
    let (factor, prefix) = prefix(low.abs().max(high.abs()));
    let shown = step / factor;
    let places = (-(shown.log10() + 1e-9).floor()).clamp(0.0, 9.0) as usize;
    let first = (low / step - 1e-9).ceil() as i64;
    let last = (high / step + 1e-9).floor() as i64;
    let all = (first..=last).map(|i| {
        let value = i as f64 * step;
        // Without this a rounded zero is `-0`.
        let number = if i == 0 { 0.0 } else { value / factor };
        (value, format!("{number:.places$} {prefix}{unit}").into())
    });
    all.collect()
}

fn prefix(value: f64) -> (f64, &'static str) {
    // Just below a step of the prefixes the rounded number is on it.
    match value.abs() * (1.0 + 1e-9) {
        v if v >= 1.0 => (1.0, ""),
        v if v >= 1e-3 => (1e-3, "m"),
        v if v >= 1e-6 => (1e-6, "µ"),
        v if v >= 1e-9 => (1e-9, "n"),
        _ => (1e-12, "p"),
    }
}

/// A value with four digits that count: `3.301 V`, `512.5 µs`.
pub fn amount(value: f64, unit: &str) -> SharedString {
    // The solver leaves a grounded net at some attovolts.
    if value.abs() < 1e-12 {
        return format!("0 {unit}").into();
    }
    let (factor, prefix) = prefix(value);
    let number = value / factor;
    let places = match number.abs() {
        v if v >= 1000.0 => 0,
        v if v >= 100.0 => 1,
        v if v >= 10.0 => 2,
        _ => 3,
    };
    let text = format!("{number:.places$}");
    let text = match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.'),
        false => &text,
    };
    format!("{text} {prefix}{unit}").into()
}

#[cfg(test)]
mod tests {
    use zap_protocol::testing::{AssertionInfo, MarkInfo, TestInfo, WaveInfo};

    use super::*;

    fn wave(run: usize, net: &str) -> WaveInfo {
        WaveInfo {
            kind: WaveKind::Nominal,
            run,
            net: net.to_owned(),
            drawn: (net == "v3").then(|| "rail.vcc".to_owned()),
            stop_ps: 6_000_000_000,
            times_ps: vec![0, 2_000_000_000, 6_000_000_000],
            microvolts: vec![0, 3_300_000, 3_300_000],
        }
    }

    fn run(outcome: TestOutcome, waves: Vec<WaveInfo>) -> TestRun {
        TestRun {
            arguments: vec![("rise".to_owned(), "2ms".to_owned())],
            outcome,
            assertions: vec![AssertionInfo {
                text: "r.v(v3).max <= 3.6V".to_owned(),
                location: None,
                outcome,
                measured: Vec::new(),
                causes: Vec::new(),
                marks: vec![MarkInfo {
                    run: 0,
                    net: "v3".to_owned(),
                    from_ps: 0,
                    until_ps: 6_000_000_000,
                    low_uv: None,
                    high_uv: Some(3_600_000),
                    corners: true,
                }],
            }],
            notes: Vec::new(),
            waves,
            unseen: Vec::new(),
            samples: 0,
            simulations: 1,
        }
    }

    fn report(runs: Vec<TestRun>) -> TestReport {
        TestReport {
            tests: vec![TestInfo {
                name: "Startup".to_owned(),
                subject: "Main".to_owned(),
                location: None,
                outcome: TestOutcome::Passed,
                runs,
            }],
            ..TestReport::default()
        }
    }

    #[test]
    fn a_plot_has_the_curves_of_one_simulation_and_the_limits_on_them() {
        let run = run(TestOutcome::Passed, vec![wave(0, "v3"), wave(1, "vin")]);
        assert_eq!(courses(&run), [0, 1]);
        let plot = Plot::new("Startup".to_owned(), &run, 0);
        assert_eq!(plot.curves.len(), 1);
        assert_eq!(plot.curves[0].points[1], (2e-3, 3.3));
        assert_eq!((plot.limits[0].high, plot.limits[0].until), (Some(3.6), 6e-3));
        let (low, high) = plot.volts();
        assert!(
            low < 0.0 && high > 3.6 && high < 4.0,
            "the limit is in sight: {low} {high}"
        );
        assert_eq!(Plot::new(String::new(), &run, 1).limits, []);
        let mut twice = plot.clone();
        twice.limits.push(Limit {
            from: 3e-3,
            assertion: 1,
            ..plot.limits[0].clone()
        });
        let named = twice.named_limits();
        assert_eq!(
            (named.len(), &*named[0].text, named[0].from),
            (1, "v3 ≤ 3.6 V", 0.0)
        );
        twice.picked = Some(1);
        assert_eq!(twice.named_limits()[0].from, 3e-3);
    }

    #[test]
    fn the_worst_corner_is_beside_the_nominal_curve_and_the_samples_are_a_band() {
        let of = |net, kind, volts| WaveInfo {
            kind,
            microvolts: vec![0, volts, volts],
            ..wave(0, net)
        };
        let waves = vec![
            of("v3", WaveKind::Highest, 3_500_000),
            of("v3", WaveKind::Nominal, 3_300_000),
            of("vin", WaveKind::Nominal, 5_000_000),
            of("v3", WaveKind::SamplesLow, 3_200_000),
            of("v3", WaveKind::SamplesHigh, 3_400_000),
        ];
        let plot = Plot::new(String::new(), &run(TestOutcome::Passed, waves), 0);
        let curves: Vec<_> = plot.curves.iter().map(|c| (&*c.net, c.kind)).collect();
        let nominal = WaveKind::Nominal;
        assert_eq!(
            curves,
            [("v3", nominal), ("v3", WaveKind::Highest), ("vin", nominal)]
        );
        assert_eq!(plot.bands.len(), 1);
        assert_eq!(plot.bands[0].at(4e-3), Some((3.2, 3.4)));
        assert_eq!(plot.bands[0].range(), (0.0, 3.4));
    }

    #[test]
    fn the_run_that_fails_is_shown_first_and_any_by_its_name() {
        let good = || run(TestOutcome::Passed, vec![wave(0, "v3")]);
        let bad = run(TestOutcome::Failed, vec![wave(0, "v3")]);
        let report = report(vec![good(), bad]);
        assert_eq!(first(&report), (0, 1));
        assert_eq!(named(&report, Some("Start"), Some(1)), Some((0, 0)));
        assert_eq!(named(&report, None, None), Some((0, 1)));
        assert_eq!(named(&report, None, Some(3)), None);
        assert_eq!(named(&report, None, Some(0)), None);
        assert_eq!(named(&report, Some("Other"), None), None);
        assert_eq!(title(&report, (0, 1)), "Startup (rise: 2ms)");
    }

    #[test]
    fn a_net_keeps_its_color_when_another_is_probed() {
        let report = report(vec![run(
            TestOutcome::Passed,
            vec![wave(0, "v3"), wave(0, "vin")],
        )]);
        // The sheet has another name for `v3` than the test.
        let probes = ["vin", "rail.vcc", "vbus"].map(str::to_owned);
        let names = |report| -> Vec<String> {
            let nets = nets(report, &probes);
            nets.into_iter().map(|n| n.name).collect()
        };
        assert_eq!(names(Some(&report)), ["v3", "vin", "vbus"]);
        assert_eq!(names(None), probes);
        assert_ne!(color(0, Appearance::Light), color(1, Appearance::Light));
    }

    #[test]
    fn values_lie_on_the_lines_between_the_points() {
        let points = [(0.0, 0.0), (2.0, 4.0), (6.0, 4.0)];
        assert_eq!(value_at(&points, 1.0), Some(2.0));
        assert_eq!(value_at(&points, 0.0), Some(0.0));
        assert_eq!(value_at(&points, 6.0), Some(4.0));
        assert_eq!(value_at(&points, 7.0), None);
        let window = Window {
            from: 1.0,
            until: 3.0,
        };
        assert_eq!(within(&points, window), [(1.0, 2.0), (2.0, 4.0), (3.0, 4.0)]);
    }

    #[test]
    fn the_window_stays_inside_the_run() {
        let whole = Window::whole(6.0);
        let near = whole.zoomed(0.5, 4.0, 6.0);
        assert_eq!((near.from, near.until), (2.0, 5.0));
        assert_eq!(near.share(4.0), whole.share(4.0));
        assert_eq!(near.zoomed(100.0, 4.0, 6.0), whole);
        assert_eq!(
            near.moved(9.0, 6.0),
            Window {
                from: 3.0,
                until: 6.0
            }
        );
        assert_eq!(near.moved(-9.0, 6.0).from, 0.0);
        let closest = whole.zoomed(0.0, 3.0, 6.0);
        assert!(closest.span() > 0.0 && closest.from < 3.0 && closest.until > 3.0);
    }

    #[test]
    fn the_axes_have_round_numbers_with_one_prefix() {
        let said = |low, high, unit| -> Vec<String> {
            let ticks = ticks(low, high, 6, unit);
            ticks.into_iter().map(|(_, text)| text.to_string()).collect()
        };
        assert_eq!(
            said(0.0, 6e-3, "s"),
            ["0 ms", "1 ms", "2 ms", "3 ms", "4 ms", "5 ms", "6 ms"]
        );
        assert_eq!(said(-0.2, 3.8, "V"), ["0 V", "1 V", "2 V", "3 V"]);
        assert_eq!(said(3e-3, 3.002e-3, "s")[1], "3.0005 ms");
        assert_eq!(said(1.0, 1.0, "V"), Vec::<String>::new());
    }

    #[test]
    fn amounts_have_four_digits_and_a_prefix() {
        assert_eq!(amount(3.3009, "V"), "3.301 V");
        assert_eq!(amount(3.0, "V"), "3 V");
        assert_eq!(amount(512.5e-6, "s"), "512.5 µs");
        assert_eq!(amount(-0.25, "V"), "-250 mV");
        assert_eq!(amount(0.001, "s"), "1 ms");
        assert_eq!(amount(1e-15, "V"), "0 V");
    }
}
