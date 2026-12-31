//! Who goes into which set: by maker and base part number as everywhere else, whole families on one side, some
//! makers in `test` only, and of every category of the taxonomy its least number.

use super::category::Category;
use super::strata::Strata;
use crate::split::{Split, stable};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Set {
    Train,
    Dev,
    Test,
}

/// One usable document before the draw.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub sha: String,
    pub maker: String,
    pub house: String,
    pub base: String,
    pub strata: Strata,
    /// Where an earlier set put this document or its part; `Dev` ones may have been looked at.
    pub known: Option<Split>,
    /// Named to others as `train`, or opened before the draw: it stays there.
    pub open: bool,
    /// Copies, revisions and family siblings share it.
    pub family: usize,
}

pub struct Drawn {
    pub item: usize,
    pub set: Set,
    pub rank: usize,
    /// Stands in when a labeller passes a document over.
    pub reserve: bool,
}

pub const DEV: usize = 60;
pub const TEST_ONLY: usize = 30;
pub const PER_MAKER: usize = 25;
const PER_MAKER_SMALL: usize = 5;
const SEED: &str = "truth-large-1";

pub struct Quota {
    pub name: &'static str,
    pub train: usize,
    pub meets: fn(&Strata) -> bool,
}

/// Across the categories.
pub const QUOTAS: &[Quota] = &[
    Quota {
        name: "pages stored as pictures, or before 2000",
        train: 100,
        meets: |s| s.scan || s.old(),
    },
    Quota {
        name: "more than 100 pins",
        train: 150,
        meets: |s| s.pins > 100 && !s.category.starts_with("connector"),
    },
    Quota {
        name: "Chinese, Japanese or German",
        train: 150,
        meets: Strata::foreign,
    },
];

/// The makers that only `test` sees, drawn by hash among those with at least three documents. A maker of the
/// earlier sets, or one of whom a sheet was opened, cannot be one: its house style has been looked at.
pub fn test_only(items: &[Item], seen: &BTreeSet<String>) -> BTreeSet<String> {
    let mut count: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for i in items {
        count.entry(&i.house).or_default().insert(i.family);
    }
    let mut list: Vec<&str> = count
        .into_iter()
        .filter(|(h, n)| n.len() >= 3 && !seen.contains(*h))
        .map(|(h, _)| h)
        .collect();
    list.sort_by_key(|h| stable(&format!("{SEED}|maker|{h}")));
    list.into_iter().take(TEST_ONLY).map(str::to_owned).collect()
}

/// The side of every family, or nothing for a document that would sit on both.
fn sides(items: &[Item], only: &BTreeSet<String>) -> Vec<Option<Split>> {
    let mut families: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, x) in items.iter().enumerate() {
        families.entry(x.family).or_default().push(i);
    }
    let mut out = vec![None; items.len()];
    for list in families.values() {
        let known = |s: Split| list.iter().any(|i| items[*i].known == Some(s));
        let first = list.iter().min_by_key(|i| &items[**i].sha).map(|i| &items[*i]);
        let side = if known(Split::Dev) {
            Split::Dev
        } else if known(Split::HeldOut) || list.iter().any(|i| only.contains(&items[*i].house)) {
            Split::HeldOut
        } else {
            first.map_or(Split::Dev, |f| crate::split::split(&f.maker, &f.base))
        };
        for i in list {
            let x = &items[*i];
            let other_side =
                x.known.is_some_and(|k| k != side) || side == Split::Dev && only.contains(&x.house);
            out[*i] = (!other_side).then_some(side);
        }
    }
    out
}

