/// Spacing scale in logical pixels. Components use these steps only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spacing {
    pub xxs: u16,
    pub xs: u16,
    pub sm: u16,
    pub md: u16,
    pub lg: u16,
    pub xl: u16,
    pub xxl: u16,
}

impl Spacing {
    pub const fn standard() -> Spacing {
        Spacing {
            xxs: 2,
            xs: 4,
            sm: 6,
            md: 8,
            lg: 12,
            xl: 16,
            xxl: 24,
        }
    }
}

/// Corner radii in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Radii {
    pub sm: u16,
    pub md: u16,
    pub lg: u16,
    /// Pills and round handles.
    pub full: u16,
}

impl Radii {
    pub const fn standard() -> Radii {
        Radii {
            sm: 3,
            md: 5,
            lg: 8,
            full: 999,
        }
    }
}

/// One step of the type scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextStyle {
    /// Font size in logical pixels.
    pub size: u16,
    /// Line height in logical pixels.
    pub line_height: u16,
    /// CSS-style weight (400 regular, 600 semibold).
    pub weight: u16,
}

/// The type scale: a dense UI scale, body text at 13 px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypeScale {
    pub caption: TextStyle,
    pub small: TextStyle,
    pub body: TextStyle,
    pub label: TextStyle,
    pub title: TextStyle,
    pub heading: TextStyle,
    /// Monospaced text (keybindings, values, code).
    pub mono: TextStyle,
    pub sans_family: &'static str,
    pub mono_family: &'static str,
}

impl TypeScale {
    pub const fn standard() -> TypeScale {
        TypeScale {
            caption: TextStyle {
                size: 11,
                line_height: 14,
                weight: 400,
            },
            small: TextStyle {
                size: 12,
                line_height: 16,
                weight: 400,
            },
            body: TextStyle {
                size: 13,
                line_height: 18,
                weight: 400,
            },
            label: TextStyle {
                size: 13,
                line_height: 18,
                weight: 600,
            },
            title: TextStyle {
                size: 15,
                line_height: 20,
                weight: 600,
            },
            heading: TextStyle {
                size: 20,
                line_height: 26,
                weight: 600,
            },
            mono: TextStyle {
                size: 12,
                line_height: 16,
                weight: 400,
            },
            // Untranslated: names of fonts.
            sans_family: "IBM Plex Sans",
            mono_family: "IBM Plex Mono",
        }
    }
}

/// How tightly controls are packed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Density {
    /// Panels of an editor: 24 px controls, 22 px rows.
    #[default]
    Compact,
    /// Dialogs and touch: 32 px controls, 28 px rows.
    Comfortable,
}

/// Sizes that depend on the density, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metrics {
    /// Height of buttons, inputs, selects.
    pub control_height: u16,
    /// Horizontal padding inside a control.
    pub control_padding: u16,
    /// Height of a list, tree or table row.
    pub row_height: u16,
    /// Indentation per tree level.
    pub indent: u16,
    /// Icon size inside controls.
    pub icon: u16,
    /// Height of tab strips, toolbars.
    pub bar_height: u16,
    /// Height of the status bar.
    pub status_height: u16,
    /// Hit width of a split separator (the visible line is 1 px).
    pub separator_hit: u16,
    /// Width of the focus ring.
    pub focus_ring: u16,
    /// Width of an overlay scrollbar thumb.
    pub scrollbar: u16,
}

impl Metrics {
    pub const fn of(density: Density) -> Metrics {
        match density {
            Density::Compact => Metrics {
                control_height: 24,
                control_padding: 8,
                row_height: 22,
                indent: 14,
                icon: 14,
                bar_height: 30,
                status_height: 22,
                separator_hit: 6,
                focus_ring: 2,
                scrollbar: 6,
            },
            Density::Comfortable => Metrics {
                control_height: 32,
                control_padding: 12,
                row_height: 28,
                indent: 18,
                icon: 16,
                bar_height: 36,
                status_height: 26,
                separator_hit: 8,
                focus_ring: 2,
                scrollbar: 8,
            },
        }
    }
}
