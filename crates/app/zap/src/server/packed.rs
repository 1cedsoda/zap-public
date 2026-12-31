//! The scenes as they go to a client that reads packed messages ([`zap_protocol::packed`]), kept while the session
//! shows them. A sandbox that comes back from a pause reads its memory from disk on first use: the packed scenes of a
//! large board are a fraction of what drawing or encoding them would touch (docs 11, "Performance", resume).

use std::any::Any;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use axum::body::Bytes;
use serde::Serialize;
use zap_protocol::packed::{PIECE, deflate, stream};
use zap_protocol::{ProtocolError, ServerMessage};

/// Text shorter than this goes as it is.
const LONG: usize = 1 << 16;
/// Threads that read ahead.
const READERS: usize = 16;
const PAGE: usize = 4096;

/// Has `pieces` read ahead of who sends them, if they are many. In a sandbox that slept every page of memory is fetched
/// when it is first touched: one reader got 8 to 13 MB/s, 16 at a time 35 to 61. In memory
/// that is there it takes no time worth a question.
fn read_ahead(pieces: &[Bytes]) {
    if pieces.len() < 2 * READERS {
        return;
    }
    let (pieces, next) = (Arc::new(pieces.to_vec()), Arc::new(AtomicUsize::new(0)));
    for _ in 0..READERS {
        let (pieces, next) = (Arc::clone(&pieces), Arc::clone(&next));
        // Without the thread the sender fetches the pages itself.
        let _ = std::thread::Builder::new()
            .name("zap-read-ahead".to_owned())
            .spawn(move || {
                while let Some(piece) = pieces.get(next.fetch_add(1, Ordering::Relaxed)) {
                    std::hint::black_box(piece.iter().step_by(PAGE).fold(0u8, |sum, byte| sum ^ byte));
                }
            });
    }
}
/// `Weak`: a scene that is no longer shown goes, and its packed form with it at the next look.
type Kept = Vec<(Weak<dyn Any + Send + Sync>, Bytes)>;

/// The frames of a message.
#[derive(Debug)]
pub enum Frames {
    Text(String),
    Binary(Vec<Bytes>),
}

#[derive(Clone, Debug, Default)]
pub struct Packed(Arc<Mutex<Kept>>);

impl Packed {
    /// `part` (a scene, or its solids) packed, from before if it was.
    pub fn stream<T: Serialize + Send + Sync + 'static>(
        &self,
        part: &Arc<T>,
    ) -> Result<Bytes, ProtocolError> {
        if let Some(known) = self.known(Arc::as_ptr(part).cast()) {
            return Ok(known);
        }
        let packed: Bytes = stream(&**part)?.into();
        let of: Arc<dyn Any + Send + Sync> = Arc::clone(part) as _;
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.push((Arc::downgrade(&of), packed.clone()));
        Ok(packed)
    }

    fn known(&self, part: *const ()) -> Option<Bytes> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|(of, _)| of.strong_count() > 0);
        kept.iter()
            .find(|(of, _)| std::ptr::eq(of.as_ptr().cast(), part))
            .map(|(_, packed)| packed.clone())
    }

    /// `message` for a client that reads packed ones: its scenes and what else is long in binary frames.
    pub fn frames(&self, mut message: ServerMessage) -> Result<Frames, ProtocolError> {
        let parts = match &mut message {
            ServerMessage::Snapshot { snapshot, .. } => self.streams(std::mem::take(&mut snapshot.scenes))?,
            ServerMessage::Solids { solids, .. } => self.streams(std::mem::take(solids))?,
            _ => {
                let text = zap_protocol::encode(&message)?;
                if text.len() < LONG {
                    return Ok(Frames::Text(text));
                }
                return Ok(Frames::Binary(pieces(&[deflate(text.as_bytes())?.into()])));
            }
        };
        let mut streams = vec![Bytes::from(stream(&message)?)];
        streams.extend(parts);
        Ok(Frames::Binary(pieces(&streams)))
    }

    fn streams<T: Serialize + Send + Sync + 'static>(
        &self,
        parts: Vec<Arc<T>>,
    ) -> Result<Vec<Bytes>, ProtocolError> {
        parts.iter().map(|part| self.stream(part)).collect()
    }
}

fn pieces(streams: &[Bytes]) -> Vec<Bytes> {
    let pieces = streams.iter().flat_map(|stream| {
        let starts = (0..stream.len()).step_by(PIECE);
        starts.map(|start| stream.slice(start..stream.len().min(start + PIECE)))
    });
    let pieces: Vec<Bytes> = pieces.chain([Bytes::new()]).collect();
    read_ahead(&pieces);
    pieces
}

#[cfg(test)]
mod tests {
    use zap_base::color::Rgba;
    use zap_protocol::scene::{SceneSnapshot, ViewKey};
    use zap_scene::Scene;

    use super::*;

    #[test]
    fn a_scene_is_packed_once_and_forgotten_with_its_last_owner() {
        let packed = Packed::default();
        let scene = || SceneSnapshot::new(ViewKey::Board, &Scene::new(Rgba::WHITE), Vec::new(), Vec::new());
        let mut shown = Arc::new(scene());
        let first = packed.stream(&shown).unwrap();
        assert_eq!(first.as_ptr(), packed.stream(&shown).unwrap().as_ptr());

        // Changed in place by its only owner: it is another scene for whoever packs it.
        Arc::make_mut(&mut shown).view = ViewKey::root_sheet();
        assert_ne!(first, packed.stream(&shown).unwrap());

        drop(shown);
        let _ = packed.stream(&Arc::new(scene())).unwrap();
        assert_eq!(packed.0.lock().unwrap().len(), 1);
    }
}
