//! Large messages for a client that said [`Hello::packed`](crate::Hello::packed): zlib streams, one after the other without
//! anything between. The first is the JSON of the message, of a snapshot with no scenes in it and of
//! [`ServerMessage::Solids`] with no solids; each further one is the JSON of one of those. That each is a stream of its own
//! lets a server keep them packed, and a client never holds the whole text.
//!
//! They come in binary frames of at most [`PIECE`] bytes, cut anywhere, and an empty binary frame ends the message
//! ([`Pieces`]). A server that has slept reads its memory from disk page by page: with small frames it touches what it
//! kept once, and no copy of it.

use std::io::{BufWriter, Read, Write};
use std::sync::Arc;

use flate2::Compression;
use flate2::bufread::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde::ser::Error;

use crate::{ProtocolError, ServerMessage};

const LEVEL: Compression = Compression::new(6);
/// The longest binary frame a server sends.
pub const PIECE: usize = 1 << 16;

/// The binary frames of a connection, put together.
#[derive(Debug, Default)]
pub struct Pieces(Vec<u8>);

impl Pieces {
    /// Takes the next binary frame; the message, when it was the last of one.
    pub fn take(&mut self, frame: &[u8]) -> Option<Result<ServerMessage, ProtocolError>> {
        if frame.is_empty() {
            return Some(decode(&std::mem::take(&mut self.0)));
        }
        self.0.extend_from_slice(frame);
        None
    }
}

/// One stream of a packed message.
pub fn stream<T: Serialize>(value: &T) -> Result<Vec<u8>, ProtocolError> {
    // The serializer writes a few bytes at a time, and each write to the encoder has a price.
    let mut out = BufWriter::with_capacity(1 << 16, ZlibEncoder::new(Vec::new(), LEVEL));
    serde_json::to_writer(&mut out, value).map_err(|e| ProtocolError::json(e))?;
    let done = out
        .flush()
        .and_then(|()| out.into_inner().map_err(|e| e.into_error())?.finish());
    done.map_err(|e| ProtocolError::json(serde_json::Error::custom(e)))
}

/// The stream of a message that is encoded already.
pub fn deflate(text: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    let mut out = ZlibEncoder::new(Vec::new(), Compression::fast());
    let done = out.write_all(text).and_then(|()| out.finish());
    done.map_err(|e| ProtocolError::json(serde_json::Error::custom(e)))
}
/// The message in these streams.
pub fn decode(mut frame: &[u8]) -> Result<ServerMessage, ProtocolError> {
    let mut message = read(&mut frame)?;
    match &mut message {
        ServerMessage::Snapshot { snapshot, .. } => rest(frame, &mut snapshot.scenes)?,
        ServerMessage::Solids { solids, .. } => rest(frame, solids)?,
        _ => {}
    }
    Ok(message)
}

fn rest<T: DeserializeOwned>(mut frame: &[u8], to: &mut Vec<Arc<T>>) -> Result<(), ProtocolError> {
    while !frame.is_empty() {
        to.push(Arc::new(read(&mut frame)?));
    }
    Ok(())
}

fn read<T: DeserializeOwned>(frame: &mut &[u8]) -> Result<T, ProtocolError> {
    let mut text = Vec::new();
    ZlibDecoder::new(frame)
        .read_to_end(&mut text)
        .map_err(|e| ProtocolError::json(serde_json::Error::custom(e)))?;
    serde_json::from_slice(&text).map_err(|e| ProtocolError::json(e))
}
