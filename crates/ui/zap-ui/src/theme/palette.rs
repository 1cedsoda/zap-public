use crate::theme::{Appearance, Rgba, Severity};

/// Foreground, background and border of one severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeverityColors {
    /// Icons, text on the surface, strong borders.
    pub fg: Rgba,
    /// Tinted background of a badge or toast.
    pub bg: Rgba,
    /// Border of a tinted area.
    pub border: Rgba,
}

/// One [`SeverityColors`] per [`Severity`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusColors {
    pub error: SeverityColors,
    pub warning: SeverityColors,
    pub info: SeverityColors,
    pub hint: SeverityColors,
    pub success: SeverityColors,
}

impl StatusColors {
    pub fn of(&self, severity: Severity) -> SeverityColors {
        match severity {
            Severity::Error => self.error,
            Severity::Warning => self.warning,
            Severity::Info => self.info,
            Severity::Hint => self.hint,
            Severity::Success => self.success,
        }
    }
}

/// The named colours of the UI. Text colours meet WCAG AA (4.5:1) on `background`, `surface` and
/// `elevated` (checked by the tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    /// The window behind everything (editor canvas surround, dock gaps).
    pub background: Rgba,
    /// Panels, toolbars, tab strips.
    pub surface: Rgba,
    /// A recessed area inside a surface: inputs, wells, table headers.
    pub sunken: Rgba,
    /// Menus, popovers, dialogs, toasts.
    pub elevated: Rgba,
    /// Hairlines between areas and around controls.
    pub border: Rgba,
    /// Borders of inputs and the hovered separator.
    pub border_strong: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub text_disabled: Rgba,
    /// Text on `accent`.
    pub text_on_accent: Rgba,
    /// Primary buttons, selected tabs' marker, checked controls, slider fill.
    pub accent: Rgba,
    pub accent_hover: Rgba,
    /// Accent text and icons on surfaces (links, active toggle icons).
    pub accent_text: Rgba,
    /// Background of a hovered row or ghost control (translucent).
    pub hover: Rgba,
    /// Background of a pressed control (translucent).
    pub active: Rgba,
    /// Background of the selected row in a focused list.
    pub selection: Rgba,
    /// Background of the selected row when the list has no focus.
    pub selection_inactive: Rgba,
    /// Selected text in inputs (translucent).
    pub text_selection: Rgba,
    /// The keyboard focus ring.
    pub focus_ring: Rgba,
    pub scrollbar_thumb: Rgba,
    pub scrollbar_thumb_hover: Rgba,
    /// Dims the window behind a modal dialog (translucent).
    pub backdrop: Rgba,
    /// Drop shadow of elevated surfaces (translucent).
    pub shadow: Rgba,
    /// Drop target highlight while dragging tabs (translucent).
    pub drop_target: Rgba,
    pub status: StatusColors,
}

impl Colors {
    pub fn of(appearance: Appearance) -> Colors {
        match appearance {
            Appearance::Light => light(),
            Appearance::Dark => dark(),
        }
    }
}

