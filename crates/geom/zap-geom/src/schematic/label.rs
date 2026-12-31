//! How much room a net label, a rail symbol or a tag takes at a pin.

use zap_model::schematic::LabelKind;

use crate::schematic::{Metrics, Xy, round_up, text_width};

/// Where a label's text starts along its direction, and how far the drawing reaches, both from the pin.
/// `upright`: a rail name at a vertical pin is written horizontally, beyond its symbol.
pub fn label_extent(kind: LabelKind, name: &str, upright: bool, m: Metrics) -> (i64, i64) {
    let g = m.g;
    let tw = if upright {
        m.text()
    } else {
        text_width(name, m.text())
    };
    match kind {
        LabelKind::Net => (
            g / 2,
            round_up(g / 2 + text_width(name, m.text()) + m.tenths(5), g),
        ),
        LabelKind::Input | LabelKind::Output | LabelKind::Bidirectional => (
            g / 2,
            round_up(g / 2 + text_width(name, m.text()) + m.tenths(10), g),
        ),
        LabelKind::NoConnect => (0, 0),
        LabelKind::Supply => (m.tenths(14), round_up(m.tenths(14) + tw, g)),
        LabelKind::Ground => (m.tenths(20), round_up(m.tenths(20) + tw, g)),
    }
}

/// How far a label at a pin reaches beyond the pin's connection point.
pub fn label_reach(kind: LabelKind, name: &str, upright: bool, m: Metrics) -> i64 {
    label_extent(kind, name, upright, m).1
}

/// The box the name of a rail symbol at `at` covers when it is written upright beyond the symbol at a
/// vertical pin leaving along `d`; `None` for other labels.
pub fn upright_name_box(at: Xy, d: Xy, kind: LabelKind, name: &str, m: Metrics) -> Option<(Xy, Xy)> {
    if !matches!(kind, LabelKind::Supply | LabelKind::Ground) || d.0 != 0 {
        return None;
    }
    let (text_u, _) = label_extent(kind, name, true, m);
    let half = text_width(name, m.text()) / 2;
    let near = at.1 + d.1 * text_u;
    let far = near + d.1 * m.text();
    Some(((at.0 - half, near.min(far)), (at.0 + half, near.max(far))))
}

/// Half the height of label shapes, flags and tags, the standard for graphic elements at a pin: 0.95 of
/// a square including their outline, so neighbours one square apart never touch.
pub fn half_cell(m: Metrics) -> i64 {
    // 0.95 squares tall on the outside: the outline's stroke counts, so neighbours keep a 0.05 gap.
    m.g * 475 / 1000 - m.label_line() / 2
}
