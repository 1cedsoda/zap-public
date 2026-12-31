//! A ZIP archive of stored (uncompressed) entries, byte-identical for the same files: every entry is
//! dated 1980-01-01 00:00 (the DOS epoch), names are UTF-8, entries keep the given order. Fabricators
//! take the fab folder as one upload; compression would save little on text this size.

use crate::gerber::error::FabError;

#[cfg(test)]
mod tests;

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

const CRC: [u32; 256] = crc_table();

/// The CRC-32 (IEEE 802.3) of `bytes`.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for b in bytes {
        c = CRC[((c ^ u32::from(*b)) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// DOS date of 1980-01-01.
const DATE: u16 = 0x0021;
/// Bit 11: the name is UTF-8.
const FLAGS: u16 = 0x0800;

fn u16le(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn u32le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn small<T: TryFrom<usize>>(v: usize) -> Result<T, FabError> {
    T::try_from(v).map_err(|_| FabError::zip_too_large(u64::try_from(v).unwrap_or(u64::MAX)))
}

/// The archive of `(name, bytes)` entries. Archives beyond the classic ZIP limits (4 GiB, 65535 entries)
/// are refused rather than written as ZIP64.
pub fn zip<'a>(entries: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Result<Vec<u8>, FabError> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut count = 0usize;
    for (name, bytes) in entries {
        let offset: u32 = small(out.len())?;
        let size: u32 = small(bytes.len())?;
        let name_len: u16 = small(name.len())?;
        let crc = crc32(bytes);
        u32le(&mut out, 0x0403_4b50);
        u16le(&mut out, 10);
        u16le(&mut out, FLAGS);
        u16le(&mut out, 0);
        u16le(&mut out, 0);
        u16le(&mut out, DATE);
        u32le(&mut out, crc);
        u32le(&mut out, size);
        u32le(&mut out, size);
        u16le(&mut out, name_len);
        u16le(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(bytes);

        u32le(&mut central, 0x0201_4b50);
        u16le(&mut central, 10);
        u16le(&mut central, 10);
        u16le(&mut central, FLAGS);
        u16le(&mut central, 0);
        u16le(&mut central, 0);
        u16le(&mut central, DATE);
        u32le(&mut central, crc);
        u32le(&mut central, size);
        u32le(&mut central, size);
        u16le(&mut central, name_len);
        u16le(&mut central, 0);
        u16le(&mut central, 0);
        u16le(&mut central, 0);
        u16le(&mut central, 0);
        u32le(&mut central, 0);
        u32le(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
        count += 1;
    }
    let entries: u16 = small(count)?;
    let start: u32 = small(out.len())?;
    let len: u32 = small(central.len())?;
    out.extend_from_slice(&central);
    small::<u32>(out.len())?;
    u32le(&mut out, 0x0605_4b50);
    u16le(&mut out, 0);
    u16le(&mut out, 0);
    u16le(&mut out, entries);
    u16le(&mut out, entries);
    u32le(&mut out, len);
    u32le(&mut out, start);
    u16le(&mut out, 0);
    Ok(out)
}
