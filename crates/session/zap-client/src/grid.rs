//! The grid, the snap step and the guide lines of the 2D views (docs 19, "Canvas quality"). Three sources,
//! the nearer one first: what this person chose in the window, `zap.toml` `[editor.grid]` (it comes with the
//! session's description), and what is built in. Everything a tool puts down goes through [`Client::snap`].

use std::collections::BTreeMap;

use zap_base::grid::{GridChoice, GridStyle, LengthUnit, SHEET_RASTER, ViewGrids, snap};
use zap_base::num::{Nm, Point2};
use zap_protocol::ViewKey;

use crate::{Canvas, Client};

/// How near (in pixels) the pointer catches a guide line.
pub const GUIDE_REACH: i64 = 8;

/// The settings that apply to a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSettings {
    pub step: Nm,
    pub snap: Nm,
    pub style: GridStyle,
    pub visible: bool,
    pub unit: LengthUnit,
}

impl GridSettings {
    /// Without any choice: a sheet snaps to 1.27 mm on a 2.54 mm grid, the board to 0.1 mm on a 0.1 mm grid.
    pub fn built_in(canvas: Canvas) -> GridSettings {
        let (step, snap) = match canvas {
            Canvas::Schematic => (Nm(2_540_000), SHEET_RASTER),
            Canvas::Board | Canvas::File => (Nm(100_000), Nm(100_000)),
        };
        GridSettings {
            step,
            snap,
            style: GridStyle::Dots,
            visible: true,
            unit: LengthUnit::Mm,
        }
    }
}

/// Which coordinate a guide line holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GuideAxis {
    /// A vertical line at an x.
    X,
    /// A horizontal line at a y.
    Y,
}

/// A line to align to: geometry of the view, never of the design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guide {
    pub axis: GuideAxis,
    pub at: Nm,
    /// Kept with the window's arrangement; the others end with the window.
    pub pinned: bool,
}

/// The grid settings and guides of all views.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grids {
    /// `zap.toml` `[editor.grid]`.
    pub project: ViewGrids,
    /// What was chosen in this window.
    pub own: ViewGrids,
    pub guides: BTreeMap<ViewKey, Vec<Guide>>,
}

impl Grids {
    pub fn settings(&self, canvas: Canvas) -> GridSettings {
        let choice = match canvas {
            Canvas::Schematic => self.own.schematic.over(self.project.schematic),
            Canvas::Board | Canvas::File => self.own.board.over(self.project.board),
        };
        let built_in = GridSettings::built_in(canvas);
        let positive = |step: Option<Nm>, other: Nm| step.filter(|s| s.0 > 0).unwrap_or(other);
        let mut settings = GridSettings {
            step: positive(choice.step, built_in.step),
            snap: positive(choice.snap, built_in.snap),
            style: choice.style.unwrap_or(built_in.style),
            visible: choice.visible.unwrap_or(built_in.visible),
            unit: choice.unit.unwrap_or(built_in.unit),
        };
        if canvas == Canvas::Schematic {
            // The sheet's layout rounds stated positions to its raster; a finer snap would show a place the
            // symbol does not get.
            settings.snap = snap(settings.snap, SHEET_RASTER).max(SHEET_RASTER);
        }
        settings
    }

    /// What was chosen in this window for `canvas`.
    pub fn own_mut(&mut self, canvas: Canvas) -> &mut GridChoice {
        match canvas {
            Canvas::Schematic => &mut self.own.schematic,
            Canvas::Board | Canvas::File => &mut self.own.board,
        }
    }

    pub fn guides(&self, view: &ViewKey) -> &[Guide] {
        self.guides.get(view).map_or(&[], Vec::as_slice)
    }

    /// The guide of `view` nearest to `at` within `reach`, by its place in [`Grids::guides`].
    pub fn guide_at(&self, view: &ViewKey, at: Point2, reach: Nm) -> Option<usize> {
        self.guides(view)
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let value = match g.axis {
                    GuideAxis::X => at.x,
                    GuideAxis::Y => at.y,
                };
                (value.0.abs_diff(g.at.0), i)
            })
            .filter(|(d, _)| *d <= reach.0.unsigned_abs())
            .min()
            .map(|(_, i)| i)
    }

    /// `p` as a tool puts it down: on a guide within `reach`, else on the nearest snap step, each axis for
    /// itself.
    pub fn snap(&self, view: &ViewKey, p: Point2, reach: Nm) -> Point2 {
        let step = self.settings(Canvas::from(view)).snap;
        let on = |axis: GuideAxis, value: Nm| {
            self.guides(view)
                .iter()
                .filter(|g| g.axis == axis)
                .map(|g| (value.0.abs_diff(g.at.0), g.at))
                .filter(|(d, _)| *d <= reach.0.unsigned_abs())
                .min()
                .map_or_else(|| snap(value, step), |(_, at)| at)
        };
        Point2 {
            x: on(GuideAxis::X, p.x),
            y: on(GuideAxis::Y, p.y),
        }
    }
}

impl<C> Client<C> {
    /// `p` on the guides and the snap step of `view`.
    pub fn snap(&self, view: &ViewKey, p: Point2) -> Point2 {
        let reach = self
            .view
            .seen(view)
            .map_or(Nm::ZERO, |c| Nm(c.nm_per_pixel.0.saturating_mul(GUIDE_REACH)));
        self.view.grids.snap(view, p, reach)
    }
}

#[cfg(test)]
mod tests;
