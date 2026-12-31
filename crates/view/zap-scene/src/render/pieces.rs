//! The triangles of a layer lie on the GPU in pieces of some dozen runs of items. Where one part leaves a layer of fifty
//! thousand tracks, its piece is made and uploaded anew, not the layer: that took a second at every start of a drag.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::{Item, Layer, PickId};
use wgpu::util::DeviceExt;

use crate::render::RenderError;
use crate::render::tess::FlatGeometry;

pub(crate) type Run = Arc<Vec<Item>>;

/// A run of this many items is a piece of its own.
const LARGE: usize = 512;
/// One run in `1 << CUTS` starts a piece.
const CUTS: u32 = 5;

/// Some runs of a layer, one after the other, as triangles on the GPU.
#[derive(Debug)]
pub(crate) struct Piece {
    runs: Vec<Run>,
    pub picks: BTreeSet<PickId>,
    /// How many items the runs have.
    pub count: usize,
    /// Items the tessellator failed on, counted from the start of the piece.
    pub skipped: Vec<usize>,
    /// Vertices, indices and the number of indices; `None` when there is nothing to draw.
    pub geometry: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
}

/// A piece a layer is to have.
pub(crate) enum Wanted<'a> {
    Kept(Arc<Piece>),
    Missing {
        runs: &'a [Run],
        picks: BTreeSet<PickId>,
    },
}

impl Wanted<'_> {
    pub fn picks(&self) -> &BTreeSet<PickId> {
        match self {
            Wanted::Kept(piece) => &piece.picks,
            Wanted::Missing { picks, .. } => picks,
        }
    }
}

/// The pieces of `layer`, those of `before` where they are the same.
pub(crate) fn wanted<'a>(layer: &'a Layer, before: &[Arc<Piece>]) -> Vec<Wanted<'a>> {
    let mut known: BTreeMap<Option<PickId>, Vec<&Arc<Piece>>> = BTreeMap::new();
    for piece in before {
        known.entry(first_pick(&piece.runs)).or_default().push(piece);
    }
    cut(layer.items.runs())
        .into_iter()
        .map(|runs| {
            let same = known.get(&first_pick(runs)).into_iter().flatten();
            match same.into_iter().find(|piece| piece.runs == runs) {
                Some(piece) => Wanted::Kept(Arc::clone(piece)),
                None => Wanted::Missing {
                    runs,
                    picks: runs.iter().filter_map(pick_of).collect(),
                },
            }
        })
        .collect()
}

/// Whether a piece starts at a run depends on it and the one before alone, so a run that comes or goes changes only the
/// pieces next to it. Pieces of a fixed number of runs would all shift.
fn cut(runs: &[Run]) -> Vec<&[Run]> {
    let is_large = |run: &Run| run.len() >= LARGE;
    let starts = |run: &Run| {
        let mixed = pick_of(run).map(|pick| pick.0.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        is_large(run) || mixed.is_some_and(|m| m >> (u64::BITS - CUTS) == 0)
    };
    runs.chunk_by(|a, b| !is_large(a) && !starts(b)).collect()
}

fn pick_of(run: &Run) -> Option<PickId> {
    run.first().and_then(|item| item.pick)
}

fn first_pick(runs: &[Run]) -> Option<PickId> {
    runs.first().and_then(pick_of)
}

impl Piece {
    pub fn upload(
        device: &wgpu::Device,
        runs: &[Run],
        picks: BTreeSet<PickId>,
        made: FlatGeometry,
    ) -> Result<Piece, RenderError> {
        let Ok(index_count) = u32::try_from(made.indices.len()) else {
            return Err(RenderError::too_large());
        };
        let (vertices, indices) = (made.vertex_bytes(), made.index_bytes());
        let most = device.limits().max_buffer_size;
        if [&vertices, &indices]
            .iter()
            .any(|bytes| bytes.len() as u64 > most)
        {
            return Err(RenderError::too_large());
        }
        let geometry = (index_count > 0).then(|| {
            let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("zap-scene layer vertices"),
                contents: &vertices,
                usage: wgpu::BufferUsages::VERTEX,
            });
            let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("zap-scene layer indices"),
                contents: &indices,
                usage: wgpu::BufferUsages::INDEX,
            });
            (vertices, indices, index_count)
        });
        Ok(Piece {
            runs: runs.to_vec(),
            picks,
            count: runs.iter().map(|run| run.len()).sum(),
            skipped: made.skipped,
            geometry,
        })
    }
}

#[cfg(test)]
mod tests;
