//! OLE compound files ([MS-CFB]), read only: a small file system of storages and streams in one file. Damaged and hostile
//! files give an error or a short stream, never a loop.

use std::collections::BTreeSet;

use crate::altium::error::AltiumError;

#[cfg(test)]
pub(crate) mod tests;

const MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const NONE: u32 = 0xFFFF_FFFF;
/// Sector numbers from here on are marks, not sectors.
const LAST_SECTOR: u32 = 0xFFFF_FFFA;
const ENTRY: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Storage,
    Stream,
    Other,
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    kind: Kind,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
    size: usize,
}

/// An opened compound file.
#[derive(Debug)]
pub struct Compound<'b> {
    bytes: &'b [u8],
    sector: usize,
    mini_sector: usize,
    /// Streams shorter than this are in the mini stream.
    cutoff: usize,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    mini: Vec<u8>,
    entries: Vec<Entry>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let b = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(b.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(b.try_into().ok()?))
}

fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b))
}

fn damaged(why: &str) -> AltiumError {
    AltiumError::container(why.to_owned())
}

/// The numbers of a chain in `fat` from `start`; a chain that comes back to itself ends there.
fn chain(fat: &[u32], start: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut at = start;
    while at < LAST_SECTOR && out.len() < fat.len() {
        out.push(at);
        at = fat.get(at as usize).copied().unwrap_or(NONE);
    }
    out
}

impl<'b> Compound<'b> {
    pub fn is_one(bytes: &[u8]) -> bool {
        bytes.starts_with(&MAGIC)
    }

    pub fn open(bytes: &'b [u8]) -> Result<Compound<'b>, AltiumError> {
        if !Compound::is_one(bytes) {
            return Err(damaged("it does not begin like one"));
        }
        let header = |at: usize| u32_at(bytes, at).ok_or_else(|| damaged("its header is cut off"));
        let shift = |at: usize| u16_at(bytes, at).filter(|s| (6..=16).contains(s));
        let (Some(sector), Some(mini_sector)) = (shift(30), shift(32)) else {
            return Err(damaged("its sectors have no valid size"));
        };
        let mut file = Compound {
            bytes,
            sector: 1 << sector,
            mini_sector: 1 << mini_sector,
            cutoff: header(56)? as usize,
            fat: Vec::new(),
            mini_fat: Vec::new(),
            mini: Vec::new(),
            entries: Vec::new(),
        };
        // Where the allocation table itself is: 109 sectors in the header, the others in a list of their own.
        let first = bytes
            .get(76..512)
            .ok_or_else(|| damaged("its header is cut off"))?;
        let mut tables: Vec<u32> = words(first).collect();
        let mut next = header(68)?;
        let mut seen = BTreeSet::new();
        while next < LAST_SECTOR && seen.insert(next) {
            let Some(data) = file.sector_at(next) else { break };
            let mut list: Vec<u32> = words(data).collect();
            next = list.pop().unwrap_or(NONE);
            tables.extend(list);
        }
        let mut fat = Vec::new();
        for table in tables.into_iter().filter(|t| *t < LAST_SECTOR) {
            let data = file
                .sector_at(table)
                .ok_or_else(|| damaged("its allocation table is cut off"))?;
            fat.extend(words(data));
        }
        file.fat = fat;
        file.mini_fat = words(&file.joined(header(60)?)).collect();
        let directory = file.joined(header(48)?);
        let entries = directory.as_chunks::<ENTRY>().0.iter();
        file.entries = entries.filter_map(|data| entry(data)).collect();
        let root = file
            .entries
            .first()
            .ok_or_else(|| damaged("it has no directory"))?;
        let (start, size) = (root.start, root.size);
        file.mini = file.joined(start);
        file.mini.truncate(size);
        Ok(file)
    }

    fn sector_at(&self, number: u32) -> Option<&'b [u8]> {
        let from = (number as usize).checked_add(1)?.checked_mul(self.sector)?;
        let to = from.checked_add(self.sector)?.min(self.bytes.len());
        self.bytes.get(from..to)
    }

    /// The sectors of a chain, one after the other.
    fn joined(&self, start: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for number in chain(&self.fat, start) {
            let Some(data) = self.sector_at(number) else { break };
            out.extend_from_slice(data);
        }
        out
    }

    /// The entries directly in the storage `of`.
    fn children(&self, of: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        let mut open: Vec<u32> = self.entries.get(of).map(|e| e.child).into_iter().collect();
        while let Some(at) = open.pop() {
            let Some(entry) = self.entries.get(at as usize) else {
                continue;
            };
            if seen.insert(at) {
                out.push(at as usize);
                open.extend([entry.left, entry.right]);
            }
        }
        out
    }

    fn find(&self, path: &[&str]) -> Option<&Entry> {
        let mut at = 0;
        for name in path {
            let mut inside = self.children(at).into_iter();
            at = inside.find(|i| self.entries[*i].name.eq_ignore_ascii_case(name))?;
        }
        self.entries.get(at)
    }

    pub fn has_storage(&self, name: &str) -> bool {
        self.find(&[name]).is_some_and(|e| e.kind == Kind::Storage)
    }

    /// The contents of a stream, by the names of the storages it is in and its own.
    pub fn stream(&self, path: &[&str]) -> Option<Vec<u8>> {
        let entry = self.find(path).filter(|e| e.kind == Kind::Stream)?;
        let mut out = if entry.size < self.cutoff {
            let mut out = Vec::new();
            for number in chain(&self.mini_fat, entry.start) {
                let from = (number as usize).checked_mul(self.mini_sector)?;
                let to = from.checked_add(self.mini_sector)?.min(self.mini.len());
                out.extend_from_slice(self.mini.get(from..to)?);
            }
            out
        } else {
            self.joined(entry.start)
        };
        out.truncate(entry.size);
        Some(out)
    }
}

fn entry(data: &[u8]) -> Option<Entry> {
    let length = usize::from(u16_at(data, 64)?).min(64).saturating_sub(2);
    let name: Vec<u16> = data
        .get(..length)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    Some(Entry {
        name: String::from_utf16_lossy(&name),
        kind: match data.get(66)? {
            1 | 5 => Kind::Storage,
            2 => Kind::Stream,
            _ => Kind::Other,
        },
        left: u32_at(data, 68)?,
        right: u32_at(data, 72)?,
        child: u32_at(data, 76)?,
        start: u32_at(data, 116)?,
        // The upper half is not zero in files of some old writers.
        size: u32_at(data, 120)? as usize,
    })
}
