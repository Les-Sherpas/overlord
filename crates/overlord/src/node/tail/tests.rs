#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::cell::Cell;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_node_proto::{SessionEvent, TAIL_PIECE_BYTES, TailBody};

use super::{NodeTails, TAIL_BACKLOG_MAX};

/// A session file in its bucket under `root`, holding `text`.
fn session_file(root: &Path, text: &[u8]) -> PathBuf {
    let file = root.join("-node-home-folders-a").join("s.jsonl");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    file
}

fn tail(file: &Path, from: u64) -> TailBody {
    TailBody {
        session: "A".to_owned(),
        file: file.to_string_lossy().into_owned(),
        from,
    }
}

/// Every piece `tails` sends now, as `(offset, bytes)`, with an outbox holding `backlog` bytes.
fn pushed(tails: &NodeTails, backlog: usize) -> Vec<(u64, Vec<u8>)> {
    let mut pieces = Vec::new();
    tails.push(None, &|| backlog, &mut |session, event| {
        assert_eq!(session, "A");
        let SessionEvent::Transcript { offset, data, .. } = event else {
            panic!("a tail sends transcript events only: {event:?}");
        };
        pieces.push((offset, STANDARD.decode(data).unwrap()));
        true
    });
    pieces
}

#[test]
fn a_tail_sends_the_file_from_the_central_s_length_then_only_what_it_grew_by() {
    let root = tempfile::tempdir().unwrap();
    let file = session_file(root.path(), b"line 1\nline 2\n");
    let tails = NodeTails::new();
    tails.ask(root.path(), tail(&file, 7)).unwrap();
    assert_eq!(pushed(&tails, 0), [(7, b"line 2\n".to_vec())]);
    assert_eq!(pushed(&tails, 0), [], "nothing new, nothing sent");
    std::fs::write(&file, b"line 1\nline 2\nline 3\n").unwrap();
    assert_eq!(pushed(&tails, 0), [(14, b"line 3\n".to_vec())]);
}

#[test]
fn a_file_longer_than_a_piece_goes_in_pieces_each_at_its_offset() {
    let root = tempfile::tempdir().unwrap();
    let text: Vec<u8> = (0..TAIL_PIECE_BYTES * 2 + 10)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect();
    let file = session_file(root.path(), &text);
    let tails = NodeTails::new();
    tails.ask(root.path(), tail(&file, 0)).unwrap();
    let pieces = pushed(&tails, 0);
    let offsets: Vec<u64> = pieces.iter().map(|(offset, _)| *offset).collect();
    let piece = u64::try_from(TAIL_PIECE_BYTES).unwrap();
    assert_eq!(offsets, [0, piece, 2 * piece]);
    let joined: Vec<u8> = pieces.into_iter().flat_map(|(_, bytes)| bytes).collect();
    assert_eq!(joined, text);
}

#[test]
fn a_full_outbox_holds_the_tail_and_a_dropped_piece_is_sent_again() {
    let root = tempfile::tempdir().unwrap();
    let file = session_file(root.path(), b"hello\n");
    let tails = NodeTails::new();
    tails.ask(root.path(), tail(&file, 0)).unwrap();
    assert_eq!(pushed(&tails, TAIL_BACKLOG_MAX), [], "the outbox is full");
    let dropped = Cell::new(0);
    tails.push(None, &|| 0, &mut |_, _| {
        dropped.set(dropped.get() + 1);
        false
    });
    assert_eq!(dropped.get(), 1);
    assert_eq!(pushed(&tails, 0), [(0, b"hello\n".to_vec())]);
}

#[test]
fn a_tail_outside_the_sessions_root_or_of_no_session_file_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let tails = NodeTails::new();
    let outside = session_file(other.path(), b"secret\n");
    let refused = tails.ask(root.path(), tail(&outside, 0)).unwrap_err();
    assert!(
        refused.message().contains("not under the sessions root"),
        "{}",
        refused.message()
    );
    let key = root.path().join("bucket").join("id_ed25519");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    std::fs::write(&key, b"key").unwrap();
    let refused = tails.ask(root.path(), tail(&key, 0)).unwrap_err();
    assert!(
        refused.message().contains("not a session file"),
        "{}",
        refused.message()
    );
    assert_eq!(pushed(&tails, 0), []);
}

#[test]
fn a_file_not_written_yet_sends_nothing_until_it_is_and_a_forgotten_tail_nothing_at_all() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("-node-home-folders-a").join("s.jsonl");
    let tails = NodeTails::new();
    tails.ask(root.path(), tail(&file, 0)).unwrap();
    assert_eq!(pushed(&tails, 0), []);
    session_file(root.path(), b"first\n");
    assert_eq!(pushed(&tails, 0), [(0, b"first\n".to_vec())]);
    tails.forget("A");
    session_file(root.path(), b"first\nsecond\n");
    assert_eq!(pushed(&tails, 0), []);
}
