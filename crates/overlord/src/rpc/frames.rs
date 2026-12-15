//! What one line of an omp child's stdout is: the cap on it ([`FRAME_MAX`]), and, under protocol v2, the `rpc_chunk`
//! lines one logical frame too long for a single line is split into ([`FrameDecoder`]). The wire is omp's
//! (`packages/coding-agent/src/modes/rpc/rpc-frame.ts`), mirrored here rather than invented.

use base64::Engine as _;
use overlord_core::Error;
use serde::Deserialize;
use serde_json::{Map, Value};

/// The longest line read from a child's stdout or stderr.
pub const FRAME_MAX: usize = 1 << 20;
/// The largest logical frame protocol v2 reassembles, in bytes: omp's `MAX_RPC_REASSEMBLED_BYTES`.
///
/// The peer's own ceiling: past it omp sends an over-limit frame instead of chunks, so a larger buffer here could
/// never be filled, and it bounds what one child can make this host hold.
pub const REASSEMBLED_MAX: usize = 64 * 1024 * 1024;
/// The most bytes of a logical frame one `rpc_chunk` line carries, before base64: omp's `RPC_CHUNK_PAYLOAD_BYTES`.
pub const CHUNK_PAYLOAD_MAX: usize = 256 * 1024;
/// The most chunks one logical frame may be split into: what omp's decoder accepts.
pub const CHUNK_COUNT_MAX: usize = REASSEMBLED_MAX.div_ceil(CHUNK_PAYLOAD_MAX);
/// The longest `chunkId` omp's decoder accepts.
pub const CHUNK_ID_MAX: usize = 128;

/// The RPC protocol version a child and this host agreed on (omp's `RpcProtocolVersion`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Protocol {
    /// One JSON object per line, none over [`FRAME_MAX`] bytes: what every omp speaks, and what a child that offers
    /// nothing more keeps.
    #[default]
    V1,
    /// The same frames, with one over [`FRAME_MAX`] bytes carried as `rpc_chunk` lines ([`FrameDecoder`]).
    V2,
}

impl Protocol {
    /// The version's number on the wire.
    pub fn wire(self) -> u8 {
        match self {
            Protocol::V1 => 1,
            Protocol::V2 => 2,
        }
    }
}

/// One `rpc_chunk` frame (omp's `RpcChunkFrame`): a base64 slice of a logical frame too long for one line.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChunkFrame {
    chunk_id: String,
    index: usize,
    count: usize,
    byte_length: usize,
    data: String,
}

/// A chunk sequence being reassembled.
#[derive(Debug)]
struct Pending {
    chunk_id: String,
    count: usize,
    byte_length: usize,
    /// The index the next chunk must carry, and so the number of chunks received.
    next_index: usize,
    bytes: Vec<u8>,
}

/// Reassembles the `rpc_chunk` lines of protocol v2 (omp's `RpcFrameDecoder`), one child's stream at a time.
///
/// Every violation is a named [`Error`], and every one of them ends this decoder: a chunked stream cannot be
/// resynchronized, so the caller stops the child instead of reading on, and nothing written after the violation is
/// decoded ([`FrameDecoder::push`] answers `Ok(None)` from then on).
#[derive(Debug, Default)]
pub struct FrameDecoder {
    pending: Option<Pending>,
    broken: bool,
}

impl ChunkFrame {
    /// The chunk's metadata is within what omp's decoder accepts: an id, a count of at least two chunks, an index in
    /// it, and a logical frame too long for one line but within [`REASSEMBLED_MAX`].
    fn meta_ok(&self) -> bool {
        !self.chunk_id.is_empty()
            && self.chunk_id.len() <= CHUNK_ID_MAX
            && (2..=CHUNK_COUNT_MAX).contains(&self.count)
            && self.index < self.count
            && (FRAME_MAX..=REASSEMBLED_MAX).contains(&self.byte_length)
    }
}

