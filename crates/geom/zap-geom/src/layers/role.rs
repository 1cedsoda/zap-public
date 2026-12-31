//! Layer roles: typed names for what a layer is for (`docs/07-layout.typ`, "Layers are bound, not global").

use core::fmt;

use crate::layers::LayerKind;

#[cfg(test)]
mod tests;

/// A physical side of the board, seen from above.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Top,
    Bottom,
}

impl Side {
    pub fn flip(self) -> Side {
        match self {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
        }
    }

    pub fn is_bottom(self) -> bool {
        self == Side::Bottom
    }

    /// The side of a child mounted on `relative` (its own `Top` is the parent's side) inside a parent on
    /// `self`: a block on the bottom flips everything it contains.
    pub fn compose(self, relative: Side) -> Side {
        match relative {
            Side::Top => self,
            Side::Bottom => self.flip(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Side::Top => "top",
            Side::Bottom => "bottom",
        }
    }
}

/// A side relative to the part: the side it is mounted on, or the opposite one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rel {
    Near,
    Far,
}

impl Rel {
    /// The physical side this relative side is for a part mounted on `side`.
    pub fn on(self, side: Side) -> Side {
        match self {
            Rel::Near => side,
            Rel::Far => side.flip(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Rel::Near => "near",
            Rel::Far => "far",
        }
    }
}

/// The per-side roles; each exists as `.near` and `.far`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SideKind {
    Copper,
    Mask,
    Paste,
    Silk,
    Courtyard,
    Fab,
    Assembly,
    Glue,
}

impl SideKind {
    pub const ALL: [SideKind; 8] = [
        SideKind::Copper,
        SideKind::Mask,
        SideKind::Paste,
        SideKind::Silk,
        SideKind::Courtyard,
        SideKind::Fab,
        SideKind::Assembly,
        SideKind::Glue,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SideKind::Copper => "Copper",
            SideKind::Mask => "Mask",
            SideKind::Paste => "Paste",
            SideKind::Silk => "Silk",
            SideKind::Courtyard => "Courtyard",
            SideKind::Fab => "Fab",
            SideKind::Assembly => "Assembly",
            SideKind::Glue => "Glue",
        }
    }

    /// The kind of physical stackup layer this role binds to; `None` for drawing roles (courtyard, fab,
    /// assembly, glue), which exist on every board without being part of the stackup.
    pub fn physical(self) -> Option<LayerKind> {
        match self {
            SideKind::Copper => Some(LayerKind::Copper),
            SideKind::Mask => Some(LayerKind::Mask),
            SideKind::Paste => Some(LayerKind::Paste),
            SideKind::Silk => Some(LayerKind::Silk),
            SideKind::Courtyard | SideKind::Fab | SideKind::Assembly | SideKind::Glue => None,
        }
    }

    pub fn near(self) -> Role {
        Role::side(self, Rel::Near)
    }

    pub fn far(self) -> Role {
        Role::side(self, Rel::Far)
    }
}

/// Roles that belong to the whole board rather than a side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BoardRole {
    Outline,
    DrillPlated,
    DrillUnplated,
    Route,
    VScore,
    Dimension,
    Notes,
}

impl BoardRole {
    pub const ALL: [BoardRole; 7] = [
        BoardRole::Outline,
        BoardRole::DrillPlated,
        BoardRole::DrillUnplated,
        BoardRole::Route,
        BoardRole::VScore,
        BoardRole::Dimension,
        BoardRole::Notes,
    ];

    /// The name as written in source (`Drill.plated`).
    pub fn name(self) -> &'static str {
        match self {
            BoardRole::Outline => "Outline",
            BoardRole::DrillPlated => "Drill.plated",
            BoardRole::DrillUnplated => "Drill.unplated",
            BoardRole::Route => "Route",
            BoardRole::VScore => "VScore",
            BoardRole::Dimension => "Dimension",
            BoardRole::Notes => "Notes",
        }
    }
}

