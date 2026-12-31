//! The files in a zip archive, as websites hand out the files of a part.

use std::collections::BTreeMap;
use std::io::{self, Read};

use flate2::read::DeflateDecoder;

#[cfg(test)]
mod tests;

/// The most an archive may unfold to.
const MAX_TOTAL: u64 = 256 << 20;

pub(crate) fn is_zip(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04") || data.starts_with(b"PK\x05\x06")
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("the archive {what}"))
}

fn number(data: &[u8], at: usize, bytes: usize) -> io::Result<usize> {
    let of = at.checked_add(bytes).and_then(|end| data.get(at..end));
    let of = of.ok_or_else(|| broken("ends too early"))?;
    Ok(of.iter().rev().fold(0, |n, b| (n << 8) | usize::from(*b)))
}

fn slice(data: &[u8], at: usize, len: usize) -> io::Result<&[u8]> {
    let of = at.checked_add(len).and_then(|end| data.get(at..end));
    of.ok_or_else(|| broken("ends too early"))
}

/// The files by path. Folders, hidden files and what macOS adds are left out.
pub(crate) fn files(data: &[u8]) -> io::Result<BTreeMap<String, Vec<u8>>> {
    // The list of files is at the end, behind it at most a comment of 64 KiB.
    let from = data.len().saturating_sub(22 + 0xffff);
    let end = data[from..].windows(4).rposition(|w| w == b"PK\x05\x06");
    let end = from + end.ok_or_else(|| broken("has no list of its files"))?;
    let count = number(data, end + 10, 2)?;
    let mut at = number(data, end + 16, 4)?;
    if count == 0xffff || at == 0xffff_ffff {
        return Err(broken("is of the kind for more than 4 GB, which is not read"));
    }
    let mut left = MAX_TOTAL;
    let mut out = BTreeMap::new();
    for _ in 0..count {
        if slice(data, at, 4)? != b"PK\x01\x02" {
            return Err(broken("has a broken list of its files"));
        }
        let (flags, method) = (number(data, at + 8, 2)?, number(data, at + 10, 2)?);
        let packed = number(data, at + 20, 4)?;
        let [name, extra, comment] = [28, 30, 32].map(|field| number(data, at + field, 2));
        let (name, extra, comment) = (name?, extra?, comment?);
        let local = number(data, at + 42, 4)?;
        let path = String::from_utf8_lossy(slice(data, at + 46, name)?).replace('\\', "/");
        at += 46 + name + extra + comment;
        let is_kept = !path.ends_with('/') && !path.split('/').any(|n| n.starts_with('.') || n == "__MACOSX");
        if !is_kept {
            continue;
        }
        if flags & 1 != 0 {
            return Err(broken("is locked with a password"));
        }
        // The names stand again before the data, with other extras.
        let start = local + 30 + number(data, local + 26, 2)? + number(data, local + 28, 2)?;
        let packed = slice(data, start, packed)?;
        let mut file = Vec::new();
        match method {
            0 => file.extend_from_slice(packed),
            8 => {
                DeflateDecoder::new(packed)
                    .take(left + 1)
                    .read_to_end(&mut file)?;
            }
            _ => return Err(broken("is packed in a way that is not read; unpack it")),
        }
        left = left
            .checked_sub(file.len() as u64)
            .ok_or_else(|| broken("unfolds to more than 256 MB"))?;
        out.insert(path.trim_start_matches('/').to_owned(), file);
    }
    Ok(out)
}
