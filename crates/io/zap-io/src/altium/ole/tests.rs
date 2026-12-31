use super::*;

const SECTOR: usize = 512;

fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn sectors(bytes: usize) -> u32 {
    bytes.div_ceil(SECTOR).try_into().unwrap()
}

/// (name, kind, right, child, start, size)
type Entry_ = (String, u8, u32, u32, u32, u32);

struct Directory {
    entries: Vec<Entry_>,
    /// The path of each storage, its entry and the last entry in it.
    storages: Vec<(String, usize, Option<usize>)>,
}

impl Directory {
    fn put(&mut self, parent: &str, entry: Entry_) -> usize {
        let index = self.entries.len();
        self.entries.push(entry);
        let of = self.storages.iter_mut().find(|(path, ..)| path == parent);
        let (_, storage, last) = of.unwrap();
        match last.replace(index) {
            Some(before) => self.entries[before].2 = index as u32,
            None => self.entries[*storage].3 = index as u32,
        }
        index
    }

    /// The path of the storage of these names, made where it is not there.
    fn storage(&mut self, folders: &str) -> String {
        let mut parent = String::new();
        for folder in folders.split('/').filter(|f| !f.is_empty()) {
            let own = format!("{parent}/{folder}");
            if !self.storages.iter().any(|(path, ..)| *path == own) {
                let index = self.put(&parent, (folder.into(), 1, NONE, NONE, 0, 0));
                self.storages.push((own.clone(), index, None));
            }
            parent = own;
        }
        parent
    }
}

/// A compound file of `streams`, each in storages or in none: `Nets6/Data`. Streams under 4096 bytes are in the mini
/// stream, as Altium writes them.
pub(crate) fn compound(streams: &[(&str, &[u8])]) -> Vec<u8> {
    let mut data: Vec<u8> = Vec::new();
    let mut fat: Vec<u32> = Vec::new();
    let mut add = |bytes: &[u8]| -> u32 {
        let start = fat.len() as u32;
        let count = sectors(bytes.len());
        fat.extend((1..=count).map(|n| if n == count { 0xFFFF_FFFE } else { start + n }));
        data.extend_from_slice(bytes);
        data.resize(fat.len() * SECTOR, 0);
        if count == 0 { 0xFFFF_FFFE } else { start }
    };
    let (mut mini, mut mini_fat): (Vec<u8>, Vec<u32>) = (Vec::new(), Vec::new());
    let mut directory = Directory {
        entries: vec![("Root Entry".into(), 5, NONE, NONE, 0, 0)],
        storages: vec![(String::new(), 0, None)],
    };
    for (path, bytes) in streams {
        let start = if bytes.len() < 4096 {
            let start = mini_fat.len() as u32;
            let count = bytes.len().div_ceil(64) as u32;
            mini_fat.extend((1..=count).map(|n| if n == count { 0xFFFF_FFFE } else { start + n }));
            mini.extend_from_slice(bytes);
            mini.resize(mini_fat.len() * 64, 0);
            start
        } else {
            add(bytes)
        };
        let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
        let parent = directory.storage(folders);
        directory.put(&parent, (name.into(), 2, NONE, NONE, start, bytes.len() as u32));
    }
    let mut entries = directory.entries;
    entries[0].5 = mini.len() as u32;
    entries[0].4 = add(&mini);
    let mini_table: Vec<u8> = mini_fat.iter().flat_map(|n| n.to_le_bytes()).collect();
    let mut mini_table = mini_table;
    mini_table.resize(mini_table.len().next_multiple_of(SECTOR), 0xFF);
    let mini_start = add(&mini_table);
    let mut directory = Vec::new();
    for (name, kind, right, child, start, size) in &entries {
        let mut entry = vec![0; ENTRY];
        let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        entry[..units.len()].copy_from_slice(&units);
        entry[64] = units.len() as u8 + 2;
        entry[66] = *kind;
        put(&mut entry, 68, NONE);
        put(&mut entry, 72, *right);
        put(&mut entry, 76, *child);
        put(&mut entry, 116, *start);
        put(&mut entry, 120, *size);
        directory.extend(entry);
    }
    let directory_start = add(&directory);
    // The table that says where the tables are holds itself.
    let mut tables = 1;
    while (fat.len() + tables).div_ceil(SECTOR / 4) > tables {
        tables += 1;
    }
    let table_start = fat.len();
    fat.extend(vec![0xFFFF_FFFD; tables]);
    let mut header = vec![0; SECTOR];
    header[..8].copy_from_slice(&MAGIC);
    header[24] = 0x3E;
    header[26] = 3;
    header[28..30].copy_from_slice(&[0xFE, 0xFF]);
    header[30] = 9;
    header[32] = 6;
    put(&mut header, 44, tables as u32);
    put(&mut header, 48, directory_start);
    put(&mut header, 56, 4096);
    put(&mut header, 60, mini_start);
    put(&mut header, 68, 0xFFFF_FFFE);
    header[76..].fill(0xFF);
    for n in 0..tables {
        put(&mut header, 76 + 4 * n, (table_start + n) as u32);
    }
    let mut table: Vec<u8> = fat.iter().flat_map(|n| n.to_le_bytes()).collect();
    table.resize(tables * SECTOR, 0xFF);
    [header, data, table].concat()
}

#[test]
fn streams_are_found_by_their_path() {
    let large: Vec<u8> = (0..10_000u32).map(|n| n as u8).collect();
    let bytes = compound(&[
        ("FileHeader", b"head"),
        ("Nets6/Header", b"\x01\0\0\0"),
        ("Nets6/Data", &large),
        ("Empty/Data", b""),
        ("Vias6/Data", &large[..100]),
    ]);
    let file = Compound::open(&bytes).unwrap();
    assert_eq!(file.stream(&["FileHeader"]).unwrap(), b"head");
    assert_eq!(file.stream(&["nets6", "data"]).unwrap(), large);
    assert_eq!(file.stream(&["Vias6", "Data"]).unwrap(), &large[..100]);
    assert_eq!(file.stream(&["Empty", "Data"]).unwrap(), b"");
    assert!(file.has_storage("Nets6") && !file.has_storage("FileHeader"));
    assert_eq!(file.stream(&["Data"]), None);
}

#[test]
fn damaged_files_end() {
    let good = compound(&[("FileHeader", &[7; 5_000]), ("A/Data", b"abc")]);
    assert!(Compound::open(b"PK\x03\x04").is_err());
    for cut in (0..good.len()).step_by(97) {
        if let Ok(file) = Compound::open(&good[..cut]) {
            file.stream(&["FileHeader"]);
        }
    }
    // Every byte of the tables and the header changed in turn: no panic and no endless loop.
    for at in (0..good.len()).step_by(13) {
        for value in [0, 1, 0xFF] {
            let mut bad = good.clone();
            bad[at] = value;
            if let Ok(file) = Compound::open(&bad) {
                file.stream(&["FileHeader"]);
                file.stream(&["A", "Data"]);
            }
        }
    }
}
