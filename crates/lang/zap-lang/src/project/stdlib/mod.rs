//! The standard library compiled in, so every front end (command line, language server, browser) has it
//! without a checkout of the repository.

#[cfg(test)]
mod tests;

/// Every file below `spec/std` as (file name, text), in name order. The specification and the
/// compiler share this one tree, since its signatures are normative.
pub const EMBEDDED: &[(&str, &str)] = &[
    (
        "active.zap",
        include_str!("../../../../../../spec/std/active.zap"),
    ),
    ("build.zap", include_str!("../../../../../../spec/std/build.zap")),
    (
        "cabinet.zap",
        include_str!("../../../../../../spec/std/cabinet.zap"),
    ),
    ("check.zap", include_str!("../../../../../../spec/std/check.zap")),
    (
        "conductor.zap",
        include_str!("../../../../../../spec/std/conductor.zap"),
    ),
    (
        "connector.zap",
        include_str!("../../../../../../spec/std/connector.zap"),
    ),
    (
        "design.zap",
        include_str!("../../../../../../spec/std/design.zap"),
    ),
    ("doc.zap", include_str!("../../../../../../spec/std/doc.zap")),
    (
        "electrical.zap",
        include_str!("../../../../../../spec/std/electrical.zap"),
    ),
    (
        "electrical/erc.zap",
        include_str!("../../../../../../spec/std/electrical/erc.zap"),
    ),
    ("fab.zap", include_str!("../../../../../../spec/std/fab.zap")),
    (
        "fixture.pcb.zap",
        include_str!("../../../../../../spec/std/fixture.pcb.zap"),
    ),
    (
        "fixture.zap",
        include_str!("../../../../../../spec/std/fixture.zap"),
    ),
    (
        "geometry.zap",
        include_str!("../../../../../../spec/std/geometry.zap"),
    ),
    ("i18n.zap", include_str!("../../../../../../spec/std/i18n.zap")),
    ("iface.zap", include_str!("../../../../../../spec/std/iface.zap")),
    (
        "insulation.zap",
        include_str!("../../../../../../spec/std/insulation.zap"),
    ),
    ("kinds.zap", include_str!("../../../../../../spec/std/kinds.zap")),
    (
        "layers.zap",
        include_str!("../../../../../../spec/std/layers.zap"),
    ),
    (
        "layout.zap",
        include_str!("../../../../../../spec/std/layout.zap"),
    ),
    (
        "layout/assembly.zap",
        include_str!("../../../../../../spec/std/layout/assembly.zap"),
    ),
    (
        "layout/bodies.zap",
        include_str!("../../../../../../spec/std/layout/bodies.zap"),
    ),
    (
        "layout/drc.zap",
        include_str!("../../../../../../spec/std/layout/drc.zap"),
    ),
    (
        "layout/signal.zap",
        include_str!("../../../../../../spec/std/layout/signal.zap"),
    ),
    (
        "layout/spacing.zap",
        include_str!("../../../../../../spec/std/layout/spacing.zap"),
    ),
    (
        "layout/stack.zap",
        include_str!("../../../../../../spec/std/layout/stack.zap"),
    ),
    ("mech.zap", include_str!("../../../../../../spec/std/mech.zap")),
    ("model.zap", include_str!("../../../../../../spec/std/model.zap")),
    (
        "package.zap",
        include_str!("../../../../../../spec/std/package.zap"),
    ),
    (
        "package/capacitor.zap",
        include_str!("../../../../../../spec/std/package/capacitor.zap"),
    ),
    (
        "package/chip.zap",
        include_str!("../../../../../../spec/std/package/chip.zap"),
    ),
    (
        "package/crystal.zap",
        include_str!("../../../../../../spec/std/package/crystal.zap"),
    ),
    (
        "package/diode.zap",
        include_str!("../../../../../../spec/std/package/diode.zap"),
    ),
    (
        "package/drawing.zap",
        include_str!("../../../../../../spec/std/package/drawing.zap"),
    ),
    (
        "package/general.zap",
        include_str!("../../../../../../spec/std/package/general.zap"),
    ),
    (
        "package/gullwing.zap",
        include_str!("../../../../../../spec/std/package/gullwing.zap"),
    ),
    (
        "package/header.zap",
        include_str!("../../../../../../spec/std/package/header.zap"),
    ),
    (
        "package/hole.zap",
        include_str!("../../../../../../spec/std/package/hole.zap"),
    ),
    (
        "package/inductor.zap",
        include_str!("../../../../../../spec/std/package/inductor.zap"),
    ),
    (
        "package/ipc.zap",
        include_str!("../../../../../../spec/std/package/ipc.zap"),
    ),
    (
        "package/nolead.zap",
        include_str!("../../../../../../spec/std/package/nolead.zap"),
    ),
    (
        "package/pattern.zap",
        include_str!("../../../../../../spec/std/package/pattern.zap"),
    ),
    (
        "package/placeholder.zap",
        include_str!("../../../../../../spec/std/package/placeholder.zap"),
    ),
    (
        "package/power.zap",
        include_str!("../../../../../../spec/std/package/power.zap"),
    ),
    (
        "package/terminal.zap",
        include_str!("../../../../../../spec/std/package/terminal.zap"),
    ),
    (
        "package/usbc.zap",
        include_str!("../../../../../../spec/std/package/usbc.zap"),
    ),
    (
        "panel.pcb.zap",
        include_str!("../../../../../../spec/std/panel.pcb.zap"),
    ),
    ("panel.zap", include_str!("../../../../../../spec/std/panel.zap")),
    ("parts.zap", include_str!("../../../../../../spec/std/parts.zap")),
    (
        "passive.zap",
        include_str!("../../../../../../spec/std/passive.zap"),
    ),
    (
        "production.zap",
        include_str!("../../../../../../spec/std/production.zap"),
    ),
    (
        "relations.zap",
        include_str!("../../../../../../spec/std/relations.zap"),
    ),
    (
        "schematic.zap",
        include_str!("../../../../../../spec/std/schematic.zap"),
    ),
    ("si.zap", include_str!("../../../../../../spec/std/si.zap")),
    (
        "supply.zap",
        include_str!("../../../../../../spec/std/supply.zap"),
    ),
    (
        "symbol.zap",
        include_str!("../../../../../../spec/std/symbol.zap"),
    ),
    (
        "symbol/active.zap",
        include_str!("../../../../../../spec/std/symbol/active.zap"),
    ),
    (
        "symbol/drawing.zap",
        include_str!("../../../../../../spec/std/symbol/drawing.zap"),
    ),
    (
        "symbol/lines.zap",
        include_str!("../../../../../../spec/std/symbol/lines.zap"),
    ),
    (
        "symbol/passive.zap",
        include_str!("../../../../../../spec/std/symbol/passive.zap"),
    ),
    (
        "symbol/rail.zap",
        include_str!("../../../../../../spec/std/symbol/rail.zap"),
    ),
    ("test.zap", include_str!("../../../../../../spec/std/test.zap")),
    (
        "thermal.zap",
        include_str!("../../../../../../spec/std/thermal.zap"),
    ),
    (
        "translations.zap",
        include_str!("../../../../../../spec/std/translations.zap"),
    ),
    ("units.zap", include_str!("../../../../../../spec/std/units.zap")),
    (
        "wiring.zap",
        include_str!("../../../../../../spec/std/wiring.zap"),
    ),
];

/// The files of [`EMBEDDED`] as owned (file name, text) pairs.
pub fn embedded() -> Vec<(String, String)> {
    EMBEDDED
        .iter()
        .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
        .collect()
}
