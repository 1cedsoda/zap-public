/// The value range of a slider or number input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    /// Increment of arrow keys and of snapping; `0` for continuous.
    pub step: f64,
}

impl Range {
    pub fn new(min: f64, max: f64, step: f64) -> Range {
        let (min, max) = if min <= max { (min, max) } else { (max, min) };
        Range {
            min,
            max,
            step: step.abs(),
        }
    }

    /// `value` clamped to the range and rounded to the nearest step from `min`.
    pub fn snap(&self, value: f64) -> f64 {
        if value.is_nan() {
            return self.min;
        }
        let clamped = value.clamp(self.min, self.max);
        if self.step <= 0.0 {
            return clamped;
        }
        let steps = ((clamped - self.min) / self.step).round();
        (self.min + steps * self.step).clamp(self.min, self.max)
    }

    /// Where `value` lies, 0 at `min` to 1 at `max`.
    pub fn fraction(&self, value: f64) -> f64 {
        let width = self.max - self.min;
        if width <= 0.0 {
            0.0
        } else {
            ((value - self.min) / width).clamp(0.0, 1.0)
        }
    }

    /// The snapped value at `fraction` of the way from `min` to `max`.
    pub fn at(&self, fraction: f64) -> f64 {
        self.snap(self.min + fraction.clamp(0.0, 1.0) * (self.max - self.min))
    }

    /// `value` moved by `steps` steps (a tenth of the range when continuous), snapped.
    pub fn step_by(&self, value: f64, steps: f64) -> f64 {
        let step = if self.step > 0.0 {
            self.step
        } else {
            (self.max - self.min) / 10.0
        };
        self.snap(value + steps * step)
    }
}

/// Reads a plain number typed into a number input (`1_000`, `-2.5`, `1e3`); `None` if it is not one.
pub fn parse_number(text: &str) -> Option<f64> {
    let cleaned: String = text.trim().chars().filter(|&c| c != '_').collect();
    if cleaned.is_empty() {
        return None;
    }
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Prints a number without float noise: at most `decimals` decimals, trailing zeros removed.
pub fn format_number(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    };
    if text == "-0" { "0".to_owned() } else { text }
}
