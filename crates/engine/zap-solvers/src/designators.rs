//! Designators on the solver contract ([`crate::solver`]): the numbers of the parts of one scope ([`NumberSolver`]), and
//! the marks of the instances of one design in a larger one ([`MarkSolver`]), `A1` or `3`.
//!
//! Both give out numbers that must not change when something else does, and must not come back: a number once given
//! stays with its path, and a new one is higher than every one given before, which the pins keep as `high`.
//! What a policy makes of the numbers (`A1-R1`, `R305`) is computed and not pinned.

use std::collections::{BTreeMap, BTreeSet};

use zap_geom::board::fingerprint::Fingerprint;
use zap_model::refdes;

use crate::solver::{Bounds, Budget, Conflict, Objective, Pin, Pins, RunClass, Solved, Solver, SolverId};

#[cfg(test)]
mod tests;

/// Both solvers write to one directory; their subjects differ.
pub const ID: SolverId = SolverId {
    name: "designators",
    version: 1,
};

/// A part of a scope.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbered {
    pub prefix: String,
    /// The text `designate` fixes.
    pub assigned: Option<String>,
    /// The designator its name spells: `r1`.
    pub named: Option<String>,
}

impl Numbered {
    fn asked(&self) -> String {
        match &self.assigned {
            Some(text) => format!("{} = {text}", self.prefix),
            None => self.prefix.clone(),
        }
    }
}

/// The parts of a scope by their path in it.
#[derive(Clone, Debug, Default)]
pub struct Numbers {
    pub parts: BTreeMap<String, Numbered>,
    /// The parts in the order in which new ones get their numbers. It is no part of the inputs: a number that is given
    /// does not depend on it any more.
    pub order: Vec<String>,
    /// What other contexts pinned for the same subject: a part that is new here and known there takes the same number.
    /// No part of the inputs either, for the same reason.
    pub elsewhere: Vec<Pins<String>>,
    /// Only pinned numbers count (the policy `locked`): a part without one stays without. A result without such a part
    /// is that of any other policy.
    pub locked: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NumberSolver;

fn raise(high: &mut BTreeMap<String, u64>, prefix: &str, n: u64) {
    let at = high.entry(prefix.to_owned()).or_default();
    *at = (*at).max(n);
}

/// Raises the highest number of the prefix `text` has.
fn seen(high: &mut BTreeMap<String, u64>, text: &str) {
    if let Some((prefix, n)) = refdes::split(text) {
        raise(high, prefix, n.into());
    }
}

impl Solver for NumberSolver {
    const ID: SolverId = ID;
    const CLASS: RunClass = RunClass::Live;
    type Input<'a> = Numbers;
    type Item = String;

    fn inputs(&self, input: &Numbers) -> Fingerprint {
        let mut read = Fingerprint::new();
        read.debug(&input.parts);
        read
    }

