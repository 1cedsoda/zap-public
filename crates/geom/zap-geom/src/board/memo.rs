//! Results kept between builds under the key of what they were made from.

use std::sync::atomic::{AtomicUsize, Ordering};
use zap_model::fast::FastMap;

/// Results by the key of their inputs ([`super::content`]). [`Memo::sweep`] ends a build and drops what the last two
/// did not use: a part that moves there and back finds its results again.
#[derive(Clone, Debug)]
pub struct Memo<T> {
    entries: FastMap<u128, (T, u64)>,
    build: u64,
    made: usize,
}

impl<T> Default for Memo<T> {
    fn default() -> Memo<T> {
        Memo {
            entries: FastMap::default(),
            build: 0,
            made: 0,
        }
    }
}

impl<T: Clone> Memo<T> {
    pub fn get(&mut self, key: u128, make: impl FnOnce() -> T) -> T {
        let (build, made) = (self.build, &mut self.made);
        let entry = self.entries.entry(key).or_insert_with(|| {
            *made += 1;
            (make(), build)
        });
        entry.1 = build;
        entry.0.clone()
    }

    pub fn has(&self, key: u128) -> bool {
        self.entries.contains_key(&key)
    }

    /// Takes in a result that somebody else made.
    pub fn learn(&mut self, key: u128, result: T) {
        self.entries.entry(key).or_insert((result, self.build)).1 = self.build;
    }

    /// The result of each of `wanted` in its order, as [`Memo::get`] would give one after the other. Many that are missing
    /// are made on several threads.
    pub fn get_all<W: Sync>(&mut self, wanted: &[(u128, W)], make: impl Fn(&W) -> T + Sync) -> Vec<T>
    where
        T: Send,
    {
        let mut asked = FastMap::default();
        let missing: Vec<&(u128, W)> = wanted
            .iter()
            .filter(|(key, _)| !self.entries.contains_key(key) && asked.insert(*key, ()).is_none())
            .collect();
        let made = in_parallel(&missing, |(_, w)| make(w));
        self.made += made.len();
        let build = self.build;
        self.entries
            .extend(missing.iter().zip(made).map(|((key, _), t)| (*key, (t, build))));
        wanted.iter().map(|(key, w)| self.get(*key, || make(w))).collect()
    }

    /// How many results had to be made so far.
    pub fn made(&self) -> usize {
        self.made
    }

    pub fn sweep(&mut self) {
        let oldest = self.build.saturating_sub(1);
        self.entries.retain(|_, (_, used)| *used >= oldest);
        self.build += 1;
    }
}

/// Below this many one thread is done before others have started.
const FEW: usize = 64;

/// More do not help: they wait for memory.
const THREADS: usize = 8;

/// `f` of each item, in their order. A browser has no threads: there it is one after the other.
fn in_parallel<I: Sync, T: Send>(items: &[I], f: impl Fn(&I) -> T + Sync) -> Vec<T> {
    let threads = match items.len() < FEW {
        true => 1,
        false => std::thread::available_parallelism().map_or(1, |n| n.get().min(THREADS)),
    };
    if threads == 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let mut made = Vec::new();
        while let Some((i, item)) = {
            let i = next.fetch_add(1, Ordering::Relaxed);
            items.get(i).map(|item| (i, item))
        } {
            made.push((i, f(item)));
        }
        made
    };
    let mut made = std::thread::scope(|scope| {
        // Whatever thread does not start leaves its share to the others.
        let others: Vec<_> = (1..threads)
            .filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok())
            .collect();
        let mut made = work();
        for other in others {
            match other.join() {
                Ok(part) => made.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        made
    });
    made.sort_unstable_by_key(|(i, _)| *i);
    made.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_at_once_are_the_same_as_one_after_the_other() {
        let wanted: Vec<(u128, u64)> = (0..1_000).map(|n| (u128::from(n % 700), n % 700)).collect();
        let mut memo = Memo::default();
        memo.get(3, || 9);
        let all = memo.get_all(&wanted, |n| n * n);
        let one_by_one: Vec<u64> = wanted.iter().map(|(_, n)| n * n).collect();
        assert_eq!(all, one_by_one);
        assert_eq!(memo.made(), 700);
        // Again nothing is made.
        memo.get_all(&wanted, |_| panic!("it is there"));
    }
}
