//! The direct current through the copper of a build, for tables and drawings: what `check` modules of std ask of it
//! (`std::layout::signal`), net by net.

use std::sync::Arc;

use zap_geom::board::current::{Currents, NetDrop};
use zap_lang::facts::Statements;
use zap_model::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopperCurrents {
    /// How much warmer than its surroundings the design lets copper get, in millikelvin.
    pub rise_mk: i64,
    /// In the order of the nets of the design.
    pub nets: Vec<NetCurrent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetCurrent {
    pub net: String,
    /// The most that it carries, in microamperes; `None` where nobody says.
    pub total_ua: Option<i64>,
    /// It takes back what the supplies give.
    pub is_return: bool,
    pub sources: Vec<Path>,
    /// The pins that leave the current unknown.
    pub unstated: Vec<Path>,
    /// `None` where the current is not known.
    pub drop: Option<Arc<NetDrop>>,
}

impl CopperCurrents {
    pub(crate) fn of(statements: &Statements, board: &dyn Currents) -> CopperCurrents {
        let nets = statements.rails().iter().map(|rail| NetCurrent {
            net: rail.flow.net.clone(),
            total_ua: rail.total_ua,
            is_return: rail.is_return,
            sources: rail.flow.sources.clone(),
            unstated: rail.unstated.iter().map(|(_, path)| path.clone()).collect(),
            drop: (!rail.flow.cases.is_empty()).then(|| board.flow(&rail.flow)),
        });
        CopperCurrents {
            rise_mk: statements.copper_rise(),
            nets: nets.collect(),
        }
    }
}