impl Pending {
    /// The sequence `chunk` opens: it must be its first.
    fn open(chunk: ChunkFrame) -> Result<Self, &'static str> {
        if chunk.index != 0 {
            return Err("rpc chunk sequence must start at index 0");
        }
        Ok(Self {
            chunk_id: chunk.chunk_id,
            count: chunk.count,
            byte_length: chunk.byte_length,
            next_index: 0,
            bytes: Vec::new(),
        })
    }

    /// This sequence, which `chunk` must continue: the same id, count and length, at the next index.
    fn continued_by(self, chunk: &ChunkFrame) -> Result<Self, &'static str> {
        if self.chunk_id != chunk.chunk_id
            || self.count != chunk.count
            || self.byte_length != chunk.byte_length
            || self.next_index != chunk.index
        {
            return Err("rpc chunk sequence mismatch");
        }
        Ok(self)
    }

    /// The logical frame a complete sequence carries: exactly its declared length, of UTF-8 JSON, an object.
    fn finish(&self) -> Result<Map<String, Value>, &'static str> {
        if self.bytes.len() != self.byte_length {
            return Err("rpc chunk sequence length mismatch");
        }
        let Ok(text) = std::str::from_utf8(&self.bytes) else {
            return Err("rpc frame reassembled from its chunks is not UTF-8");
        };
        match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(frame)) => Ok(frame),
            Ok(_) => Err("rpc frame must be an object"),
            Err(_) => Err("rpc frame reassembled from its chunks is not JSON"),
        }
    }
}

impl FrameDecoder {
    /// One line of a child's stdout: the frame it carries, `None` while a chunk sequence is still open (or when the
    /// line is no frame at all, which v1 ignores), or the error that ends the stream.
    ///
    /// `protocol` is the version agreed with this child: a chunk line from a child that never negotiated v2 is the
    /// error omp's client raises, never a frame.
    pub fn push(
        &mut self,
        line: &str,
        protocol: Protocol,
    ) -> Result<Option<Map<String, Value>>, Error> {
        if self.broken {
            return Ok(None);
        }
        match self.read(line, protocol) {
            Ok(frame) => Ok(frame),
            Err(why) => {
                self.pending = None;
                self.broken = true;
                Err(Error::refused(why))
            }
        }
    }

    /// [`push`](Self::push) on a stream not yet ended: the violation, by name, that ends it.
    fn read(
        &mut self,
        line: &str,
        protocol: Protocol,
    ) -> Result<Option<Map<String, Value>>, &'static str> {
        // A line that is not a JSON object is not a frame: stderr leaked into stdout, a half-written line. v1 ignores
        // those, and so does this, unless a chunk sequence was open (then that sequence is over).
        let frame = match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(frame)) => Some(frame),
            _ => None,
        };
        let is_chunk = frame
            .as_ref()
            .is_some_and(|f| f.get("type").and_then(Value::as_str) == Some("rpc_chunk"));
        if !is_chunk {
            if self.pending.is_some() {
                return Err("rpc chunk sequence interrupted");
            }
            return Ok(frame);
        }
        if protocol != Protocol::V2 {
            return Err("rpc chunk received before protocol negotiation");
        }
        let chunk: ChunkFrame = frame
            .and_then(|f| serde_json::from_value(Value::Object(f)).ok())
            .filter(ChunkFrame::meta_ok)
            .ok_or("invalid rpc chunk metadata")?;
        let bytes = decode_base64(&chunk.data).ok_or("invalid rpc chunk data")?;
        if bytes.len() > CHUNK_PAYLOAD_MAX {
            return Err("rpc chunk payload exceeds the transport limit");
        }
        let mut pending = match self.pending.take() {
            Some(pending) => pending.continued_by(&chunk)?,
            None => Pending::open(chunk)?,
        };
        pending.bytes.extend_from_slice(&bytes);
        pending.next_index += 1;
        if pending.bytes.len() > pending.byte_length {
            return Err("rpc chunk sequence exceeds declared length");
        }
        if pending.next_index < pending.count {
            self.pending = Some(pending);
            return Ok(None);
        }
        pending.finish().map(Some)
    }
}

