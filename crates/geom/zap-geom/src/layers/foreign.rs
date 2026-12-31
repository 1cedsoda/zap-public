//! Foreign names of the standard roles: KiCad layer names and Gerber X2 `.FileFunction` values
//! (`docs/07-layout.typ`, "Out to other formats"). Copper names depend on the layer's position in the
//! stackup and are computed; everything else is the table [`TABLE`].

use crate::layers::{BoardRole, LayerKind, Side, SideKind, Stackup, Target};

#[cfg(test)]
mod tests;

/// The names of one bound layer in other formats; `None` where the format has no such layer (KiCad has no
/// drill or assembly layer, a custom role has no standard mapping).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ForeignName {
    pub kicad: Option<String>,
    /// The value of `%TF.FileFunction,<value>*%`.
    pub gerber: Option<String>,
}

/// Which standard role a row of [`TABLE`] is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TableRole {
    Side(SideKind, Side),
    Board(BoardRole),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TableRow {
    pub role: TableRole,
    pub kicad: Option<&'static str>,
    /// `{n}` stands for the number of copper layers (drill spans run from layer 1 to layer n).
    pub gerber: Option<&'static str>,
}

const fn side(
    kind: SideKind,
    side: Side,
    kicad: Option<&'static str>,
    gerber: Option<&'static str>,
) -> TableRow {
    TableRow {
        role: TableRole::Side(kind, side),
        kicad,
        gerber,
    }
}

const fn board(role: BoardRole, kicad: Option<&'static str>, gerber: Option<&'static str>) -> TableRow {
    TableRow {
        role: TableRole::Board(role),
        kicad,
        gerber,
    }
}

/// Non-copper standard roles. Gerber X2 has no file function for courtyards, dimensions or notes; they use
/// `Other,<text>`/`OtherDrawing,<text>`, whose description field is mandatory. KiCad has
/// no assembly, drill, route or v-score layer (assembly drawings come from `F.Fab`, drills from the pads,
/// v-scores are a fab convention on a user layer).
pub const TABLE: &[TableRow] = &[
    side(SideKind::Mask, Side::Top, Some("F.Mask"), Some("Soldermask,Top")),
    side(
        SideKind::Mask,
        Side::Bottom,
        Some("B.Mask"),
        Some("Soldermask,Bot"),
    ),
    side(SideKind::Paste, Side::Top, Some("F.Paste"), Some("Paste,Top")),
    side(SideKind::Paste, Side::Bottom, Some("B.Paste"), Some("Paste,Bot")),
    side(SideKind::Silk, Side::Top, Some("F.SilkS"), Some("Legend,Top")),
    side(SideKind::Silk, Side::Bottom, Some("B.SilkS"), Some("Legend,Bot")),
    side(
        SideKind::Courtyard,
        Side::Top,
        Some("F.CrtYd"),
        Some("Other,CourtyardTop"),
    ),
    side(
        SideKind::Courtyard,
        Side::Bottom,
        Some("B.CrtYd"),
        Some("Other,CourtyardBot"),
    ),
    side(
        SideKind::Fab,
        Side::Top,
        Some("F.Fab"),
        Some("FabricationDrawing"),
    ),
    side(
        SideKind::Fab,
        Side::Bottom,
        Some("B.Fab"),
        Some("FabricationDrawing"),
    ),
    side(SideKind::Assembly, Side::Top, None, Some("AssemblyDrawing,Top")),
    side(
        SideKind::Assembly,
        Side::Bottom,
        None,
        Some("AssemblyDrawing,Bot"),
    ),
    side(SideKind::Glue, Side::Top, Some("F.Adhes"), Some("Glue,Top")),
    side(SideKind::Glue, Side::Bottom, Some("B.Adhes"), Some("Glue,Bot")),
    board(BoardRole::Outline, Some("Edge.Cuts"), Some("Profile,NP")),
    board(BoardRole::DrillPlated, None, Some("Plated,1,{n},PTH,Drill")),
    board(BoardRole::DrillUnplated, None, Some("NonPlated,1,{n},NPTH,Drill")),
    board(BoardRole::Route, None, Some("NonPlated,1,{n},NPTH,Rout")),
    board(BoardRole::VScore, None, Some("Vcut")),
    board(
        BoardRole::Dimension,
        Some("Dwgs.User"),
        Some("OtherDrawing,Dimension"),
    ),
    board(BoardRole::Notes, Some("Cmts.User"), Some("OtherDrawing,Notes")),
];

/// The row of [`TABLE`] for a role.
pub fn table_row(role: TableRole) -> Option<&'static TableRow> {
    TABLE.iter().find(|row| row.role == role)
}

/// The foreign names of a bound target in `stackup`.
pub fn foreign_name(stackup: &Stackup, target: &Target) -> ForeignName {
    let copper_count = stackup.copper_count();
    let from_row = |role: TableRole| {
        table_row(role).map_or_else(ForeignName::default, |row| ForeignName {
            kicad: row.kicad.map(str::to_owned),
            gerber: row.gerber.map(|g| g.replace("{n}", &copper_count.to_string())),
        })
    };
    match target {
        Target::Physical(index) => {
            let Some(layer) = stackup.layer(*index) else {
                return ForeignName::default();
            };
            let kind = match layer.kind {
                LayerKind::Copper => return copper_name(stackup, *index),
                LayerKind::Dielectric => return ForeignName::default(),
                LayerKind::Mask => SideKind::Mask,
                LayerKind::Silk => SideKind::Silk,
                LayerKind::Paste => SideKind::Paste,
            };
            match stackup.side_of(*index) {
                Some(side) => from_row(TableRole::Side(kind, side)),
                None => ForeignName::default(),
            }
        }
        Target::Drawing(kind, side) => from_row(TableRole::Side(*kind, *side)),
        Target::Board(role) => from_row(TableRole::Board(*role)),
        Target::Custom(_) => ForeignName::default(),
    }
}

/// `F.Cu`, `In1.Cu` .. `B.Cu` and `Copper,L<p>,Top|Inr|Bot[,Plane|Signal|Mixed]`, `p` counted from the top.
fn copper_name(stackup: &Stackup, index: usize) -> ForeignName {
    let Some(position) = stackup.copper_position(index) else {
        return ForeignName::default();
    };
    let count = stackup.copper_count();
    let (kicad, place) = if position == 0 {
        ("F.Cu".to_owned(), "Top")
    } else if position + 1 == count {
        ("B.Cu".to_owned(), "Bot")
    } else {
        (format!("In{position}.Cu"), "Inr")
    };
    let mut gerber = format!("Copper,L{},{place}", position + 1);
    if let Some(copper_use) = stackup.layer(index).and_then(|l| l.copper_use) {
        gerber.push(',');
        gerber.push_str(copper_use.name());
    }
    ForeignName {
        kicad: Some(kicad),
        gerber: Some(gerber),
    }
}
