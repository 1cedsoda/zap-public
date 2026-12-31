use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;

use super::*;

/// An archive as programs write it: each file with its header, then the list.
fn archive(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (path, data, is_packed) in files {
        let packed = if *is_packed {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        } else {
            data.to_vec()
        };
        let at = out.len() as u32;
        let method = if *is_packed { 8_u16 } else { 0 };
        let mut about = Vec::new();
        about.extend([20, 0, 0, 0]);
        about.extend(method.to_le_bytes());
        about.extend([0; 8]);
        about.extend((packed.len() as u32).to_le_bytes());
        about.extend((data.len() as u32).to_le_bytes());
        about.extend((path.len() as u16).to_le_bytes());
        about.extend([0; 2]);
        out.extend(b"PK\x03\x04");
        out.extend(&about);
        out.extend(path.as_bytes());
        out.extend(&packed);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&about);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(path.as_bytes());
    }
    let start = out.len() as u32;
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

#[test]
fn an_archive_has_its_files_without_those_of_the_system() {
    let long = b"(pad 1) ".repeat(500);
    let data = archive(&[
        ("part/a.kicad_sym", b"symbol", false),
        ("part/b.kicad_mod", &long, true),
        ("part/", b"", false),
        ("__MACOSX/part/a.kicad_sym", b"x", false),
        ("part/.DS_Store", b"x", false),
    ]);
    assert!(is_zip(&data));
    let found = files(&data).unwrap();
    let names: Vec<&str> = found.keys().map(String::as_str).collect();
    assert_eq!(names, ["part/a.kicad_sym", "part/b.kicad_mod"]);
    assert_eq!(found["part/a.kicad_sym"], b"symbol");
    assert_eq!(found["part/b.kicad_mod"], long);
}

#[test]
fn a_broken_archive_is_an_error() {
    let data = archive(&[("a", &b"text ".repeat(100), true)]);
    // Of the length of the comment, which is last, nothing depends.
    for end in 0..data.len() - 2 {
        assert!(files(&data[..end]).is_err(), "{end}");
    }
    let mut locked = data.clone();
    let list = locked.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    locked[list + 8] = 1;
    assert!(files(&locked).unwrap_err().to_string().contains("password"));
}