    fn solve(
        &self,
        input: &Numbers,
        previous: Option<&Pins<String>>,
        _: &Objective,
        bounds: &Bounds,
        _: Budget,
    ) -> Solved<String> {
        let mut result: Pins<String> = Pins::default();
        let mut taken: BTreeSet<String> = input.parts.values().filter_map(|p| p.assigned.clone()).collect();
        // The highest number each prefix had so far.
        let mut high = previous.map(|p| p.high.clone()).unwrap_or_default();
        for (_, text) in previous.iter().flat_map(|p| p.results()) {
            seen(&mut high, text);
        }
        let given = high.clone();

        let mut open: BTreeSet<&String> = BTreeSet::new();
        for (path, part) in &input.parts {
            let before = previous.and_then(|p| p.items.get(path));
            if let Some(pin) = before.filter(|_| !bounds.allows(path)) {
                taken.extend(pin.result.clone());
                result.items.insert(path.clone(), pin.clone());
                continue;
            }
            let asked = part.asked();
            let kept = before
                .filter(|pin| pin.asked == asked || part.assigned.is_none())
                .and_then(|pin| {
                    let text = pin.result.as_ref()?;
                    let fits = pin.asked == asked || refdes::number(text, &part.prefix).is_some();
                    fits.then(|| text.clone())
                })
                .filter(|text| part.assigned.is_some() || taken.insert(text.clone()));
            match part.assigned.clone().or(kept) {
                Some(text) => {
                    result.items.insert(path.clone(), Pin::solved(asked, text));
                }
                None => {
                    open.insert(path);
                }
            }
        }

        // A number of another context is new here only if it is higher than all that were given here: a lower one may
        // have belonged to a part that is gone.
        let is_new = |text: &str, prefix: &str| {
            let n = refdes::number(text, prefix).map(u64::from);
            n.is_some_and(|n| given.get(prefix).is_none_or(|high| n > *high))
        };
        let elsewhere = previous.map_or(&[][..], |_| &input.elsewhere);
        let mut take = |open: &mut BTreeSet<&String>, find: &dyn Fn(&str, &Numbered) -> Option<String>| {
            open.retain(|path| {
                let Some(part) = input.parts.get(*path) else {
                    return false;
                };
                let Some(text) = find(path, part).filter(|t| taken.insert(t.clone())) else {
                    return true;
                };
                let pin = Pin::solved(part.asked(), text);
                result.items.insert((*path).clone(), pin);
                false
            });
        };
        take(&mut open, &|path, part| {
            let texts = elsewhere
                .iter()
                .filter_map(|p| p.items.get(path)?.result.as_ref());
            let mut texts = texts.filter(|text| is_new(text, &part.prefix));
            texts.next().cloned()
        });
        if !input.locked {
            take(&mut open, &|_, part| part.named.clone());
        }

        for (path, text) in result.results() {
            // An assigned number is passed over, but the free ones below it are still given out.
            if input.parts.get(path).is_none_or(|p| p.assigned.is_none()) {
                seen(&mut high, text);
            }
        }
        // No part may get what the name of another one says, even if that one was numbered otherwise.
        for name in input.parts.values().filter_map(|p| p.named.as_ref()) {
            seen(&mut high, name);
        }
        let listed = input.order.iter().chain(input.parts.keys());
        for path in listed {
            let (Some(part), true) = (input.parts.get(path), open.remove(path)) else {
                continue;
            };
            let pin = if input.locked {
                Pin::unsolved(part.asked(), "no number is pinned")
            } else {
                let mut n = high.get(&part.prefix).copied().unwrap_or(0);
                let text = loop {
                    n += 1;
                    let text = format!("{}{n}", part.prefix);
                    if taken.insert(text.clone()) {
                        break text;
                    }
                };
                raise(&mut high, &part.prefix, n);
                Pin::solved(part.asked(), text)
            };
            result.items.insert(path.clone(), pin);
        }
        for text in result.items.values().filter_map(|p| p.result.as_ref()) {
            seen(&mut high, text);
        }
        result.high = high;
        Solved {
            result,
            derivation: Vec::new(),
        }
    }

    fn verify(&self, input: &Numbers, result: &Pins<String>) -> Vec<Conflict> {
        let mut taken: BTreeSet<&str> = BTreeSet::new();
        let mut out = Vec::new();
        for (path, part) in &input.parts {
            let mut say = |why: String| {
                out.push(Conflict {
                    item: path.clone(),
                    why,
                });
            };
            let Some(pin) = result.items.get(path) else {
                say("it has no number".to_owned());
                continue;
            };
            let Some(text) = &pin.result else {
                // Another context may take only what is pinned; this one numbers its parts.
                if !input.locked && pin.unsolved.is_some() {
                    say("it has no number".to_owned());
                }
                continue;
            };
            match &part.assigned {
                // Two parts with one assigned text are the design's mistake, which no other number mends.
                Some(assigned) if assigned == text => {}
                Some(assigned) => say(format!("it is `{assigned}` and not `{text}`")),
                None if !taken.insert(text) => say(format!("`{text}` is taken")),
                None => {}
            }
        }
        out
    }

    fn follow(&self, input: &Numbers, previous: &Pins<String>) -> Pins<String> {
        let mut left = previous.clone();
        left.items.retain(|path, _| input.parts.contains_key(path));
        left
    }
}

/// An instance that is marked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marked {
    pub path: String,
    pub module: String,
}

