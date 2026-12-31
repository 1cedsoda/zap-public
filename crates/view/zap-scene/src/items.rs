use std::sync::Arc;

use crate::{Item, PickId, Shape, Style};

#[cfg(test)]
mod tests;

/// The items of a layer in drawing order. Items one after another with the same pick are a run, and scenes share runs:
/// a layer in which one part moved has the runs of all the others as they were, and comparing it with the one before
/// looks only at what is not shared (an [`Arc`] equals itself without a look at its content).
///
/// Neighbouring runs never have the same pick, so equal items are equal runs however they were put together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Items {
    runs: Vec<Arc<Vec<Item>>>,
}

/// Goes through the items of a layer ([`Items::iter`]).
pub type Iter<'a> = std::iter::FlatMap<
    std::slice::Iter<'a, Arc<Vec<Item>>>,
    std::slice::Iter<'a, Item>,
    fn(&'a Arc<Vec<Item>>) -> std::slice::Iter<'a, Item>,
>;

impl Items {
    pub fn len(&self) -> usize {
        self.runs.iter().map(|run| run.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    pub fn iter(&self) -> Iter<'_> {
        self.runs.iter().flat_map(|run| run.iter())
    }

    /// The runs, none of them empty.
    pub fn runs(&self) -> &[Arc<Vec<Item>>] {
        &self.runs
    }

    pub fn into_runs(self) -> Vec<Arc<Vec<Item>>> {
        self.runs
    }

    pub fn push(&mut self, item: Item) {
        match self.last_run_with(item.pick) {
            Some(run) => run.push(item),
            None => self.runs.push(Arc::new(vec![item])),
        }
    }

    /// Adds items that all have one pick, without copying them unless the items before have it too.
    pub fn push_run(&mut self, run: Arc<Vec<Item>>) {
        let Some(pick) = run.first().map(|item| item.pick) else {
            return;
        };
        debug_assert!(run.iter().all(|item| item.pick == pick));
        match self.last_run_with(pick) {
            Some(last) => last.extend(run.iter().cloned()),
            None => self.runs.push(run),
        }
    }

    fn last_run_with(&mut self, pick: Option<PickId>) -> Option<&mut Vec<Item>> {
        let last = self.runs.last_mut()?;
        let is_same = last.first().is_some_and(|item| item.pick == pick);
        is_same.then(|| Arc::make_mut(last))
    }

    /// Applies `change` to the items for whose pick `of` has something; the others stay shared.
    pub fn change<T>(
        &mut self,
        of: impl Fn(Option<PickId>) -> Option<T>,
        mut change: impl FnMut(&T, &mut Shape, &mut Style),
    ) {
        for run in &mut self.runs {
            let Some(by) = run.first().and_then(|item| of(item.pick)) else {
                continue;
            };
            for item in Arc::make_mut(run) {
                change(&by, &mut item.shape, &mut item.style);
            }
        }
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&Item) -> bool) {
        *self = std::mem::take(self)
            .into_iter()
            .filter(|item| keep(item))
            .collect();
    }

    pub fn clear(&mut self) {
        self.runs.clear();
    }
}

impl Extend<Item> for Items {
    fn extend<I: IntoIterator<Item = Item>>(&mut self, items: I) {
        items.into_iter().for_each(|item| self.push(item));
    }
}

impl FromIterator<Item> for Items {
    fn from_iter<I: IntoIterator<Item = Item>>(items: I) -> Items {
        let mut out = Items::default();
        out.extend(items);
        out
    }
}

impl From<Vec<Item>> for Items {
    fn from(items: Vec<Item>) -> Items {
        items.into_iter().collect()
    }
}

impl IntoIterator for Items {
    type Item = Item;
    type IntoIter =
        std::iter::FlatMap<std::vec::IntoIter<Arc<Vec<Item>>>, Vec<Item>, fn(Arc<Vec<Item>>) -> Vec<Item>>;

    fn into_iter(self) -> Self::IntoIter {
        self.runs.into_iter().flat_map(Arc::unwrap_or_clone)
    }
}

impl<'a> IntoIterator for &'a Items {
    type Item = &'a Item;
    type IntoIter = Iter<'a>;

    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

/// As the list of its items: runs are no part of the format.
#[cfg(feature = "serde")]
impl serde::Serialize for Items {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Items {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Items, D::Error> {
        Vec::<Item>::deserialize(deserializer).map(Items::from)
    }
}