pub fn choose(items: &[Item], only: &BTreeSet<String>, categories: &[Category]) -> Vec<Drawn> {
    let sides = sides(items, only);
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|i| (stable(&format!("{SEED}|{}", items[*i].sha)), &items[*i].sha));
    let on = |s: Split| -> Vec<usize> { order.iter().copied().filter(|i| sides[*i] == Some(s)).collect() };
    let (held, open) = (on(Split::HeldOut), on(Split::Dev));
    let mut out = Vec::new();

    let mut test = Draw::new(items, PER_MAKER_SMALL, 1, categories, |c| c.least.test);
    // Up to three of every maker nobody has seen, so that a house style is more than one sheet.
    for _ in 0..3 {
        let mut had = BTreeSet::new();
        for i in &held {
            if only.contains(&items[*i].house) && !had.contains(&items[*i].house) && test.take(*i) {
                had.insert(items[*i].house.clone());
            }
        }
    }
    test.categories(&held, |c| c.least.test);
    let set = test.taken.len();
    test.categories(&held, |c| (c.least.test * 3).div_ceil(2));
    test.into(Set::Test, set, &mut out);

    // What an earlier set used for tuning, or what was opened, is no measure any more.
    let fresh: Vec<usize> = open
        .iter()
        .copied()
        .filter(|i| items[*i].known.is_none())
        .collect();
    let mut dev = Draw::new(items, PER_MAKER_SMALL, 1, categories, |_| 5);
    dev.categories(&fresh, |_| 1);
    dev.total = DEV;
    dev.categories(&fresh, |_| 2);
    let set = dev.taken.len();
    dev.total = usize::MAX;
    dev.categories(&fresh, |_| 2);
    let measured: BTreeSet<usize> = dev.taken.iter().map(|i| items[*i].family).collect();
    dev.into(Set::Dev, set, &mut out);

    let rest: Vec<usize> = open
        .into_iter()
        .filter(|i| !measured.contains(&items[*i].family))
        .collect();
    let mut train = Draw::new(items, PER_MAKER, 2, categories, |c| c.least.train);
    for i in rest.iter().filter(|i| items[**i].open) {
        train.put(*i);
    }
    // The quotas come first: a few makers have the parts with many pins, and their places must not go to
    // what every maker has.
    for q in QUOTAS {
        let have = train
            .taken
            .iter()
            .filter(|i| (q.meets)(&items[**i].strata))
            .count();
        train.round(&rest, q.train.saturating_sub(have), |s| (q.meets)(s));
    }
    // A tenth more: the categories are guesses.
    train.categories(&rest, |c| (c.least.train * 11).div_ceil(10));
    let set = train.taken.len();
    train.into(Set::Train, set, &mut out);
    out
}

struct Draw<'a> {
    items: &'a [Item],
    total: usize,
    per_maker: usize,
    per_family: usize,
    categories: &'a [Category],
    /// Of one maker in a category: a fifth of its least number.
    cap: HashMap<&'a str, usize>,
    taken: Vec<usize>,
    has: HashSet<usize>,
    makers: HashMap<&'a str, usize>,
    of_category: HashMap<&'a str, usize>,
    maker_in: HashMap<(&'a str, &'a str), usize>,
    families: HashMap<usize, usize>,
}