/// The bytes a chunk's `data` carries, `None` unless it is canonical base64: omp re-encodes the decoded bytes and
/// compares, which is what rejects a padding, an alphabet or trailing bits the standard decoder would let through.
fn decode_base64(data: &str) -> Option<Vec<u8>> {
    if data.is_empty() {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    (base64::engine::general_purpose::STANDARD.encode(&bytes) == data).then_some(bytes)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The caps omp's `rpc-frame.ts` declares.
    #[test]
    fn the_caps_are_the_peers_own() {
        assert_eq!(FRAME_MAX, 1_048_576);
        assert_eq!(REASSEMBLED_MAX, 67_108_864);
        assert_eq!(CHUNK_PAYLOAD_MAX, 262_144);
        assert_eq!(CHUNK_COUNT_MAX, 256);
    }

    /// One `rpc_chunk` line carrying `payload`.
    fn chunk(id: &str, index: usize, count: usize, byte_length: usize, payload: &[u8]) -> String {
        json!({
            "chunkId": id,
            "count": count,
            "byteLength": byte_length,
            "data": base64::engine::general_purpose::STANDARD.encode(payload),
            "index": index,
            "type": "rpc_chunk",
        })
        .to_string()
    }

    /// `json` as the chunk lines a child sends for it, `payload` bytes at a time.
    fn chunks(id: &str, json: &str, payload: usize) -> Vec<String> {
        let bytes = json.as_bytes();
        let count = bytes.len().div_ceil(payload);
        (0..count)
            .map(|index| {
                let start = index * payload;
                let end = (start + payload).min(bytes.len());
                chunk(id, index, count, bytes.len(), &bytes[start..end])
            })
            .collect()
    }

    /// The error message a push ends with.
    fn refused(decoder: &mut FrameDecoder, line: &str, protocol: Protocol) -> String {
        let e = decoder.push(line, protocol).unwrap_err();
        assert!(decoder.broken, "a violation ends the decoder");
        e.message().to_owned()
    }

    #[test]
    fn a_frame_is_itself_and_what_is_not_a_frame_is_ignored() {
        let mut decoder = FrameDecoder::default();
        assert_eq!(
            decoder.push(r#"{"type":"notice"}"#, Protocol::V2).unwrap(),
            Some(json!({ "type": "notice" }).as_object().unwrap().clone())
        );
        for junk in ["", "not json", "[1]", "42"] {
            assert_eq!(decoder.push(junk, Protocol::V2).unwrap(), None, "{junk}");
        }
        assert!(!decoder.broken);
    }

    #[test]
    fn a_logical_frame_over_one_line_is_reassembled_from_its_chunks() {
        let answer = json!({ "entries": [{ "text": "x".repeat(1_500_000) }], "leafId": null });
        let lines = chunks("rpc-1", &answer.to_string(), CHUNK_PAYLOAD_MAX);
        assert!(lines.len() > 1);
        let mut decoder = FrameDecoder::default();
        for (at, line) in lines.iter().enumerate() {
            let got = decoder.push(line, Protocol::V2).unwrap();
            if at + 1 < lines.len() {
                assert_eq!(got, None, "chunk {at} is not the whole frame yet");
            } else {
                assert_eq!(got, answer.as_object().cloned(), "the reassembled frame");
            }
        }
        assert!(!decoder.broken);
    }

    #[test]
    fn a_chunk_before_the_negotiation_is_refused() {
        let mut decoder = FrameDecoder::default();
        assert_eq!(
            refused(
                &mut decoder,
                &chunk("rpc-1", 0, 2, FRAME_MAX, b"{}"),
                Protocol::V1
            ),
            "rpc chunk received before protocol negotiation"
        );
    }

    #[test]
    fn the_chunk_metadata_is_checked_against_the_peers_own_limits() {
        let ok = chunk("rpc-1", 0, 2, FRAME_MAX, b"{}");
        let small = chunk("rpc-1", 0, 2, FRAME_MAX, b"x");
        let cases: [(&str, String); 15] = [
            (
                "invalid rpc chunk metadata",
                r#"{"type":"rpc_chunk"}"#.to_owned(),
            ),
            (
                "invalid rpc chunk metadata",
                chunk("rpc-1", 0, 1, FRAME_MAX, b"{}"),
            ),
            (
                "invalid rpc chunk metadata",
                chunk("rpc-1", 0, CHUNK_COUNT_MAX + 1, FRAME_MAX, b"{}"),
            ),
            (
                "invalid rpc chunk metadata",
                chunk("rpc-1", 2, 2, FRAME_MAX, b"{}"),
            ),
            (
                "invalid rpc chunk metadata",
                chunk("rpc-1", 0, 2, FRAME_MAX - 1, b"{}"),
            ),
            (
                "invalid rpc chunk metadata",
                chunk("rpc-1", 0, 2, REASSEMBLED_MAX + 1, b"{}"),
            ),
            (
                "invalid rpc chunk metadata",
                chunk("", 0, 2, FRAME_MAX, b"{}"),
            ),
            (
                "invalid rpc chunk metadata",
                chunk(&"i".repeat(CHUNK_ID_MAX + 1), 0, 2, FRAME_MAX, b"{}"),
            ),
            (
                "invalid rpc chunk metadata",
                small.replace("\"data\"", "\"data \""),
            ),
            (
                "invalid rpc chunk metadata",
                small.replace("\"index\":0", "\"index\":0.5"),
            ),
            (
                "invalid rpc chunk metadata",
                small.replace("\"count\":2", "\"count\":-2"),
            ),
            ("invalid rpc chunk data", small.replace("eA==", "eA=")),
            ("invalid rpc chunk data", small.replace("eA==", "eA")),
            (
                "invalid rpc chunk data",
                small.replace("\"data\":\"eA==\"", "\"data\":\"\""),
            ),
            (
                "rpc chunk payload exceeds the transport limit",
                chunk("rpc-1", 0, 2, FRAME_MAX, &vec![b'x'; CHUNK_PAYLOAD_MAX + 1]),
            ),
        ];
        for (why, line) in &cases {
            let mut decoder = FrameDecoder::default();
            assert_eq!(refused(&mut decoder, line, Protocol::V2), *why, "{line}");
        }
        // The same metadata, whole: the frame this sequence would carry.
        let mut decoder = FrameDecoder::default();
        assert_eq!(decoder.push(&ok, Protocol::V2).unwrap(), None);
        assert!(!decoder.broken);
    }

    #[test]
    fn a_sequence_that_does_not_start_at_zero_or_keeps_changing_is_refused() {
        let mut decoder = FrameDecoder::default();
        assert_eq!(
            refused(
                &mut decoder,
                &chunk("rpc-1", 1, 2, FRAME_MAX, b"{}"),
                Protocol::V2
            ),
            "rpc chunk sequence must start at index 0"
        );

        let mut decoder = FrameDecoder::default();
        assert_eq!(
            decoder
                .push(&chunk("rpc-1", 0, 3, FRAME_MAX, b"{}"), Protocol::V2)
                .unwrap(),
            None
        );
        assert_eq!(
            refused(
                &mut decoder,
                &chunk("rpc-2", 1, 3, FRAME_MAX, b"{}"),
                Protocol::V2
            ),
            "rpc chunk sequence mismatch"
        );

        let mut decoder = FrameDecoder::default();
        assert_eq!(
            decoder
                .push(&chunk("rpc-1", 0, 3, FRAME_MAX, b"{}"), Protocol::V2)
                .unwrap(),
            None
        );
        assert_eq!(
            refused(
                &mut decoder,
                &chunk("rpc-1", 2, 3, FRAME_MAX, b"{}"),
                Protocol::V2
            ),
            "rpc chunk sequence mismatch"
        );

        let mut decoder = FrameDecoder::default();
        assert_eq!(
            decoder
                .push(&chunk("rpc-1", 0, 3, FRAME_MAX, b"{}"), Protocol::V2)
                .unwrap(),
            None
        );
        assert_eq!(
            refused(
                &mut decoder,
                &chunk("rpc-1", 1, 2, FRAME_MAX, b"{}"),
                Protocol::V2
            ),
            "rpc chunk sequence mismatch"
        );

        let mut decoder = FrameDecoder::default();
        assert_eq!(
            decoder
                .push(&chunk("rpc-1", 0, 3, FRAME_MAX, b"{}"), Protocol::V2)
                .unwrap(),
            None
        );
        assert_eq!(
            refused(
                &mut decoder,
                &chunk("rpc-1", 1, 3, FRAME_MAX + 1, b"{}"),
                Protocol::V2
            ),
            "rpc chunk sequence mismatch"
        );
    }

    #[test]
    fn a_sequence_that_never_completes_is_interrupted_by_the_next_frame() {
        let mut decoder = FrameDecoder::default();
        assert_eq!(
            decoder
                .push(&chunk("rpc-1", 0, 2, FRAME_MAX, b"{}"), Protocol::V2)
                .unwrap(),
            None
        );
        assert_eq!(
            refused(&mut decoder, r#"{"type":"notice"}"#, Protocol::V2),
            "rpc chunk sequence interrupted"
        );

        let mut decoder = FrameDecoder::default();
        assert_eq!(
            decoder
                .push(&chunk("rpc-1", 0, 2, FRAME_MAX, b"{}"), Protocol::V2)
                .unwrap(),
            None
        );
        assert_eq!(
            refused(&mut decoder, "half a line", Protocol::V2),
            "rpc chunk sequence interrupted"
        );
    }

    #[test]
    fn a_sequence_that_is_not_as_long_as_it_declares_is_refused() {
        // Declared 1 MiB, delivered 5 chunks of 256 KiB: too much.
        let long = chunk("rpc-1", 0, 5, FRAME_MAX, &vec![b'x'; CHUNK_PAYLOAD_MAX]);
        let mut decoder = FrameDecoder::default();
        for index in 0..5 {
            let line = long.replace("\"index\":0", &format!("\"index\":{index}"));
            let got = decoder.push(&line, Protocol::V2);
            if index < 4 {
                assert_eq!(got.unwrap(), None);
            } else {
                assert_eq!(
                    got.unwrap_err().message(),
                    "rpc chunk sequence exceeds declared length"
                );
            }
        }
        assert!(decoder.broken);

        // Declared 1 MiB, delivered 2 bytes: too little.
        let mut decoder = FrameDecoder::default();
        assert_eq!(
            decoder
                .push(&chunk("rpc-1", 0, 2, FRAME_MAX, b"{}"), Protocol::V2)
                .unwrap(),
            None
        );
        assert_eq!(
            refused(
                &mut decoder,
                &chunk("rpc-1", 1, 2, FRAME_MAX, b"{}"),
                Protocol::V2
            ),
            "rpc chunk sequence length mismatch"
        );
    }

    #[test]
    fn a_reassembled_frame_must_be_one_object_of_utf8_json() {
        let payload = |bytes: &[u8]| {
            let mut padded = bytes.to_vec();
            padded.resize(FRAME_MAX, b' ');
            padded
        };
        let cases = [
            (payload(b"[1,2]"), "rpc frame must be an object"),
            (
                payload(b"{oops}"),
                "rpc frame reassembled from its chunks is not JSON",
            ),
            (
                {
                    let mut invalid = vec![b'{', 0xff];
                    invalid.resize(FRAME_MAX, b' ');
                    invalid
                },
                "rpc frame reassembled from its chunks is not UTF-8",
            ),
        ];
        for (bytes, why) in cases {
            let count = bytes.len().div_ceil(CHUNK_PAYLOAD_MAX);
            let mut decoder = FrameDecoder::default();
            let mut got = None;
            for index in 0..count {
                let start = index * CHUNK_PAYLOAD_MAX;
                let end = (start + CHUNK_PAYLOAD_MAX).min(bytes.len());
                let line = chunk("rpc-1", index, count, bytes.len(), &bytes[start..end]);
                got = Some(decoder.push(&line, Protocol::V2));
                if index + 1 < count {
                    assert_eq!(got.as_ref().unwrap().as_ref().unwrap(), &None);
                }
            }
            assert_eq!(got.unwrap().unwrap_err().message(), why);
            assert!(decoder.broken);
        }
    }

    #[test]
    fn nothing_is_decoded_after_a_violation() {
        let mut decoder = FrameDecoder::default();
        assert!(
            decoder
                .push(&chunk("rpc-1", 1, 2, FRAME_MAX, b"{}"), Protocol::V2)
                .is_err()
        );
        assert_eq!(
            decoder.push(r#"{"type":"notice"}"#, Protocol::V2).unwrap(),
            None
        );
        assert_eq!(
            decoder
                .push(&chunk("rpc-1", 0, 2, FRAME_MAX, b"{}"), Protocol::V2)
                .unwrap(),
            None
        );
    }
}