/// The instances to tell apart, in path order.
#[derive(Clone, Debug, Default)]
pub struct Marks {
    pub of: Vec<Marked>,
    /// Each module has a letter, and its instances are counted from 1; else all of them are counted together.
    pub lettered: bool,
}

/// `A1`: the letter of the module, in the order of its first instance, and the number of the instance.
#[derive(Clone, Copy, Debug, Default)]
pub struct MarkSolver;

/// `A` to `Z`, `AA`, ..
fn letters(mut index: u64) -> String {
    let mut out = Vec::new();
    loop {
        let letter = u8::try_from(index % 26).unwrap_or(0);
        out.push(char::from(b'A' + letter));
        match index / 26 {
            0 => break,
            next => index = next - 1,
        }
    }
    out.iter().rev().collect()
}

/// The letters and the number of a mark.
pub fn parts_of(mark: &str) -> Option<(&str, u64)> {
    let at = mark.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = mark.split_at(at);
    Some((letters, digits.parse().ok()?))
}

impl Solver for MarkSolver {
    const ID: SolverId = ID;
    const CLASS: RunClass = RunClass::Live;
    type Input<'a> = Marks;
    type Item = String;

    fn inputs(&self, input: &Marks) -> Fingerprint {
        let mut read = Fingerprint::new();
        read.debug(&(&input.of, input.lettered));
        read
    }

    fn solve(
        &self,
        input: &Marks,
        previous: Option<&Pins<String>>,
        _: &Objective,
        bounds: &Bounds,
        _: Budget,
    ) -> Solved<String> {
        let mut result: Pins<String> = Pins::default();
        let mut high = previous.map(|p| p.high.clone()).unwrap_or_default();
        let mut taken = BTreeSet::new();
        let mut letter_of: BTreeMap<&str, String> = BTreeMap::new();
        for of in &input.of {
            let Some(pin) = previous.and_then(|p| p.items.get(&of.path)) else {
                continue;
            };
            let Some(mark) = &pin.result else { continue };
            let Some((letter, _)) = parts_of(mark) else {
                continue;
            };
            if (pin.asked == of.module || !bounds.allows(&of.path)) && taken.insert(mark.clone()) {
                if pin.asked == of.module {
                    letter_of.entry(&of.module).or_insert_with(|| letter.to_owned());
                }
                result.items.insert(of.path.clone(), pin.clone());
            }
        }
        for mark in result.items.values().filter_map(|p| p.result.as_ref()) {
            if let Some((letter, n)) = parts_of(mark) {
                raise(&mut high, letter, n);
            }
        }
        for of in &input.of {
            if result.items.contains_key(&of.path) {
                continue;
            }
            let letter = letter_of.entry(&of.module).or_insert_with(|| {
                let free = (0..).map(letters).find(|l| !high.contains_key(l));
                free.filter(|_| input.lettered).unwrap_or_default()
            });
            let n = high.get(letter).copied().unwrap_or(0) + 1;
            raise(&mut high, letter, n);
            let pin = Pin::solved(of.module.clone(), format!("{letter}{n}"));
            result.items.insert(of.path.clone(), pin);
        }
        result.high = high;
        Solved {
            result,
            derivation: Vec::new(),
        }
    }

    fn verify(&self, input: &Marks, result: &Pins<String>) -> Vec<Conflict> {
        let mut taken: BTreeSet<&str> = BTreeSet::new();
        let mut out = Vec::new();
        for of in &input.of {
            let mark = result.items.get(&of.path).and_then(|p| p.result.as_deref());
            let why = match mark {
                None => "it has no mark".to_owned(),
                Some(mark) if parts_of(mark).is_none() => format!("`{mark}` is no mark"),
                Some(mark) if !taken.insert(mark) => format!("`{mark}` is taken"),
                Some(_) => continue,
            };
            out.push(Conflict {
                item: of.path.clone(),
                why,
            });
        }
        out
    }

    fn follow(&self, input: &Marks, previous: &Pins<String>) -> Pins<String> {
        let mut left = previous.clone();
        left.items
            .retain(|path, _| input.of.iter().any(|m| m.path == *path));
        left
    }
}
