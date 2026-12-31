//! Names for what a tool adds, that nothing in the project has.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;

use super::wires::mentions;

pub(super) struct Names<'a> {
    texts: &'a [Arc<str>],
    given: RefCell<BTreeSet<String>>,
}

impl<'a> Names<'a> {
    pub fn new(texts: &'a [Arc<str>]) -> Names<'a> {
        Names {
            texts,
            given: RefCell::default(),
        }
    }

    /// Whether a file of the project has the name anywhere.
    pub fn has(&self, name: &str) -> bool {
        self.texts.iter().any(|t| mentions(t, name))
    }

    /// `base_2` or the next that is free; a name is given once.
    pub fn fresh(&self, base: &str) -> String {
        self.numbered(base, 2)
    }

    /// The name of a track of `net`.
    pub fn track(&self, net: Option<&str>) -> String {
        let net = net.unwrap_or("track");
        let own = net.rsplit('.').next().unwrap_or(net);
        let word = |c: char| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        };
        let mut base: String = own.chars().map(word).collect();
        base = base.trim_matches('_').to_owned();
        if !base.starts_with(|c: char| c.is_ascii_alphabetic()) {
            base.insert_str(0, "net_");
        }
        self.numbered(&format!("{base}_track"), 1)
    }

    fn numbered(&self, base: &str, first: u32) -> String {
        let mut given = self.given.borrow_mut();
        let mut n = first;
        loop {
            let name = format!("{base}_{n}");
            if !self.has(&name) && given.insert(name.clone()) {
                return name;
            }
            n += 1;
        }
    }
}