fn light() -> Colors {
    let accent = Rgba::hex(0x2563d9);
    Colors {
        background: Rgba::hex(0xe9ebef),
        surface: Rgba::hex(0xf7f8fa),
        sunken: Rgba::hex(0xffffff),
        elevated: Rgba::hex(0xffffff),
        border: Rgba::hex(0xd8dbe1),
        border_strong: Rgba::hex(0xa9afba),
        text: Rgba::hex(0x1b1f27),
        text_muted: Rgba::hex(0x5a6170),
        text_disabled: Rgba::hex(0x9aa0ab),
        text_on_accent: Rgba::hex(0xffffff),
        accent,
        accent_hover: Rgba::hex(0x1d55c4),
        accent_text: Rgba::hex(0x1d55c4),
        hover: Rgba::hex(0x1b1f27).alpha(0x12),
        active: Rgba::hex(0x1b1f27).alpha(0x22),
        selection: Rgba::hex(0xd3e1fb),
        selection_inactive: Rgba::hex(0xe1e4ea),
        text_selection: accent.alpha(0x4d),
        focus_ring: Rgba::hex(0x3b7bf0),
        scrollbar_thumb: Rgba::hex(0x1b1f27).alpha(0x40),
        scrollbar_thumb_hover: Rgba::hex(0x1b1f27).alpha(0x70),
        backdrop: Rgba::hex(0x0d1017).alpha(0x59),
        shadow: Rgba::hex(0x0d1017).alpha(0x2e),
        drop_target: accent.alpha(0x2e),
        status: StatusColors {
            error: SeverityColors {
                fg: Rgba::hex(0xb42318),
                bg: Rgba::hex(0xfdecea),
                border: Rgba::hex(0xf2b8b2),
            },
            warning: SeverityColors {
                fg: Rgba::hex(0x8a5300),
                bg: Rgba::hex(0xfdf3e1),
                border: Rgba::hex(0xf0cf8e),
            },
            info: SeverityColors {
                fg: Rgba::hex(0x1d55c4),
                bg: Rgba::hex(0xe8f0fd),
                border: Rgba::hex(0xb5cdf6),
            },
            hint: SeverityColors {
                fg: Rgba::hex(0x5a6170),
                bg: Rgba::hex(0xeef0f3),
                border: Rgba::hex(0xd0d4db),
            },
            success: SeverityColors {
                fg: Rgba::hex(0x17713a),
                bg: Rgba::hex(0xe6f4ea),
                border: Rgba::hex(0xa9d8b8),
            },
        },
    }
}

fn dark() -> Colors {
    let accent = Rgba::hex(0x3069d6);
    Colors {
        background: Rgba::hex(0x101217),
        surface: Rgba::hex(0x181b21),
        sunken: Rgba::hex(0x121419),
        elevated: Rgba::hex(0x22262e),
        border: Rgba::hex(0x2c3039),
        border_strong: Rgba::hex(0x4a505c),
        text: Rgba::hex(0xe4e7ec),
        text_muted: Rgba::hex(0x9aa1ad),
        text_disabled: Rgba::hex(0x5c626d),
        text_on_accent: Rgba::hex(0xffffff),
        accent,
        accent_hover: Rgba::hex(0x3d76e0),
        accent_text: Rgba::hex(0x7ea6f2),
        hover: Rgba::hex(0xffffff).alpha(0x10),
        active: Rgba::hex(0xffffff).alpha(0x1e),
        selection: Rgba::hex(0x1f3a66),
        selection_inactive: Rgba::hex(0x2a2e37),
        text_selection: accent.alpha(0x66),
        focus_ring: Rgba::hex(0x5b8fef),
        scrollbar_thumb: Rgba::hex(0xffffff).alpha(0x38),
        scrollbar_thumb_hover: Rgba::hex(0xffffff).alpha(0x66),
        backdrop: Rgba::hex(0x000000).alpha(0x80),
        shadow: Rgba::hex(0x000000).alpha(0x73),
        drop_target: accent.alpha(0x40),
        status: StatusColors {
            error: SeverityColors {
                fg: Rgba::hex(0xf2766b),
                bg: Rgba::hex(0x3a1c1a),
                border: Rgba::hex(0x6e2e29),
            },
            warning: SeverityColors {
                fg: Rgba::hex(0xe8b155),
                bg: Rgba::hex(0x372a14),
                border: Rgba::hex(0x6b5022),
            },
            info: SeverityColors {
                fg: Rgba::hex(0x7ea6f2),
                bg: Rgba::hex(0x1a2840),
                border: Rgba::hex(0x2c4675),
            },
            hint: SeverityColors {
                fg: Rgba::hex(0x9aa1ad),
                bg: Rgba::hex(0x252931),
                border: Rgba::hex(0x3a3f49),
            },
            success: SeverityColors {
                fg: Rgba::hex(0x63c98a),
                bg: Rgba::hex(0x15301f),
                border: Rgba::hex(0x255a39),
            },
        },
    }
}
