//! A production panel as plain data (spec section 12.11): what `std::panel::PanelPlan` says, for whoever solves it and
//! whoever draws it.

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm, Point2};

/// How a fab takes a panel somebody else drew (`std::fab::PanelRules`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PanelRules {
    pub name: String,
    pub rail: Nm,
    pub fiducial_to_edge: Nm,
    pub tooling: Nm,
    pub side: Nm,
    pub gap: Nm,
    pub tab: Nm,
    pub tab_spacing: Nm,
    pub bites: i64,
    pub bite_drill: Nm,
    pub bite_gap: Nm,
    pub bite_into: Nm,
    pub score_min_side: Nm,
    pub score_max_side: Nm,
    pub score_min_thickness: Nm,
    pub score_spacing: Nm,
    pub max_scores: i64,
    /// The V-scores go into a file of their own, not into that of the outline.
    pub scores_apart: bool,
}

/// What everybody who assembles the panel takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PanelLimits {
    pub min_side: Nm,
    /// The shorter and the longer side; `None` where nobody states one.
    pub max: Option<(Nm, Nm)>,
    pub part_to_break: Nm,
    pub copper_to_break: Nm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelBoard {
    /// Which of the designs.
    pub of: usize,
    pub at: Point2,
    pub turn: Angle,
}

/// One end of a bridge: a row of holes along `turn`, on the line `from` `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelTab {
    pub at: Point2,
    pub turn: Angle,
    pub from: Point2,
    pub to: Point2,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelPlan {
    pub width: Nm,
    pub height: Nm,
    /// By column and row.
    pub boards: BTreeMap<(i64, i64), PanelBoard>,
    /// The panel without what is routed out of it, as closed contours: one inside another is a hole.
    pub outline: Vec<Vec<Point2>>,
    pub tabs: Vec<PanelTab>,
    pub scores: Vec<(Point2, Point2)>,
    pub fiducials: Vec<Point2>,
    pub tooling: Vec<Point2>,
}