impl<'a> Draw<'a> {
    fn new(
        items: &'a [Item],
        per_maker: usize,
        per_family: usize,
        categories: &'a [Category],
        least: impl Fn(&Category) -> usize,
    ) -> Draw<'a> {
        Draw {
            items,
            total: usize::MAX,
            per_maker,
            per_family,
            categories,
            cap: categories
                .iter()
                .map(|c| (c.id.as_str(), (least(c) / 5).max(1)))
                .collect(),
            taken: Vec::new(),
            has: HashSet::new(),
            makers: HashMap::new(),
            of_category: HashMap::new(),
            maker_in: HashMap::new(),
            families: HashMap::new(),
        }
    }

    fn get<K: std::hash::Hash + Eq>(m: &HashMap<K, usize>, k: &K) -> usize {
        m.get(k).copied().unwrap_or(0)
    }

    fn put(&mut self, i: usize) {
        let x = &self.items[i];
        let category = x.strata.category.as_str();
        if self.has.insert(i) {
            *self.makers.entry(&x.house).or_default() += 1;
            *self.of_category.entry(category).or_default() += 1;
            *self.maker_in.entry((category, &x.house)).or_default() += 1;
            *self.families.entry(x.family).or_default() += 1;
            self.taken.push(i);
        }
    }

    fn take(&mut self, i: usize) -> bool {
        let x = &self.items[i];
        let category = x.strata.category.as_str();
        // `unknown` has no cap: it is never drawn.
        let cap = self.cap.get(category).copied().unwrap_or(0);
        if self.has.contains(&i)
            || self.taken.len() >= self.total
            || Self::get(&self.makers, &x.house.as_str()) >= self.per_maker
            || Self::get(&self.maker_in, &(category, x.house.as_str())) >= cap
            || Self::get(&self.families, &x.family) >= self.per_family
        {
            return false;
        }
        self.put(i);
        true
    }

    /// Up to `want` more that meet the condition, from the maker with the fewest so far.
    fn round(&mut self, pool: &[usize], mut want: usize, meets: impl Fn(&Strata) -> bool) {
        let mut left: Vec<usize> = pool
            .iter()
            .copied()
            .filter(|i| !self.has.contains(i) && meets(&self.items[*i].strata))
            .collect();
        while want > 0 && !left.is_empty() {
            let fewest = |k: &usize| {
                let x = &self.items[left[*k]];
                (
                    Self::get(&self.maker_in, &(x.strata.category.as_str(), x.house.as_str())),
                    Self::get(&self.makers, &x.house.as_str()),
                    *k,
                )
            };
            let Some(at) = (0..left.len()).min_by_key(fewest) else {
                return;
            };
            want -= usize::from(self.take(left.remove(at)));
        }
    }

    /// Every category up to its number, the scarce ones first: a maker's places go to them.
    fn categories(&mut self, pool: &[usize], want: impl Fn(&Category) -> usize) {
        let mut there: HashMap<&str, usize> = HashMap::new();
        for i in pool {
            *there.entry(&self.items[*i].strata.category).or_default() += 1;
        }
        let mut list: Vec<&Category> = self.categories.iter().collect();
        list.sort_by_key(|c| (Self::get(&there, &c.id.as_str()), &c.id));
        for c in list {
            let have = Self::get(&self.of_category, &c.id.as_str());
            self.round(pool, want(c).saturating_sub(have), |s| s.category == c.id);
        }
    }

    fn into(self, set: Set, size: usize, out: &mut Vec<Drawn>) {
        out.extend(self.taken.into_iter().enumerate().map(|(rank, item)| Drawn {
            item,
            set,
            rank,
            reserve: rank >= size,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::super::category::Least;
    use super::super::strata::PinsIn;
    use super::*;

    fn item(n: usize, house: &str, known: Option<Split>, family: usize) -> Item {
        Item {
            sha: format!("{n:04}"),
            maker: house.into(),
            house: house.into(),
            base: format!("P{n}"),
            strata: Strata {
                category: ["sensor", "logic"][n % 2].into(),
                pins_in: PinsIn::None,
                pins: 2,
                packages: 1,
                pages: 2,
                languages: vec!["en".into()],
                scan: false,
                year: None,
                year_of_file: false,
            },
            known,
            open: false,
            family,
        }
    }

    #[test]
    fn sets_share_no_family_and_no_test_maker() {
        let mut items: Vec<Item> = (0..4000)
            .map(|n| item(n, &format!("m{}", n % 91), None, n / 2))
            .collect();
        items[0].known = Some(Split::HeldOut);
        items[1].known = Some(Split::Dev);
        items[1].open = true;
        let seen: BTreeSet<String> = ["m1".to_owned()].into();
        let only = test_only(&items, &seen);
        assert_eq!(only.len(), TEST_ONLY);
        assert!(!only.contains("m1"));
        let categories: Vec<Category> = ["sensor", "logic"]
            .map(|id| Category {
                id: id.into(),
                least: Least { train: 60, test: 40 },
            })
            .into();
        let got = choose(&items, &only, &categories);
        let mut family: BTreeMap<usize, Set> = BTreeMap::new();
        let mut makers: BTreeMap<(&str, Set), usize> = BTreeMap::new();
        for d in &got {
            let x = &items[d.item];
            assert_eq!(*family.entry(x.family).or_insert(d.set), d.set);
            *makers.entry((&x.house, d.set)).or_default() += 1;
            assert!(d.set == Set::Test || !only.contains(&x.house));
        }
        assert!(makers.iter().all(|((_, s), n)| *n
            <= if *s == Set::Train {
                PER_MAKER
            } else {
                PER_MAKER_SMALL
            }));
        // The part known as held out has a sibling that was looked at: it goes nowhere.
        assert!(!got.iter().any(|d| d.item == 0));
        assert!(got.iter().any(|d| d.item == 1 && d.set == Set::Train));
        assert!(
            only.iter()
                .all(|m| makers.get(&(m.as_str(), Set::Test)) >= Some(&3))
        );
        let train = |id: &str| {
            got.iter()
                .filter(|d| d.set == Set::Train && items[d.item].strata.category == id)
                .count()
        };
        assert!(train("sensor") >= 60 && train("logic") >= 60);
    }
}
