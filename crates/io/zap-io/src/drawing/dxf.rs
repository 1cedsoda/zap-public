//! DXF, as text and as binary: the entities of the model space with blocks resolved.
//!
//! Read are LINE, CIRCLE, ARC, ELLIPSE, LWPOLYLINE, POLYLINE (bulges, widths), SPLINE, SOLID, TRACE, 3DFACE, solid HATCH and
//! INSERT (scales, rotation, arrays, nesting). Objects that lie in a tilted plane are seen from above. Everything else
//! is counted in the notes.

mod entity;
mod groups;

use std::collections::BTreeMap;

use zap_geom::drawing::{Affine, Drawing, DrawingError, Format, Layer, Mark};

use self::entity::{Entity, Insert, Kind};
use self::groups::Groups;
use super::{Budget, Notes, unreadable};

/// Blocks inside blocks deeper than this are a circle, or as good as one.
const DEPTH: usize = 32;

pub(super) fn is_dxf(bytes: &[u8]) -> bool {
    if groups::is_binary(bytes) {
        return true;
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    // A group code alone on the first line that holds something.
    let first = bytes
        .split(|b| *b == b'\n')
        .map(<[u8]>::trim_ascii)
        .find(|l| !l.is_empty());
    matches!(first, Some(b"0" | b"999" | b"00" | b"000"))
}

struct Block {
    name: String,
    base: (f64, f64),
    entities: Vec<Entity>,
}

/// The layers of the file, found without regard to case.
#[derive(Default)]
struct Layers {
    list: Vec<Layer>,
    frozen: Vec<bool>,
    by_name: BTreeMap<String, u32>,
}

impl Layers {
    fn get(&mut self, name: &str) -> u32 {
        *self.by_name.entry(name.to_lowercase()).or_insert_with(|| {
            self.list.push(Layer {
                name: name.to_owned(),
                label: None,
                shown: true,
                group: true,
            });
            self.frozen.push(false);
            self.list.len() as u32 - 1
        })
    }
}

pub fn read(bytes: &[u8]) -> Result<Drawing, DrawingError> {
    let decoded;
    let mut groups = if groups::is_binary(bytes) {
        Groups::binary(bytes)
    } else {
        decoded = groups::decoded(bytes);
        Groups::text(&decoded)
    };
    let mut layers = Layers::default();
    let mut notes = Notes::default();
    let (mut unit, mut metric) = (None, None);
    let mut blocks: Vec<Block> = Vec::new();
    let mut entities = Vec::new();
    loop {
        let group = groups.next()?;
        match (group.code, group.text()) {
            (0, "SECTION") => {}
            (0, "EOF") => break,
            // Comments and leftovers between the sections.
            _ => continue,
        }
        let name = groups.next()?;
        match name.text() {
            "HEADER" => header(&mut groups, &mut unit, &mut metric)?,
            "TABLES" => tables(&mut groups, &mut layers)?,
            "BLOCKS" => read_blocks(&mut groups, &mut blocks, &mut layers, &mut notes)?,
            "ENTITIES" => entities.extend(entity::list(&mut groups, "ENDSEC", &mut layers, &mut notes)?),
            _ => while !groups.next()?.is(0, "ENDSEC") {},
        }
    }
    let (unit, unit_note) = match (unit, metric) {
        (Some(code), _) if code != 0 => {
            let unknown =
                || format!("the file has the unknown unit number {code}; it is read as millimetres");
            let known = nanometres(code);
            (known, known.is_none().then(unknown))
        }
        // The setting picks hatch patterns; it hints at the unit, no more.
        (_, Some(0)) => {
            let note = "the file names no unit; it is read as inches, by its measurement setting";
            (Some(25.4e6), Some(note.to_owned()))
        }
        _ => {
            let note = "the file names no unit; it is read as millimetres";
            (None, Some(note.to_owned()))
        }
    };

    let mut by_name = BTreeMap::new();
    for (i, block) in blocks.iter().enumerate() {
        by_name.entry(block.name.to_lowercase()).or_insert(i);
    }
    let mut unfold = Unfold {
        blocks: &blocks,
        by_name: &by_name,
        frozen: &layers.frozen,
        budget: Budget::new(),
        notes: &mut notes,
        out: Vec::new(),
    };
    unfold.all(&entities, &Affine::IDENTITY, None, 0)?;
    let marks = std::mem::take(&mut unfold.out);
    // Blocks on their own are for whoever asks for one; they do not make a drawing too large.
    unfold.budget = Budget::new();
    let mut named = Vec::new();
    for block in blocks.iter().filter(|b| !b.name.starts_with('*')) {
        let own = Affine::translate(-block.base.0, -block.base.1);
        if unfold.all(&block.entities, &own, None, 1).is_err() {
            unfold
                .notes
                .add("blocks that are too large to be read on their own");
            break;
        }
        named.push((block.name.clone(), std::mem::take(&mut unfold.out)));
    }
    Ok(Drawing {
        format: Format::Dxf,
        unit,
        unit_note,

        layers: layers.list,
        marks,
        blocks: named,
        notes: notes.list(),
        places: Vec::new(),
    })
}

/// The nanometres of a unit by its number in `$INSUNITS`.
fn nanometres(code: i64) -> Option<f64> {
    Some(match code {
        1 => 25.4e6,
        2 => 304.8e6,
        3 => 1_609_344e6,
        4 => 1e6,
        5 => 1e7,
        6 => 1e9,
        7 => 1e12,
        8 => 25.4,
        9 => 25.4e3,
        10 => 914.4e6,
        11 => 0.1,
        12 => 1.0,
        13 => 1e3,
        14 => 1e8,
        15 => 1e10,
        16 => 1e11,
        21 => 1200.0 / 3937.0 * 1e9,
        _ => return None,
    })
}

fn header(
    groups: &mut Groups<'_>,
    unit: &mut Option<i64>,
    metric: &mut Option<i64>,
) -> Result<(), DrawingError> {
    let mut variable = String::new();
    loop {
        let group = groups.next()?;
        match group.code {
            0 if group.text() == "ENDSEC" => return Ok(()),
            9 => variable = group.text().to_owned(),
            70 if variable == "$INSUNITS" => *unit = Some(group.int()?),
            70 if variable == "$MEASUREMENT" => *metric = Some(group.int()?),
            _ => {}
        }
    }
}

fn tables(groups: &mut Groups<'_>, layers: &mut Layers) -> Result<(), DrawingError> {
    let mut group = groups.next()?;
    loop {
        if group.is(0, "ENDSEC") {
            return Ok(());
        }
        if !group.is(0, "LAYER") {
            group = groups.next()?;
            continue;
        }
        let (mut name, mut off, mut frozen) = (None, false, false);
        loop {
            group = groups.next()?;
            match group.code {
                0 => break,
                2 => name = Some(group.text().to_owned()),
                62 => off = group.int()? < 0,
                70 => frozen = group.int()? & 1 != 0,
                _ => {}
            }
        }
        if let Some(name) = name {
            let at = layers.get(&name) as usize;
            layers.list[at].shown = !off && !frozen;
            layers.frozen[at] = frozen;
        }
    }
}

fn read_blocks(
    groups: &mut Groups<'_>,
    blocks: &mut Vec<Block>,
    layers: &mut Layers,
    notes: &mut Notes,
) -> Result<(), DrawingError> {
    loop {
        let group = groups.next()?;
        if group.is(0, "ENDSEC") {
            return Ok(());
        }
        if !group.is(0, "BLOCK") {
            continue;
        }
        let (mut name, mut base) = (String::new(), (0.0, 0.0));
        while groups.peek()?.code != 0 {
            let group = groups.next()?;
            match group.code {
                2 => name = group.text().to_owned(),
                10 => base.0 = group.real()?,
                20 => base.1 = group.real()?,
                _ => {}
            }
        }
        let entities = entity::list(groups, "ENDBLK", layers, notes)?;
        blocks.push(Block { name, base, entities });
    }
}

struct Unfold<'d> {
    blocks: &'d [Block],
    by_name: &'d BTreeMap<String, usize>,
    frozen: &'d [bool],
    budget: Budget,
    notes: &'d mut Notes,
    out: Vec<Mark>,
}

