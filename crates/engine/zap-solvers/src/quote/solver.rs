//! Quotes on the solver contract ([`crate::solver`]): one item per number of boards and line, solved only when somebody
//! asks.

use std::collections::BTreeMap;

use zap_geom::board::fingerprint::Fingerprint;

use super::{QuoteData, QuoteLine, QuoteRequest, lines};
use crate::solver::{Bounds, Budget, Conflict, Objective, Pin, Pins, RunClass, Solved, Solver, SolverId};

/// Every stage of a context for every number of boards, in order.
#[derive(Clone, Copy, Debug)]
pub struct QuoteInput<'a> {
    pub requests: &'a [QuoteRequest],
    pub data: QuoteData<'a>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct QuoteSolver;

impl QuoteInput<'_> {
    fn items(&self) -> BTreeMap<String, Pin<QuoteLine>> {
        let mut at: BTreeMap<u64, u32> = BTreeMap::new();
        let mut out = BTreeMap::new();
        for request in self.requests {
            let next = at.entry(request.quantity).or_default();
            for mut line in lines(request, &self.data) {
                line.at = *next;
                *next += 1;
                let name = format!("{}/{}/{}", line.boards, line.stage, line.item);
                // Two purchases of one part from two offers.
                let name = match out.contains_key(&name) {
                    true => format!("{name} ({})", line.at),
                    false => name,
                };
                let mut pin = Pin::solved("", line.clone());
                pin.unsolved = line.missing;
                out.insert(name, pin);
            }
        }
        out
    }
}

impl Solver for QuoteSolver {
    const ID: SolverId = SolverId {
        name: "quote",
        version: 1,
    };
    const CLASS: RunClass = RunClass::Explicit;
    type Input<'a> = QuoteInput<'a>;
    type Item = QuoteLine;

    fn inputs(&self, input: &QuoteInput<'_>) -> Fingerprint {
        let mut read = Fingerprint::new();
        read.debug(&input.requests).debug(&input.data);
        read
    }

    /// A quote follows from its input alone: there is nothing to keep of an earlier one but the items the bounds leave out.
    fn solve(
        &self,
        input: &QuoteInput<'_>,
        previous: Option<&Pins<QuoteLine>>,
        _: &Objective,
        bounds: &Bounds,
        _: Budget,
    ) -> Solved<QuoteLine> {
        let mut result = Pins {
            items: input.items(),
            ..Pins::default()
        };
        if let Some(previous) = previous {
            result.items.retain(|name, _| bounds.allows(name));
            let kept = previous.items.iter().filter(|(name, _)| !bounds.allows(name));
            result
                .items
                .extend(kept.map(|(name, pin)| (name.clone(), pin.clone())));
        }
        for list in input.data.lists {
            result
                .from
                .insert(format!("prices {}", list.provider), list.read.clone());
        }
        Solved {
            result,
            derivation: Vec::new(),
        }
    }

    fn verify(&self, input: &QuoteInput<'_>, result: &Pins<QuoteLine>) -> Vec<Conflict> {
        let now = input.items();
        let names = now
            .keys()
            .chain(result.items.keys().filter(|n| !now.contains_key(*n)));
        let differs = names.filter(|name| {
            let (a, b) = (now.get(*name), result.items.get(*name));
            a.and_then(|p| p.result.as_ref()) != b.and_then(|p| p.result.as_ref())
        });
        differs
            .map(|name| Conflict {
                item: name.clone(),
                why: "the price lists and offers give another line".to_owned(),
            })
            .collect()
    }
}
