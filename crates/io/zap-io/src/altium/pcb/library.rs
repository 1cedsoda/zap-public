//! A library of footprints (`.PcbLib`). Each is a board of its own here, with the footprint as its only component at the
//! origin. The streams are those that AltiumSharp (MIT) reads.

use std::collections::BTreeMap;

use crate::altium::error::AltiumError;
use crate::altium::ole::Compound;
use crate::altium::pcb::{
    ARC, BODY, Board, Component, FILL, Model, PAD, Parser, Purpose, REGION, TEXT, TRACK, VIA, models,
    purposes,
};
use crate::altium::record::{Reader, Record};
use crate::altium::sch::At;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Footprint {
    pub name: String,
    pub description: String,
    pub board: Board,
    /// The place of each pad among all figures, from one, as [`super::Region::pad`] counts.
    pub places: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Library {
    pub footprints: Vec<Footprint>,
    pub models: Vec<Model>,
    /// The names of footprints that are listed and cannot be read.
    pub unread: Vec<String>,
}

/// The storage of a definition that the file does not name one for: a storage cannot have every name.
pub(crate) fn storage_name(name: &str) -> String {
    let name = name.chars().take(31);
    name.map(|c| {
        if matches!(c, '/' | '\\' | ':' | '!') {
            '_'
        } else {
            c
        }
    })
    .collect()
}

impl Library {
    pub fn parse(bytes: &[u8]) -> Result<Library, AltiumError> {
        let file = Compound::open(bytes)?;
        let data = file.stream(&["Library", "Data"]);
        let data = data.ok_or_else(|| AltiumError::format("a library of footprints".to_owned()))?;
        let mut reader = Reader::new("Library", &data);
        let purposes = purposes(&Record::parse(reader.block()?.0));
        let mut out = Library {
            models: models(&file, &["Library", "Models"])?,
            ..Library::default()
        };
        let known: Vec<Model> = out.models.iter().map(Model::unloaded).collect();
        let keys = keys(&file.stream(&["SectionKeys"]).unwrap_or_default())?;
        for _ in 0..reader.u32()? {
            let name = reader.block()?.short_text();
            let storage = keys.get(&name).cloned().unwrap_or_else(|| storage_name(&name));
            match footprint(&file, &storage, &purposes, &known) {
                Ok(found) => out.footprints.push(Footprint {
                    name: if found.name.is_empty() { name } else { found.name },
                    ..found
                }),
                Err(_) => out.unread.push(name),
            }
        }
        Ok(out)
    }
}

/// The storages of names that no storage can have.
fn keys(bytes: &[u8]) -> Result<BTreeMap<String, String>, AltiumError> {
    let mut out = BTreeMap::new();
    if bytes.is_empty() {
        return Ok(out);
    }
    let mut reader = Reader::new("SectionKeys", bytes);
    for _ in 0..reader.u32()? {
        let name = reader.block()?;
        // Some older files end it with a zero instead of beginning it with its length.
        let is_counted = name.u8(0).is_some_and(|n| usize::from(n) + 1 == name.0.len());
        let name = match name.0.strip_suffix(b"\0") {
            Some(text) if !is_counted => crate::altium::record::decode(text),
            _ => name.short_text(),
        };
        out.insert(name, reader.block()?.short_text());
    }
    Ok(out)
}

fn footprint(
    file: &Compound,
    storage: &str,
    purposes: &BTreeMap<u8, Purpose>,
    models: &[Model],
) -> Result<Footprint, AltiumError> {
    let stream = |name: &str| file.stream(&[storage, name]).unwrap_or_default();
    let record = |name: &str| -> Result<Record, AltiumError> {
        let records = Reader::new(name, &stream(name)).records(0)?;
        Ok(records.into_iter().next().unwrap_or_default())
    };
    let about = record("Parameters")?;
    let wide = record("WideStrings")?;
    let wide = (0u32..).map_while(|n| {
        let numbers = wide.get(&format!("ENCODEDTEXT{n}"))?.split(',');
        let units: Vec<u16> = numbers.filter_map(|u| u.trim().parse().ok()).collect();
        Some((n, String::from_utf16_lossy(&units)))
    });
    let wide = wide.collect();
    let mut board = Board {
        purposes: purposes.clone(),
        models: models.to_vec(),
        components: vec![Component {
            designator: String::new(),
            pattern: about.text("PATTERN").to_owned(),
            at: At::default(),
            bottom: false,
            angle: zap_base::num::Angle::ZERO,
            unique: String::new(),
            net_tie: false,
        }],
        ..Board::default()
    };
    let parser = Parser {
        file,
        origin: At::default(),
        is_library: true,
    };
    let data = stream("Data");
    let mut reader = Reader::new(storage, &data);
    reader.block()?;
    let mut places = Vec::new();
    let kinds = [ARC, PAD, VIA, TRACK, TEXT, FILL, REGION, BODY];
    Parser::figures(reader, &kinds, |found| {
        if found.1 == PAD {
            places.push(found.0 + 1);
        }
        board.figure(&parser, found, &wide);
    })?;
    board.adopt();
    Ok(Footprint {
        name: about.text("PATTERN").to_owned(),
        description: about.text("DESCRIPTION").trim().to_owned(),
        board,
        places,
    })
}

impl Model {
    /// It by its name alone.
    fn unloaded(&self) -> Model {
        Model {
            data: Vec::new(),
            ..self.clone()
        }
    }
}

impl Board {
    /// Makes every figure one of the only component.
    fn adopt(&mut self) {
        let figures = (self.tracks.iter_mut().map(|f| &mut f.common))
            .chain(self.arcs.iter_mut().map(|f| &mut f.common))
            .chain(self.fills.iter_mut().map(|f| &mut f.common))
            .chain(self.vias.iter_mut().map(|f| &mut f.common))
            .chain(self.pads.iter_mut().map(|f| &mut f.common))
            .chain(self.regions.iter_mut().map(|f| &mut f.common))
            .chain(self.texts.iter_mut().map(|f| &mut f.common));
        for common in figures {
            common.component = Some(0);
        }
        for body in &mut self.bodies {
            body.component = Some(0);
        }
    }
}
