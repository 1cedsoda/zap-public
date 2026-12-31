//! Whether what a context makes can be ordered, as [`crate::Query::Ready`] answers it.

use serde::{Deserialize, Serialize};
use zap_base::diag::Report;

use crate::command::CommandId;
use crate::order::Solvable;

/// Why something keeps the board from being ordered, or is worth a look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ReadyCause {
    /// An error of the program or of a rule.
    Error,
    /// The design was made by code the project does not trust.
    Code,
    /// The context names no fab, so no design rule was checked.
    Target,
    /// Pads of a net that no copper joins.
    Open,
    /// Connections that wait for the router.
    Unrouted,
    /// A result in the lock was made for something else.
    Pins,
    /// A part that nobody makes as it is asked for.
    NoPart,
    /// A part without an order number in a stage that needs one.
    Number,
    /// A chosen substitute without ratings.
    Ratings,
    /// A part of which nobody says what its supply pins bear.
    Unknown,
    /// Limits of the fab that nobody compared with a source.
    Limits,
    /// A waiver past its date.
    Waiver,
    /// Nothing that keeps the board from being made.
    Look,
}

/// One thing between the design and the order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReadyReason {
    pub cause: ReadyCause,
    /// The part, net or place it is about.
    pub what: String,
    /// Why it blocks, or why to look.
    pub why: String,
    /// What to do about it.
    pub todo: String,
    /// What is wrong, and where.
    pub finding: Report,
    /// What an editor can run about it, the best first; empty where a person has to decide what.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<ReadyFix>,
}

/// A command of the registry ([`crate::CommandId`]) that settles a [`ReadyReason`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReadyFix {
    /// Its id (`design.solve`).
    pub command: String,
    #[serde(default, skip_serializing_if = "crate::registry::Args::is_empty")]
    pub args: crate::registry::Args,
}

impl ReadyFix {
    pub fn new(command: CommandId, args: &[(&str, &str)]) -> ReadyFix {
        let args = args
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).into()));
        ReadyFix {
            command: command.id().to_owned(),
            args: args.collect(),
        }
    }

    /// What helps against the finding with this code about `path`; nothing for one that a person has to think about.
    pub fn of(code: &str, path: Option<&str>) -> Vec<ReadyFix> {
        let path = path.filter(|p| !p.is_empty());
        let mut out: Vec<ReadyFix> = ReadyFix::first(code, path).into_iter().collect();
        if let ("fab.not_assembled", Some(path)) = (code, path) {
            let mut by_hand = ReadyFix::new(CommandId::SetOrder, &[]);
            by_hand
                .args
                .insert("by_hand".to_owned(), vec![path.to_owned()].into());
            out.push(by_hand);
        }
        out
    }

    fn first(code: &str, path: Option<&str>) -> Option<ReadyFix> {
        let solve = |of: Solvable| ReadyFix::new(CommandId::Solve, &[("of", of.name())]);
        Some(match code {
            "fab.no_target" | "fab.no_stage" => ReadyFix::new(CommandId::SetOrder, &[]),
            "pin.missing" | "pin.stale" | "pin.diverged" => solve(Solvable::Board),
            "route.unrouted" => ReadyFix::new(CommandId::RouteNetAuto, &[]),
            "fab.not_assembled" => solve(Solvable::Parts),
            "supply.missing" => ReadyFix::new(CommandId::FetchOffers, &[]),
            "footprint.unspecified" | "fab.no_part" => {
                ReadyFix::new(CommandId::ChoosePart, &[("path", path?)])
            }
            _ if code.starts_with("lock.") && code != "lock.unrated" => solve(Solvable::Parts),
            _ => return None,
        })
    }
}
/// The verdict about the context in force.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReadyReport {
    /// Nothing blocks, and everything was checked.
    pub ready: bool,
    /// Empty for the unnamed context.
    pub context: String,
    /// The rules of the board are still running: what they find is missing here.
    pub checking: bool,
    /// What keeps the context from being ordered.
    pub blocks: Vec<ReadyReason>,
    /// What does not, and a person should have seen before the order.
    pub looks: Vec<ReadyReason>,
}
