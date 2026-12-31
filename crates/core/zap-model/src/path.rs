use crate::fast::{FastSet, FxHasher};
use core::borrow::Borrow;
use core::cmp::Ordering;
use core::fmt;
use core::hash::{Hash, Hasher};
use core::ops::Deref;
use std::sync::{Arc, LazyLock, Mutex};

use crate::ModelError;

#[cfg(test)]
mod tests;

/// The text of a name or key segment: shared, so cloning a path copies no text, and ordered and compared by
/// its text exactly like a `String` (`Debug` prints the same). Texts are interned, so equal texts compare
/// by pointer first and comparing paths with a common prefix touches no text until the first differing
/// segment. A text's hash is computed once, from its bytes alone: interning reaches no order, hash or
/// output.
#[derive(Clone)]
pub struct Sym {
    text: Arc<str>,
    hash: u64,
    /// The first eight bytes, zeros behind a shorter text: they order most texts without reading them.
    head: u64,
}

/// Every interned text. Entries nobody else holds are dropped when the table has doubled since the last
/// sweep, so editing sessions do not grow it without bound.
struct Interner {
    texts: FastSet<Arc<str>>,
    swept_at: usize,
}

static INTERNER: LazyLock<Mutex<Interner>> = LazyLock::new(|| {
    Mutex::new(Interner {
        texts: FastSet::default(),
        swept_at: 1024,
    })
});

