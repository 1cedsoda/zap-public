//! Parts lists as pure functions (`docs/parts/17-model-v2.typ`, "The surface"): [`parse`] reads pasted text and
//! exports, [`match_line`] finds the part of a line, [`price`] prices a build. What is known about parts,
//! offers and CAD models comes in through [`Catalogue`], [`Offers`] and [`CadModels`], so the CLI, MCP and
//! the web app call the same code.

mod matching;
mod parse;
mod price;

pub use matching::{Candidate, Catalogue, Doubt, Match, match_line};
pub use parse::{BomLine, Parsed, Source, Warning, decode, parse};
pub use price::{
    Buy, Cad, CadKind, CadModels, CadState, Offers, Options, OrderCost, OrderRule, PricedLine, PricedList,
    Shortage, Split, Status, price,
};

#[cfg(test)]
mod tests;
