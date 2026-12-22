#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::cell::Cell;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::Error;
use overlord_node_proto::{SessionEvent, TailBody};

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
fn a_full_outbox_holds_the_tail_and_a_dropped_piece_is_sent_again() {
    let root = tempfile::tempdir().unwrap();
    let file = session_file(root.path(), b"hello\n");
    let tails = NodeTails::new();
    tails.ask(root.path(), tail(&file, 0)).unwrap();
    assert_eq!(pushed(&tails, TAIL_BACKLOG_MAX), [], "the outbox is full");
    assert!(
        !tails
            .flush("A", &|| TAIL_BACKLOG_MAX, &mut |_, _| panic!(
                "outbox is full"
            ))
            .unwrap()
    );
    let dropped = Cell::new(0);
    assert!(
        !tails
            .flush("A", &|| 0, &mut |_, _| {
                dropped.set(dropped.get() + 1);
                false
            })
            .unwrap()
    );
    assert_eq!(dropped.get(), 1);
    assert_eq!(pushed(&tails, 0), [(0, b"hello\n".to_vec())]);
}

#[test]
fn an_io_error_retries_a_running_tail_but_ends_a_terminal_tail() {
    let root = tempfile::tempdir().unwrap();
    let file = session_file(root.path(), b"first\n");
    let bucket = file.parent().unwrap();
    let moved_bucket = bucket.with_extension("moved");
    let tails = NodeTails::new();
    tails.ask(root.path(), tail(&file, 0)).unwrap();
    assert_eq!(pushed(&tails, 0), [(0, b"first\n".to_vec())]);

    std::fs::write(&file, b"first\nlast\n").unwrap();
    std::fs::rename(bucket, &moved_bucket).unwrap();
    std::fs::write(bucket, b"not a directory").unwrap();
    assert_eq!(pushed(&tails, 0), []);
    std::fs::remove_file(bucket).unwrap();
    std::fs::rename(&moved_bucket, bucket).unwrap();
    assert_eq!(pushed(&tails, 0), [(6, b"last\n".to_vec())]);

    std::fs::write(&file, b"first\nlast\nunsent\n").unwrap();
    std::fs::rename(bucket, &moved_bucket).unwrap();
    std::fs::write(bucket, b"not a directory").unwrap();
    let failure = tails
        .flush("A", &|| 0, &mut |_, _| {
            panic!("unreadable tail queued a piece")
        })
        .unwrap_err();
    assert!(matches!(failure, Error::Internal(_)));
    std::fs::remove_file(bucket).unwrap();
    std::fs::rename(&moved_bucket, bucket).unwrap();
    assert!(
        tails
            .flush("A", &|| 0, &mut |_, _| panic!(
                "unreadable tail was retried"
            ))
            .unwrap()
    );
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