impl Unfold<'_> {
    /// `around` is the layer of the insert: what a block draws on layer 0 is on that one.
    fn all(
        &mut self,
        entities: &[Entity],
        place: &Affine,
        around: Option<u32>,
        depth: usize,
    ) -> Result<(), DrawingError> {
        for entity in entities {
            let layer = match around {
                Some(around) if entity.on_zero => around,
                _ => entity.layer,
            };
            match &entity.kind {
                Kind::Mark { paths, fill, width } => {
                    let mark = Mark {
                        layers: vec![layer],
                        paths: paths.iter().map(|p| p.map(place)).collect(),
                        fill: *fill,
                        pen: width.map(|w| entity::pen(w * place.factor())),
                    };
                    self.budget.mark(&mark)?;
                    self.out.push(mark);
                }
                Kind::Insert(insert) => self.insert(insert, place, layer, depth)?,
            }
        }
        Ok(())
    }

    fn insert(
        &mut self,
        insert: &Insert,
        place: &Affine,
        layer: u32,
        depth: usize,
    ) -> Result<(), DrawingError> {
        if self.frozen.get(layer as usize).copied().unwrap_or(false) {
            return Ok(());
        }
        let Some(at) = self.by_name.get(&insert.block.to_lowercase()) else {
            self.notes
                .add(format!("the block `{}` is not in the file", insert.block));
            return Ok(());
        };
        if depth >= DEPTH {
            self.notes
                .add(format!("the block `{}` contains itself", insert.block));
            return Ok(());
        }
        let blocks = self.blocks;
        let block = &blocks[*at];
        for row in 0..insert.rows {
            for column in 0..insert.columns {
                self.budget.take(1)?;
                let step = (
                    f64::from(column) * insert.spacing.0,
                    f64::from(row) * insert.spacing.1,
                );
                let own = Affine::translate(-block.base.0, -block.base.1)
                    .then(&Affine::new(insert.scale.0, 0.0, 0.0, insert.scale.1, 0.0, 0.0))
                    .then(&Affine::translate(step.0, step.1))
                    .then(&insert.place)
                    .then(place);
                if !own.is_finite() {
                    return Err(unreadable(format!("the block `{}` has no size", insert.block)));
                }
                self.all(&block.entities, &own, Some(layer), depth + 1)?;
            }
        }
        Ok(())
    }
}
