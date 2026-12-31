//! Design tokens of the ZapDesigner UI.
//!
//! Plain data, no toolkit types: `zap_ui::kit` converts the tokens into GPUI styles, other front ends (exports,
//! the web canvas) can read the same values. A [`Theme`] is built from an [`Appearance`] (light or dark) and
//! a [`Density`]; every colour a component needs has a name here, so a component never picks a raw colour.
//!
//! Pure and deterministic: no I/O, builds for `wasm32-unknown-unknown`.

mod code;
mod color;
mod eda;
mod metrics;
mod palette;

pub use code::CodeColors;
pub use color::{Rgba, contrast_ratio, relative_luminance};
pub use eda::{EdaPalette, LayerColors, SchematicColors};
pub use metrics::{Density, Metrics, Radii, Spacing, TextStyle, TypeScale};
pub use palette::{Colors, SeverityColors, StatusColors};

#[cfg(test)]
mod tests;

/// Light or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Appearance {
    #[default]
    Light,
    Dark,
}

impl Appearance {
    /// The other appearance.
    pub fn toggled(self) -> Appearance {
        match self {
            Appearance::Light => Appearance::Dark,
            Appearance::Dark => Appearance::Light,
        }
    }

    /// `light` or `dark`, for settings files and URL parameters.
    pub fn name(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    /// The appearance named by [`Appearance::name`].
    pub fn from_name(name: &str) -> Option<Appearance> {
        match name {
            "light" => Some(Appearance::Light),
            "dark" => Some(Appearance::Dark),
            _ => None,
        }
    }
}

/// How severe a finding or message is; drives badge, toast and diagnostic colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
    Success,
}

impl Severity {
    pub const ALL: [Severity; 5] = [
        Severity::Error,
        Severity::Warning,
        Severity::Info,
        Severity::Hint,
        Severity::Success,
    ];

    pub fn label(self) -> gpui::SharedString {
        match self {
            Severity::Error => t!("severity-error"),
            Severity::Warning => t!("severity-warning"),
            Severity::Info => t!("severity-info"),
            Severity::Hint => t!("severity-hint"),
            Severity::Success => t!("severity-success"),
        }
    }
}

/// Every token of one look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub appearance: Appearance,
    pub density: Density,
    pub colors: Colors,
    pub spacing: Spacing,
    pub radii: Radii,
    pub text: TypeScale,
    pub metrics: Metrics,
    pub eda: EdaPalette,
}

impl Theme {
    pub fn new(appearance: Appearance, density: Density) -> Theme {
        Theme {
            appearance,
            density,
            colors: Colors::of(appearance),
            spacing: Spacing::standard(),
            radii: Radii::standard(),
            text: TypeScale::standard(),
            metrics: Metrics::of(density),
            eda: EdaPalette::of(appearance),
        }
    }

    /// Light, compact (the editor default: dense panels).
    pub fn light() -> Theme {
        Theme::new(Appearance::Light, Density::Compact)
    }

    /// Dark, compact.
    pub fn dark() -> Theme {
        Theme::new(Appearance::Dark, Density::Compact)
    }

    /// The colours of a severity in this theme.
    pub fn severity(&self, severity: Severity) -> SeverityColors {
        self.colors.status.of(severity)
    }
}

impl Default for Theme {
    fn default() -> Theme {
        Theme::light()
    }
}
