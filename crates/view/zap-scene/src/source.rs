//! What made a drawn item. An item carries a [`SourceId`], a hash of what made it that knows no position in
//! the text, so an edit that only moves lines leaves every item, and with it the tessellation and the
//! deltas of a scene, as they are. Whoever has the program turns the [`Source`] into statements.

use zap_base::num::hash::Fnv1a64;
use zap_geom::board::copper::LaidBy;
use zap_model::Path;

use std::fmt::Write as _;

use crate::PickId;

/// Hashes the text that is written to it: thousands of ids are made for a scene, without a string for each.
pub(crate) struct Hashed(pub Fnv1a64);

impl std::fmt::Write for Hashed {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.write(text.as_bytes());
        Ok(())
    }
}

/// Names a [`Source`] within a scene, the same after every rebuild.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SourceId(pub u64);

/// What made an item.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// An instance, or a unit of one (`u2.a`).
    Instance(Path),
    /// A pin or pad of a part, or a pin of a block.
    Pin(Path),
    /// A port of the component whose sheet is drawn.
    Port(Path),
    /// A bus, by the interface port it is called by.
    Bus(Path),
    /// A net by its derived name.
    Net(String),
    /// The connection of one pin to its net: a label or rail symbol at the pin.
    Joint { pin: Path, net: String },
    /// The mark of a pin that is left open on purpose.
    Open(Path),
    /// The board: its outline and slab.
    Board,
    /// A `track`, by its path.
    Track(Path),
    /// A zone, by its index in the elaborated layout.
    Zone(usize),
    /// A shape the source draws (`marking`, `copper`), by its index in the elaborated layout.
    Artwork(usize),
    /// Teardrops, or the vias of a fence or a stitching, by the index of their statement in the elaborated layout.
    Generated(usize),
    /// A dimension, by its index among the stated ones.
    Dimension(usize),
    /// The area of a room, by its index in the elaborated layout.
    Room(usize),
    /// Copper the router laid for a net.
    Router(String),
    /// Copper that takes a pin of a net to its pour on another layer.
    FanOut(String),
    /// Copper of a net that no statement laid.
    Copper(String),
    /// An affinity, by its index in the elaborated affinities.
    Affinity(usize),
    /// A design rule finding, by its index among those drawn.
    Finding(usize),
}

impl Source {
    /// What laid `by`, copper of `net`.
    pub fn copper(by: &LaidBy, net: Option<&str>) -> Source {
        match by {
            LaidBy::Hand => Source::Copper(net.unwrap_or_default().to_owned()),
            LaidBy::Track { path, .. } => Source::Track(path.clone()),
            LaidBy::Zone(index) => Source::Zone(*index),
            LaidBy::Artwork(index) => Source::Artwork(*index),
            LaidBy::Generated(index) => Source::Generated(*index),
            LaidBy::Router { net, .. } => Source::Router(net.clone()),
            LaidBy::FanOut { net, .. } => Source::FanOut(net.clone()),
        }
    }

    pub fn id(&self) -> SourceId {
        let mut hash = Hashed(Fnv1a64::new());
        let _ = match self {
            Source::Instance(path) => write!(hash, "instance:{path}"),
            Source::Pin(path) => write!(hash, "pin:{path}"),
            Source::Port(path) => write!(hash, "port:{path}"),
            Source::Bus(path) => write!(hash, "bus:{path}"),
            Source::Net(name) => write!(hash, "net:{name}"),
            Source::Joint { pin, net } => write!(hash, "joint:{pin}:{net}"),
            Source::Open(path) => write!(hash, "open:{path}"),
            Source::Board => hash.write_str("board:"),
            Source::Track(path) => write!(hash, "track:{path}"),
            Source::Zone(index) => write!(hash, "zone:{index}"),
            Source::Artwork(index) => write!(hash, "artwork:{index}"),
            Source::Generated(index) => write!(hash, "generated:{index}"),
            Source::Dimension(index) => write!(hash, "dimension:{index}"),
            Source::Room(index) => write!(hash, "room:{index}"),
            Source::Router(net) => write!(hash, "router:{net}"),
            Source::FanOut(net) => write!(hash, "fan_out:{net}"),
            Source::Copper(net) => write!(hash, "copper:{net}"),
            Source::Affinity(index) => write!(hash, "affinity:{index}"),
            Source::Finding(index) => write!(hash, "finding:{index}"),
        };
        SourceId(hash.0.finish())
    }
}

/// The picks of a sheet hash the same words, so an item whose pick says what made it needs no table.
impl From<PickId> for SourceId {
    fn from(pick: PickId) -> SourceId {
        SourceId(pick.0)
    }
}
