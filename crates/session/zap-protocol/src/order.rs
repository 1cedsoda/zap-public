//! What an order takes besides the design: a fab and who assembles ([`FABS`], [`OrderInfo`]), and results that are pinned
//! for it ([`crate::Request::Solve`]).

use serde::{Deserialize, Serialize};

use crate::op::Operation;

/// A fab profile of `std::fab`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fab {
    /// The name it has there.
    pub profile: &'static str,
    /// Who makes it, as people call them.
    pub by: &'static str,
    pub layers: u8,
    /// What is special about it.
    pub kind: &'static str,
    /// Its maker as a source writes it.
    pub maker: &'static str,
    /// Whether std knows a service of the maker that puts the parts on.
    pub assembles: bool,
}

/// The profiles of `std::fab`, the usual ones first.
pub const FABS: [Fab; 6] = [
    Fab {
        profile: "JlcpcbStandard2L",
        by: "JLCPCB",
        layers: 2,
        kind: "",
        maker: "Jlcpcb",
        assembles: true,
    },
    Fab {
        profile: "JlcpcbStandard4L",
        by: "JLCPCB",
        layers: 4,
        kind: "",
        maker: "Jlcpcb",
        assembles: true,
    },
    Fab {
        profile: "PcbwayStandard",
        by: "PCBWay",
        layers: 2,
        kind: "",
        maker: "Pcbway",
        assembles: true,
    },
    Fab {
        profile: "OshparkStandard",
        by: "OSH Park",
        layers: 2,
        kind: "",
        maker: "Custom(name: \"OSH Park\")",
        assembles: false,
    },
    Fab {
        profile: "JlcpcbHdi",
        by: "JLCPCB",
        layers: 6,
        kind: "HDI",
        maker: "Jlcpcb",
        assembles: true,
    },
    Fab {
        profile: "MulticbRigidFlex",
        by: "Multi Circuit Boards",
        layers: 6,
        kind: "rigid-flex",
        maker: "Custom(name: \"Multi Circuit Boards\")",
        assembles: false,
    },
];

impl Fab {
    /// The profile `name`.
    pub fn find(name: &str) -> Option<&'static Fab> {
        FABS.iter().find(|fab| fab.profile == name)
    }
}

/// The names of [`FABS`].
pub const FAB_NAMES: [&str; FABS.len()] = {
    let mut names = [""; FABS.len()];
    let mut i = 0;
    while i < FABS.len() {
        names[i] = FABS[i].profile;
        i += 1;
    }
    names
};

/// What the context in force says of an order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OrderInfo {
    /// The name of the fab profile; `None` where the context names none.
    #[serde(default)]
    pub fab: Option<String>,
    /// The numbers of boards.
    #[serde(default)]
    pub quantity: Vec<u64>,
    /// Somebody puts the parts on.
    #[serde(default)]
    pub assembled: bool,
    /// The parts that somebody solders in house while the fab puts on the others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_hand: Vec<String>,
    /// It has stages.
    #[serde(default)]
    pub staged: bool,
    /// Its stages are not one that makes the boards, one that puts the parts on and one by hand: only who wrote them can
    /// change them.
    #[serde(default)]
    pub own_stages: bool,
}

/// Why an order cannot be stated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoOrder {
    /// Nobody makes the board.
    NoFab,
    /// std knows no assembly of this fab.
    NotAssembled,
    /// [`OrderInfo::own_stages`].
    OwnStages,
}

impl OrderInfo {
    /// The operation that makes this order `to`; `None` where it says so already.
    pub fn becomes(&self, to: &OrderInfo) -> Result<Option<Operation>, NoOrder> {
        let maker = |of: &OrderInfo| of.fab.as_deref().and_then(Fab::find).map(|f| f.maker);
        let mut fields: Vec<(String, Option<String>)> = Vec::new();
        let mut imports = Vec::new();
        let Some(profile) = &to.fab else {
            return Err(NoOrder::NoFab);
        };
        if self.fab != to.fab {
            fields.push(("target".to_owned(), Some(profile.clone())));
            imports.push(format!("std::fab::{profile}"));
        }
        if self.quantity != to.quantity {
            let numbers: Vec<String> = to.quantity.iter().map(u64::to_string).collect();
            let value = Some(numbers.join(" | ")).filter(|text| !text.is_empty());
            fields.push(("quantity".to_owned(), value));
        }
        let staged = |of: &OrderInfo| (of.assembled, maker(of), of.by_hand.clone());
        if !self.staged || staged(self) != staged(to) {
            if self.own_stages {
                return Err(NoOrder::OwnStages);
            }
            let fab = Fab::find(profile).ok_or(NoOrder::NoFab)?;
            if to.assembled && !fab.assembles {
                return Err(NoOrder::NotAssembled);
            }
            let maker = fab.maker;
            let by_hand = to.by_hand.join(", ");
            let stages = match (to.assembled, by_hand.is_empty()) {
                (true, true) => format!("[fab({maker}), smt({maker})]"),
                (true, false) => format!(
                    "[fab({maker}), smt({maker}, parts: all - [{by_hand}]), hand(InHouse, parts: [{by_hand}])]"
                ),
                (false, _) => format!("[fab({maker})]"),
            };
            fields.push(("stages".to_owned(), Some(stages)));
            imports.push("std::production::*".to_owned());
        }
        Ok((!fields.is_empty()).then_some(Operation::SetContext { fields, imports }))
    }
}
/// What to solve and pin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Solvable {
    /// The places of the parts, the copper, the numbers of the parts and the panel: `zap solve`.
    #[default]
    Board,
    /// The parts that are bought: `zap solve select`.
    Parts,
    /// Where the symbols lie on the sheets: `zap solve arrange`.
    Sheets,
}

impl Solvable {
    pub const NAMES: [&'static str; 3] = ["board", "parts", "sheets"];

    pub fn name(self) -> &'static str {
        match self {
            Solvable::Board => "board",
            Solvable::Parts => "parts",
            Solvable::Sheets => "sheets",
        }
    }

    pub fn parse(name: &str) -> Option<Solvable> {
        [Solvable::Board, Solvable::Parts, Solvable::Sheets]
            .into_iter()
            .find(|of| of.name() == name)
    }
}

/// What solving comes to: shown before it is pinned, and what a reply is about once it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SolveReport {
    /// Empty for the unnamed context.
    pub context: String,
    pub results: Vec<SolvedResult>,
    /// Why nothing can be pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// The files of the lock that change; none where everything is pinned as it is.
    pub files: Vec<String>,
}

/// One solver for one board or sheet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SolvedResult {
    /// `place`, `route`, `designators`, `panel`, `select`, `arrange`.
    pub solver: String,
    /// The module, or the sheet.
    pub subject: String,
    /// How many items it has: parts, connections.
    pub items: u32,
    pub changed: Vec<SolvedChange>,
    /// What stays open, with the reason.
    pub open: Vec<SolvedOpen>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SolvedChange {
    /// `r1`, `r1.b -> u1.vin`.
    pub item: String,
    /// What was pinned; empty for nothing, or where only the item is told.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub before: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub after: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SolvedOpen {
    pub item: String,
    pub why: String,
}
