//! Paths of the design (spec section 16.1): names and keys, relative to the instance that says them.

use std::fmt;
use std::sync::Arc;

/// The key of an element of a collection. The order is the path order: integers by value, variants by declaration,
/// names by bytes, tuples element by element.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    Int(i64),
    Name(Arc<str>),
    Variant(u32, Arc<str>),
    Tuple(Arc<[Key]>),
}

impl Key {
    pub fn index(i: usize) -> Key {
        Key::Int(i64::try_from(i).unwrap_or(i64::MAX))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Int(i) => write!(f, "{i}"),
            Key::Name(name) => write!(f, "{name:?}"),
            Key::Variant(_, name) => f.write_str(name),
            Key::Tuple(keys) => {
                f.write_str("(")?;
                for (i, key) in keys.iter().enumerate() {
                    write!(f, "{}{key}", if i > 0 { ", " } else { "" })?;
                }
                f.write_str(")")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Seg {
    Name(Arc<str>),
    Key(Key),
    /// `#decouple`: what a transform made for the object before it, by the function.
    Made(Arc<str>),
}

/// A path relative to an instance; empty for the instance itself. Its order is the path order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Path(Arc<[Seg]>);

impl Default for Path {
    fn default() -> Path {
        Path::root()
    }
}

impl Path {
    pub fn root() -> Path {
        Path(Arc::from([]))
    }

    pub fn name(name: impl Into<Arc<str>>) -> Path {
        Path(Arc::from([Seg::Name(name.into())]))
    }

    pub fn segs(&self) -> &[Seg] {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    fn with(&self, seg: Seg) -> Path {
        Path(self.0.iter().cloned().chain([seg]).collect())
    }

    pub fn child(&self, name: impl Into<Arc<str>>) -> Path {
        self.with(Seg::Name(name.into()))
    }

    pub fn key(&self, key: Key) -> Path {
        self.with(Seg::Key(key))
    }

    pub fn made(&self, function: impl Into<Arc<str>>) -> Path {
        self.with(Seg::Made(function.into()))
    }

    pub fn join(&self, below: &Path) -> Path {
        if self.is_root() {
            return below.clone();
        }
        if below.is_root() {
            return self.clone();
        }
        Path(self.0.iter().chain(below.0.iter()).cloned().collect())
    }

    /// The path without its last segment, if that is a key: `led` of `led[2]`.
    pub fn collection(&self) -> Option<Path> {
        match self.0.split_last() {
            Some((Seg::Key(_), rest)) => Some(Path(rest.iter().cloned().collect())),
            _ => None,
        }
    }

    /// Whether `path` is what this path names: a collection without a key is every element of it, so `pair.c` names
    /// `pair[0].c`.
    pub fn names(&self, path: &Path) -> bool {
        let mut own = self.0.iter().peekable();
        for seg in path.segs() {
            if own.next_if_eq(&seg).is_none()
                && !matches!(
                    (seg, own.peek()),
                    (Seg::Key(_), None | Some(Seg::Name(_) | Seg::Made(_)))
                )
            {
                return false;
            }
        }
        own.peek().is_none()
    }

    /// The path without any key.
    pub fn plain(&self) -> Path {
        let named = self.0.iter().filter(|s| !matches!(s, Seg::Key(_)));
        Path(named.cloned().collect())
    }

    /// What is left of this path below `above`.
    pub fn below(&self, above: &Path) -> Option<Path> {
        let rest = self.0.strip_prefix(&*above.0)?;
        Some(Path(rest.iter().cloned().collect()))
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, seg) in self.0.iter().enumerate() {
            match seg {
                Seg::Name(name) if i == 0 => f.write_str(name)?,
                Seg::Name(name) => write!(f, ".{name}")?,
                Seg::Key(key) => write!(f, "[{key}]")?,
                Seg::Made(name) => write!(f, "#{name}")?,
            }
        }
        Ok(())
    }
}
