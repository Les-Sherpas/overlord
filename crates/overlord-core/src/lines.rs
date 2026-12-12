//! Newline-framed lines over a byte stream, for the JSONL RPC on both sides (the backend's socket and child pipes, the
//! agent's stdin). tokio-util's [`AnyDelimiterCodec`] splits and bounds them; the wrapper here never errors on
//! content: a line over the cap is discarded as tokio reads it and reported as a skipped line, bytes that are not
//! UTF-8 are replaced, and a last line without newline is still a line. Only read errors are errors. `\r` stays in
//! the line. Caps count bytes.

use std::io;
use std::pin::Pin;

use futures_core::Stream;
use tokio::io::AsyncRead;
use tokio_util::bytes::{Bytes, BytesMut};
use tokio_util::codec::{AnyDelimiterCodec, AnyDelimiterCodecError, Decoder, FramedRead};

/// What a [`LineReader`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// A line, without its newline.
    Line(String),
    /// A line over the cap, discarded.
    Skipped,
}

/// [`AnyDelimiterCodec`] on `\n`, its content errors turned into frames.
#[derive(Debug)]
struct Lines(AnyDelimiterCodec);

impl Decoder for Lines {
    type Item = Frame;
    type Error = io::Error;

    fn decode(&mut self, buf: &mut BytesMut) -> io::Result<Option<Frame>> {
        item(self.0.decode(buf))
    }

    fn decode_eof(&mut self, buf: &mut BytesMut) -> io::Result<Option<Frame>> {
        item(self.0.decode_eof(buf))
    }
}

fn item(frame: Result<Option<Bytes>, AnyDelimiterCodecError>) -> io::Result<Option<Frame>> {
    match frame {
        Ok(line) => Ok(line.map(|line| Frame::Line(String::from_utf8_lossy(&line).into_owned()))),
        Err(AnyDelimiterCodecError::MaxChunkLengthExceeded) => Ok(Some(Frame::Skipped)),
        Err(AnyDelimiterCodecError::Io(e)) => Err(e),
    }
}

/// The lines of an async reader, each at most `max` bytes. Both reads are cancel-safe: what a cancelled call read
/// stays buffered for the next one.
#[derive(Debug)]
pub struct LineReader<R>(FramedRead<R, Lines>);

impl<R: AsyncRead + Unpin> LineReader<R> {
    /// Lines of at most `max` bytes from `reader`.
    pub fn new(reader: R, max: usize) -> Self {
        let codec = AnyDelimiterCodec::new_with_max_length(b"\n".to_vec(), Vec::new(), max);
        LineReader(FramedRead::new(reader, Lines(codec)))
    }

    /// The next frame, a line or a skipped one; `None` at the end.
    pub(crate) async fn next_frame(&mut self) -> io::Result<Option<Frame>> {
        std::future::poll_fn(|cx| Pin::new(&mut self.0).poll_next(cx))
            .await
            .transpose()
    }

    /// The next line within the cap, lines over it passed over; `None` at the end.
    pub async fn next_line(&mut self) -> io::Result<Option<String>> {
        loop {
            match self.next_frame().await? {
                Some(Frame::Line(line)) => return Ok(Some(line)),
                Some(Frame::Skipped) => {}
                None => return Ok(None),
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use tokio::io::AsyncWriteExt as _;

    use super::*;

    async fn frames(input: &[u8], max: usize) -> Vec<Frame> {
        let mut reader = LineReader::new(input, max);
        let mut frames = Vec::new();
        while let Some(frame) = reader.next_frame().await.unwrap() {
            frames.push(frame);
        }
        frames
    }

    fn line(line: &str) -> Frame {
        Frame::Line(line.to_owned())
    }

    #[tokio::test]
    async fn an_overlong_line_is_skipped_and_the_stream_continues() {
        // An overlong line first and bad UTF-8 after it: raw `LinesCodec` would end the stream and lose `last`.
        let got = frames(b"0123456789\nbad\xff\nlast\nmore\n", 8).await;
        assert_eq!(
            got,
            vec![
                Frame::Skipped,
                line("bad\u{FFFD}"),
                line("last"),
                line("more")
            ]
        );
    }

    #[tokio::test]
    async fn invalid_utf8_is_replaced() {
        let got = frames(b"ok\n\xff\xfe bad\nafter\n", 8).await;
        assert_eq!(
            got,
            vec![line("ok"), line("\u{FFFD}\u{FFFD} bad"), line("after")]
        );
    }

    #[tokio::test]
    async fn a_last_line_without_newline_is_a_line() {
        assert_eq!(frames(b"one\ntwo", 8).await, vec![line("one"), line("two")]);
        // Over the cap, it is still reported as skipped; a line of exactly the cap is kept.
        let got = frames(b"12345678\nx\n0123456789abc", 8).await;
        assert_eq!(got, vec![line("12345678"), line("x"), Frame::Skipped]);
    }

    #[tokio::test]
    async fn a_reader_frames_the_same_and_ends_at_eof() {
        let (mut write, read) = tokio::io::duplex(8);
        let writer = tokio::spawn(async move {
            write.write_all(b"one\ntoolong\nt").await.unwrap();
            write.write_all(&[b'w', 0xC3]).await.unwrap();
            write
                .write_all(&[0xA9, b'\n', b'x', b'y', b'z', b'\n'])
                .await
                .unwrap();
            write.write_all(b"ab\n\nend").await.unwrap();
        });
        let mut reader = LineReader::new(read, 4);
        let mut lines = Vec::new();
        while let Some(line) = reader.next_line().await.unwrap() {
            lines.push(line);
        }
        writer.await.unwrap();
        // `toolong` passed over, `é` decoded across writes, the unterminated `end` kept.
        assert_eq!(lines, vec!["one", "twé", "xyz", "ab", "", "end"]);
        assert_eq!(reader.next_line().await.unwrap(), None);
    }
}