fn head_of(text: &str) -> u64 {
    let mut head = [0u8; 8];
    for (to, from) in head.iter_mut().zip(text.as_bytes()) {
        *to = *from;
    }
    u64::from_be_bytes(head)
}
fn intern(text: &str) -> Sym {
    let mut hasher = FxHasher::default();
    hasher.write(text.as_bytes());
    let hash = hasher.finish();
    let head = head_of(text);
    // A poisoned lock only means another thread panicked while holding it; the set is still consistent.
    let mut table = INTERNER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(found) = table.texts.get(text) {
        return Sym {
            text: found.clone(),
            hash,
            head,
        };
    }
    if table.texts.len() >= 2 * table.swept_at {
        table.texts.retain(|t| Arc::strong_count(t) > 1);
        table.swept_at = table.texts.len().max(1024);
    }
    let text: Arc<str> = text.into();
    table.texts.insert(text.clone());
    Sym { text, hash, head }
}
impl Sym {
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl Deref for Sym {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl AsRef<str> for Sym {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl PartialEq for Sym {
    fn eq(&self, other: &Sym) -> bool {
        Arc::ptr_eq(&self.text, &other.text) || (self.hash == other.hash && self.text == other.text)
    }
}

impl Eq for Sym {}

impl PartialEq<str> for Sym {
    fn eq(&self, other: &str) -> bool {
        &*self.text == other
    }
}

impl PartialEq<&str> for Sym {
    fn eq(&self, other: &&str) -> bool {
        &*self.text == *other
    }
}

impl PartialEq<Sym> for String {
    fn eq(&self, other: &Sym) -> bool {
        self.as_str() == &*other.text
    }
}

impl PartialEq<Sym> for str {
    fn eq(&self, other: &Sym) -> bool {
        self == &*other.text
    }
}
impl PartialOrd for Sym {
    fn partial_cmp(&self, other: &Sym) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Sym {
    fn cmp(&self, other: &Sym) -> Ordering {
        if Arc::ptr_eq(&self.text, &other.text) {
            Ordering::Equal
        } else {
            self.head
                .cmp(&other.head)
                .then_with(|| self.text.cmp(&other.text))
        }
    }
}

impl Hash for Sym {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

impl fmt::Debug for Sym {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.text, f)
    }
}

impl fmt::Display for Sym {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl From<String> for Sym {
    fn from(text: String) -> Sym {
        intern(&text)
    }
}

impl From<&String> for Sym {
    fn from(text: &String) -> Sym {
        intern(text)
    }
}

impl From<&str> for Sym {
    fn from(text: &str) -> Sym {
        intern(text)
    }
}

impl From<Sym> for String {
    fn from(sym: Sym) -> String {
        sym.text.to_string()
    }
}
/// The key of a keyed collection: a name (`tap["mid"]`) or an enum variant (`chan[A]`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    Name(Sym),
    Atom(Sym),
}

/// One step of a path. Positional elements order by index, keyed elements by key.
///
/// A segment is *valid* ([`Segment::is_valid`]) when its text form reads back as the same segment: a
/// `Name` is a non-empty identifier (letters, digits, `_`), an `Atom` is a non-empty run of identifier
/// characters and `:` that is not all digits (it would read back as an index). Any `Key::Name` is valid.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Segment {
    Name(Sym),
    Index(u32),
    Key(Key),
    /// `#decouple`: the step to what the function of a transform made for the object before it. The object stands
    /// beside that one, in the same scope.
    Made(Sym),
}

impl Segment {
    /// Where the kinds of segments stand among each other.
    fn rank(&self) -> u8 {
        match self {
            Segment::Name(_) => 0,
            Segment::Index(_) => 1,
            Segment::Key(_) => 2,
            Segment::Made(_) => 3,
        }
    }
}

impl PartialOrd for Segment {
    #[inline]
    fn partial_cmp(&self, other: &Segment) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// By kind, then by content. Written out because maps keyed by paths spend their time here, nearly always on two names.
impl Ord for Segment {
    #[inline]
    fn cmp(&self, other: &Segment) -> Ordering {
        match (self, other) {
            (Segment::Name(a), Segment::Name(b)) | (Segment::Made(a), Segment::Made(b)) => a.cmp(b),
            (Segment::Index(a), Segment::Index(b)) => a.cmp(b),
            (Segment::Key(a), Segment::Key(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}
impl Segment {
    /// A `Name` segment, rejected unless it is an identifier.
    pub fn name(name: impl Into<Sym>) -> Result<Segment, ModelError> {
        Segment::Name(name.into()).validated()
    }
    /// A `Key::Atom` segment, rejected unless it reads back as the same atom.
    pub fn atom(atom: impl Into<Sym>) -> Result<Segment, ModelError> {
        Segment::Key(Key::Atom(atom.into())).validated()
    }

    pub fn is_valid(&self) -> bool {
        match self {
            Segment::Name(name) | Segment::Made(name) => !name.is_empty() && name.chars().all(is_ident),
            Segment::Index(_) | Segment::Key(Key::Name(_)) => true,
            Segment::Key(Key::Atom(atom)) => is_atom(atom),
        }
    }

    fn validated(self) -> Result<Segment, ModelError> {
        if self.is_valid() {
            Ok(self)
        } else {
            Err(ModelError::invalid_segment(format!("{self:?}")))
        }
    }
}

/// The identity of a design object: names, indices and keys from the top component (the empty path).
/// Paths order segment by segment, so a path sorts directly before everything below it.
///
/// For a path of valid segments, [`Path::parse`] reads back exactly what [`Display`](fmt::Display)
/// prints. The infallible builders ([`Path::from_segments`], [`Path::child`], [`Path::key`]) do not
/// check; text that is stored (lock files, layouts) should be built with the checked constructors.
#[derive(Clone, Debug, Default)]
pub struct Path {
    segments: Arc<[Segment]>,
}

// Paths order, compare and hash exactly as their segment lists, so maps keyed by paths can be searched by a
// segment slice (a parent without building it).
impl Borrow<[Segment]> for Path {
    fn borrow(&self) -> &[Segment] {
        &self.segments
    }
}
// The same hash as the segment slice: maps keyed by paths are searched by slices (`Borrow<[Segment]>`).
impl Hash for Path {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.segments.hash(state);
    }
}
impl PartialEq for Path {
    fn eq(&self, other: &Path) -> bool {
        Arc::ptr_eq(&self.segments, &other.segments) || self.segments == other.segments
    }
}

impl Eq for Path {}

impl PartialOrd for Path {
    fn partial_cmp(&self, other: &Path) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Path {
    fn cmp(&self, other: &Path) -> Ordering {
        if Arc::ptr_eq(&self.segments, &other.segments) {
            Ordering::Equal
        } else {
            self.segments.cmp(&other.segments)
        }
    }
}
impl Path {
    pub fn root() -> Path {
        Path::default()
    }
    pub fn from_segments(segments: Vec<Segment>) -> Path {
        Path {
            segments: segments.into(),
        }
    }
    /// [`Path::from_segments`], rejecting a segment that would not read back as itself.
    pub fn try_from_segments(segments: Vec<Segment>) -> Result<Path, ModelError> {
        let segments = segments
            .into_iter()
            .map(Segment::validated)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Path::from_segments(segments))
    }
    /// Every segment is valid, so the text form reads back as this path.
    pub fn is_valid(&self) -> bool {
        self.segments.iter().all(Segment::is_valid)
    }
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }
    pub fn is_root(&self) -> bool {
        self.segments.is_empty()
    }
    pub fn with(&self, segment: Segment) -> Path {
        self.followed_by(core::slice::from_ref(&segment))
    }
    // From slices the length is known, so the path is made in one allocation.
    fn followed_by(&self, below: &[Segment]) -> Path {
        Path {
            segments: self.segments.iter().chain(below).cloned().collect(),
        }
    }
    pub fn child(&self, name: impl Into<Sym>) -> Path {
        self.with(Segment::Name(name.into()))
    }
    /// [`Path::child`], rejecting a name that is not an identifier.
    pub fn try_child(&self, name: impl Into<Sym>) -> Result<Path, ModelError> {
        Ok(self.with(Segment::name(name)?))
    }
    pub fn index(&self, index: u32) -> Path {
        self.with(Segment::Index(index))
    }
    pub fn key(&self, key: Key) -> Path {
        self.with(Segment::Key(key))
    }
    pub fn join(&self, other: &Path) -> Path {
        if self.is_root() {
            return other.clone();
        }
        if other.is_root() {
            return self.clone();
        }
        self.followed_by(&other.segments)
    }
    pub fn parent(&self) -> Option<Path> {
        let (_, rest) = self.segments.split_last()?;
        Some(Path {
            segments: rest.into(),
        })
    }
    /// The nearest path above this one that is an instance, else the root. Above `r[0]` that is not `r`, a collection.
    pub fn owner(&self, is_instance: impl Fn(&Path) -> bool) -> Path {
        let mut above = self.parent();
        while let Some(path) = above.take_if(|p| !p.is_root() && !is_instance(p)) {
            above = path.parent();
        }
        above.unwrap_or_else(Path::root)
    }
    pub fn last(&self) -> Option<&Segment> {
        self.segments.last()
    }
    /// What is left of this path below `above`.
    pub fn below(&self, above: &Path) -> Option<Path> {
        let rest = self.segments().strip_prefix(above.segments())?;
        Some(Path::from_segments(rest.to_vec()))
    }

    /// Whether the path is `prefix` or something inside it.
    pub fn starts_with(&self, prefix: &Path) -> bool {
        let rest = self.segments.strip_prefix(&*prefix.segments);
        rest.is_some_and(|rest| !matches!(rest.first(), Some(Segment::Made(_))))
    }
    /// The scope whose body declares the object at this path: without the trailing indices and keys and the name.
    /// `None` for the root.
    pub fn scope(&self) -> Option<Path> {
        Some(Path {
            segments: self.scope_segments()?.into(),
        })
    }
    /// [`Path::scope`] as a slice, to search a map by it.
    pub fn scope_segments(&self) -> Option<&[Segment]> {
        let mut segments = &*self.segments;
        loop {
            while let [rest @ .., Segment::Index(_) | Segment::Key(_)] = segments {
                segments = rest;
            }
            segments = segments.split_last()?.1;
            let [rest @ .., Segment::Made(_)] = segments else {
                return Some(segments);
            };
            segments = rest;
        }
    }
    /// The number of named steps: the nesting depth of the scope this path names (`led[3]` is depth 1).
    pub fn name_depth(&self) -> usize {
        let count = |of: fn(&Segment) -> bool| self.segments.iter().filter(|s| of(s)).count();
        count(|s| matches!(s, Segment::Name(_))).saturating_sub(count(|s| matches!(s, Segment::Made(_))))
    }

    /// Reads the form [`Display`](fmt::Display) prints: `a.b[3]["mid"][Ch::A]`. The empty text is the
    /// root; a path may start with a selector (`[0].a`, relative to a collection). Inside a quoted key,
    /// `\"` and `\\` stand for `"` and `\`.
    pub fn parse(text: &str) -> Option<Path> {
        let chars: Vec<char> = text.chars().collect();
        let mut segments = Vec::new();
        // At the start a name or a selector may follow; after `.` only a name.
        let mut expect_name = true;
        let mut at_start = true;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '.' {
                if expect_name {
                    return None;
                }
                expect_name = true;
                i += 1;
            } else if c == '[' {
                if expect_name && !at_start {
                    return None;
                }
                let (segment, next) = parse_bracket(&chars, i + 1)?;
                segments.push(segment);
                i = next;
                expect_name = false;
            } else if c == '#' {
                if expect_name {
                    return None;
                }
                let start = i + 1;
                i = start;
                while i < chars.len() && is_ident(chars[i]) {
                    i += 1;
                }
                segments.push(Segment::Made(chars[start..i].iter().collect::<String>().into()));
                // Something of a transform has a name.
                if i == start || chars.get(i) != Some(&'.') {
                    return None;
                }
            } else {
                if !expect_name {
                    return None;
                }
                let start = i;
                while i < chars.len() && is_ident(chars[i]) {
                    i += 1;
                }
                if i == start {
                    return None;
                }
                segments.push(Segment::Name(chars[start..i].iter().collect::<String>().into()));
                expect_name = false;
            }
            at_start = false;
        }
        if expect_name && !at_start {
            return None;
        }
        Some(Path::from_segments(segments))
    }
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_atom(atom: &str) -> bool {
    // A lattice key: `(0, 1)`, also with the negative numbers a pattern may have.
    if let Some(items) = atom.strip_prefix('(').and_then(|a| a.strip_suffix(')')) {
        return items.split(", ").all(is_whole);
    }
    is_whole(atom) && atom.starts_with('-')
        || !atom.is_empty()
            && atom.chars().all(|c| is_ident(c) || c == ':')
            && !atom.chars().all(|c| c.is_ascii_digit())
}

fn is_whole(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The selector after a `[` at `start`, and the index after its `]`.
fn parse_bracket(chars: &[char], start: usize) -> Option<(Segment, usize)> {
    if chars.get(start) == Some(&'"') {
        let mut name = String::new();
        let mut i = start + 1;
        loop {
            match *chars.get(i)? {
                '\\' => {
                    name.push(*chars.get(i + 1)?);
                    i += 2;
                }
                '"' => break,
                c => {
                    name.push(c);
                    i += 1;
                }
            }
        }
        return (chars.get(i + 1) == Some(&']')).then_some((Segment::Key(Key::Name(name.into())), i + 2));
    }
    let close = start + chars[start..].iter().position(|&c| c == ']')?;
    let inner: String = chars[start..close].iter().collect();
    let segment = if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
        Segment::Index(inner.parse().ok()?)
    } else if is_atom(&inner) {
        Segment::Key(Key::Atom(inner.into()))
    } else {
        return None;
    };
    Some((segment, close + 1))
}

impl fmt::Display for Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Segment::Name(name) => f.write_str(name),
            Segment::Index(index) => write!(f, "[{index}]"),
            Segment::Made(function) => write!(f, "#{function}"),
            Segment::Key(Key::Name(name)) => {
                f.write_str("[\"")?;
                for c in name.chars() {
                    if c == '"' || c == '\\' {
                        f.write_str("\\")?;
                    }
                    write!(f, "{c}")?;
                }
                f.write_str("\"]")
            }
            Segment::Key(Key::Atom(atom)) => write!(f, "[{atom}]"),
        }
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, segment) in self.segments.iter().enumerate() {
            if i > 0 && matches!(segment, Segment::Name(_)) {
                f.write_str(".")?;
            }
            write!(f, "{segment}")?;
        }
        Ok(())
    }
}