/// A layer role. Construct per-side roles through [`Role::side`] (or [`SideKind::near`]), which keeps one
/// spelling per role: `Copper.near` is [`Role::Near`] and `Copper.far` is [`Role::Far`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// The copper layer on the side the part is mounted on.
    Near,
    /// The copper layer on the opposite side.
    Far,
    /// The `i`-th copper layer counted from `Near` (`Inner(1)` is the one right after it); `1 <= i`.
    Inner(u32),
    /// Every copper layer.
    AllCopper,
    /// A per-side role other than copper; build it with [`Role::side`].
    PerSide(SideKind, Rel),
    Board(BoardRole),
    /// A role declared by a library (`layer role Carbon`), by its declared name.
    Custom(String),
}

impl Role {
    /// The per-side role, normalized (`Copper.near` is `Near`).
    pub fn side(kind: SideKind, rel: Rel) -> Role {
        match (kind, rel) {
            (SideKind::Copper, Rel::Near) => Role::Near,
            (SideKind::Copper, Rel::Far) => Role::Far,
            _ => Role::PerSide(kind, rel),
        }
    }

    /// A custom role by a name the caller has already checked (see [`Role::try_custom`]); a name that is
    /// not an identifier, or that spells a standard role, does not survive printing and parsing.
    pub fn custom(name: impl Into<String>) -> Role {
        Role::Custom(name.into())
    }

    /// A custom role, if `name` can be one: an identifier that is not the name of a standard role (`Near`,
    /// `Outline`, `Inner(2)`, `Copper.near`), so that it prints and parses back as itself. Libraries declare
    /// custom roles (`layer role X`); the declaration reports a `None` here.
    pub fn try_custom(name: &str) -> Option<Role> {
        match Role::parse(name)? {
            Role::Custom(parsed) if parsed == name => Some(Role::Custom(parsed)),
            _ => None,
        }
    }

    /// The standard roles that exist whatever the copper count (no `Inner`), in role order.
    pub fn standard() -> Vec<Role> {
        let mut roles = vec![Role::Near, Role::Far, Role::AllCopper];
        for kind in SideKind::ALL.into_iter().filter(|k| *k != SideKind::Copper) {
            roles.push(Role::PerSide(kind, Rel::Near));
            roles.push(Role::PerSide(kind, Rel::Far));
        }
        roles.extend(BoardRole::ALL.into_iter().map(Role::Board));
        roles
    }

    pub fn is_custom(&self) -> bool {
        matches!(self, Role::Custom(_))
    }

    /// Whether the role is copper (`Near`, `Far`, `Inner`, `AllCopper`).
    pub fn is_copper(&self) -> bool {
        matches!(self, Role::Near | Role::Far | Role::Inner(_) | Role::AllCopper)
    }

    /// Reads the form [`Display`](fmt::Display) prints. Any other identifier is a custom role; text that is
    /// not an identifier (or a malformed `Inner(..)`) is `None`.
    pub fn parse(text: &str) -> Option<Role> {
        match text {
            "Near" => return Some(Role::Near),
            "Far" => return Some(Role::Far),
            "AllCopper" => return Some(Role::AllCopper),
            _ => {}
        }
        if let Some(inner) = text.strip_prefix("Inner(").and_then(|s| s.strip_suffix(')')) {
            if inner.is_empty() || !inner.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            return inner.parse::<u32>().ok().filter(|i| *i >= 1).map(Role::Inner);
        }
        if let Some(board) = BoardRole::ALL.into_iter().find(|b| b.name() == text) {
            return Some(Role::Board(board));
        }
        if let Some((kind, rel)) = text.split_once('.') {
            let kind = SideKind::ALL.into_iter().find(|k| k.name() == kind)?;
            let rel = match rel {
                "near" => Rel::Near,
                "far" => Rel::Far,
                _ => return None,
            };
            return Some(Role::side(kind, rel));
        }
        let mut chars = text.chars();
        let first = chars.next()?;
        if (first.is_alphabetic() || first == '_') && chars.all(|c| c.is_alphanumeric() || c == '_') {
            return Some(Role::Custom(text.to_owned()));
        }
        None
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Role::Near => f.write_str("Near"),
            Role::Far => f.write_str("Far"),
            Role::Inner(i) => write!(f, "Inner({i})"),
            Role::AllCopper => f.write_str("AllCopper"),
            Role::PerSide(kind, rel) => write!(f, "{}.{}", kind.name(), rel.name()),
            Role::Board(board) => f.write_str(board.name()),
            Role::Custom(name) => f.write_str(name),
        }
    }
}
