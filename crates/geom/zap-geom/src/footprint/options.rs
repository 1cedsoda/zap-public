//! What a project and its manufacturer decide for every land pattern.

use zap_base::num::Nm;

use crate::footprint::geom::um;

/// The land pattern density of IPC-7351B.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Density {
    /// Level A: largest lands, for hand soldering and wave.
    Most,
    /// Level B: the default for reflow.
    #[default]
    Nominal,
    /// Level C: smallest lands, for dense boards.
    Least,
}

/// The preferences every land pattern follows. A part can state a density of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Options {
    pub density: Density,
    /// Solder mask opening beyond the copper, per side.
    pub mask: Nm,
    /// Solder paste beyond the copper, per side (negative reduces).
    pub paste: Nm,
    pub silk_width: Nm,
    /// Copper to silkscreen.
    pub silk_clearance: Nm,
    pub fab_width: Nm,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            density: Density::Nominal,
            mask: um(50),
            paste: Nm::ZERO,
            silk_width: um(120),
            silk_clearance: um(200),
            fab_width: um(100),
        }
    }
}
