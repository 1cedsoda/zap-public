//! A connection that takes large writes at once.
//!
//! tungstenite keeps a message in one buffer and, after every write, moves all that is left to its front. A socket takes
//! some hundred kilobytes at a time, so the first view of a board of 5,000 parts (100 MB) was moved hundreds of times: a
//! second and more, and the longer the slower the client reads. Here a write is taken in [`PIECE`]s and leaves from a
//! queue that nothing is moved in.

use std::io::{IoSlice, Result};
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// The most that waits here, and so what a connection takes of memory beyond the message itself.
const PIECE: usize = 16 << 20;
/// What a socket takes in one write or two goes straight to it.
const SMALL: usize = 256 << 10;

#[derive(Debug)]
pub struct Queued<S> {
    inner: S,
    queue: Vec<u8>,
    /// How much of `queue` is sent.
    sent: usize,
}

impl<S: AsyncWrite + Unpin> Queued<S> {
    pub fn new(inner: S) -> Queued<S> {
        Queued {
            inner,
            queue: Vec::new(),
            sent: 0,
        }
    }

    /// Ready once nothing waits.
    fn poll_send(&mut self, cx: &mut Context<'_>) -> Poll<Result<()>> {
        while let Some(rest) = self.queue.get(self.sent..).filter(|rest| !rest.is_empty()) {
            let n = ready!(Pin::new(&mut self.inner).poll_write(cx, rest))?;
            if n == 0 {
                return Poll::Ready(Err(std::io::ErrorKind::WriteZero.into()));
            }
            self.sent += n;
        }
        // The memory goes back: most connections send something large once.
        self.queue = Vec::new();
        self.sent = 0;
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Queued<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<Result<usize>> {
        ready!(self.poll_send(cx))?;
        if data.len() <= SMALL {
            return Pin::new(&mut self.inner).poll_write(cx, data);
        }
        let piece = data.get(..PIECE).unwrap_or(data);
        self.queue = piece.to_vec();
        // An error of the socket is that of the next call: this piece is taken.
        let _ = self.poll_send(cx);
        Poll::Ready(Ok(piece.len()))
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[IoSlice<'_>],
    ) -> Poll<Result<usize>> {
        ready!(self.poll_send(cx))?;
        Pin::new(&mut self.inner).poll_write_vectored(cx, data)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        ready!(self.poll_send(cx))?;
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        ready!(self.poll_send(cx))?;
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Queued<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buffer)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    #[tokio::test]
    async fn a_large_write_is_taken_in_pieces_and_arrives_whole() {
        // A socket that takes 4 KiB at a time.
        let (near, mut far) = tokio::io::duplex(4096);
        let sent: Vec<u8> = (0..PIECE + PIECE / 2).map(|i| (i % 251) as u8).collect();
        let copy = sent.clone();
        let writer = tokio::spawn(async move {
            let mut near = Queued::new(near);
            let mut taken = Vec::new();
            near.write_all(b"head").await.unwrap();
            let mut rest = &copy[..];
            while !rest.is_empty() {
                let n = near.write(rest).await.unwrap();
                taken.push(n);
                rest = &rest[n..];
            }
            near.write_all(b"tail").await.unwrap();
            near.shutdown().await.unwrap();
            taken
        });
        let mut got = Vec::new();
        far.read_to_end(&mut got).await.unwrap();
        assert_eq!(writer.await.unwrap(), [PIECE, PIECE / 2]);
        assert!(got.starts_with(b"head") && got.ends_with(b"tail"));
        assert!(got[4..got.len() - 4] == sent, "the bytes differ");
    }

    #[tokio::test]
    async fn what_waits_leaves_with_a_flush() {
        let (near, mut far) = tokio::io::duplex(4096);
        let reader = tokio::spawn(async move {
            let mut got = vec![0; SMALL + 1];
            far.read_exact(&mut got).await.unwrap();
        });
        let mut near = Queued::new(near);
        assert_eq!(near.write(&vec![7; SMALL + 1]).await.unwrap(), SMALL + 1);
        near.flush().await.unwrap();
        reader.await.unwrap();
    }

    #[tokio::test]
    async fn a_client_that_is_gone_is_an_error() {
        let (near, far) = tokio::io::duplex(4096);
        drop(far);
        let mut near = Queued::new(near);
        let _ = near.write(&vec![7; SMALL + 1]).await;
        assert!(near.flush().await.is_err());
    }
}
