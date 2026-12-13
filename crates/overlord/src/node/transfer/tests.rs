#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::Path;
use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_node_proto::{Body, SessionBody, SessionOp};

use super::{Sends, Transfers};
use crate::node::transcript::{bytes_of, pieces, read_of_file};
use crate::rpc::fake::{FakeHost, FakeRpc};

const BUCKET: &str = "--home-folders-s--";
const FILE: &str = "2026-12-13T06-15-12-238Z_s.jsonl";

#[derive(Debug, Default)]
struct Sent(Mutex<Vec<SessionOp>>);

impl Sends for Sent {
    fn send(&self, body: Body) -> Result<(), Error> {
        let Body::Session(body) = body else {
            panic!("a transfer answers with session frames only")
        };
        self.0.lock().unwrap().push(body.op);
        Ok(())
    }
}

impl Sent {
    fn ops(&self) -> Vec<SessionOp> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

fn write_session(root: &Path) -> std::path::PathBuf {
    let bucket = root.join(BUCKET);
    let beside = bucket.join(FILE.trim_end_matches(".jsonl"));
    std::fs::create_dir_all(&beside).unwrap();
    std::fs::write(bucket.join(FILE), "{\"type\":\"session\"}\n").unwrap();
    std::fs::write(beside.join("0-Scout.jsonl"), "{\"type\":\"subagent\"}\n").unwrap();
    bucket.join(FILE)
}

fn frame(op: SessionOp) -> SessionBody {
    SessionBody {
        session: "S".to_owned(),
        op,
    }
}

/// The `done` that closes `ops`, which must be the last.
fn done(ops: &[SessionOp]) -> (bool, Option<String>, Option<String>, Option<String>) {
    match ops.last() {
        Some(SessionOp::Done {
            have,
            file,
            digest,
            detail,
        }) => (*have, file.clone(), digest.clone(), detail.clone()),
        other => panic!("no done last: {other:?}"),
    }
}

#[tokio::test]
async fn a_read_answers_the_manifest_every_piece_then_done_with_the_digest() {
    let root = tempfile::tempdir().unwrap();
    let file = write_session(root.path());
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    rpc.lock().unwrap().child("S").session = Some(file.to_string_lossy().into_owned());
    let sent = Sent::default();
    Transfers::new()
        .take(
            root.path(),
            &FakeHost::of(rpc),
            &sent,
            frame(SessionOp::Read),
        )
        .await;
    let ops = sent.ops();
    let tree = read_of_file(root.path(), &file).unwrap();
    assert_eq!(
        ops[0],
        SessionOp::Manifest {
            dir: BUCKET.to_owned(),
            files: tree.files.clone()
        }
    );
    assert_eq!(ops.len(), 1 + tree.files.len() + 1);
    let (have, at, digest, _) = done(&ops);
    assert!(have);
    assert_eq!(at, Some(file.to_string_lossy().into_owned()));
    assert_eq!(digest, Some(tree.digest()));
}

#[tokio::test]
async fn a_read_of_a_session_this_holder_does_not_run_answers_why() {
    let root = tempfile::tempdir().unwrap();
    let sent = Sent::default();
    Transfers::new()
        .take(root.path(), &FakeHost::new(), &sent, frame(SessionOp::Read))
        .await;
    let (have, _, _, detail) = done(&sent.ops());
    assert!(!have);
    assert!(detail.unwrap().contains("runs on no child of this holder"));
}

#[tokio::test]
async fn a_put_lands_under_this_holder_s_root_and_answers_its_file_and_digest() {
    let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let tree = read_of_file(from.path(), &write_session(from.path())).unwrap();
    let (transfers, host, sent) = (Transfers::new(), FakeHost::new(), Sent::default());
    let put = SessionOp::Put {
        dir: tree.dir.clone(),
        files: tree.files.clone(),
    };
    transfers.take(to.path(), &host, &sent, frame(put)).await;
    for file in &tree.files {
        for piece in pieces(
            &file.path,
            &bytes_of(from.path(), &tree, &file.path).unwrap(),
        ) {
            assert!(
                sent.ops().is_empty(),
                "nothing answered before the last piece"
            );
            transfers.take(to.path(), &host, &sent, frame(piece)).await;
        }
    }
    let (have, file, digest, _) = done(&sent.ops());
    assert!(have);
    let file = file.unwrap();
    assert_eq!(file, to.path().join(BUCKET).join(FILE).to_string_lossy());
    assert_eq!(digest, Some(tree.digest()));
    assert_eq!(
        read_of_file(to.path(), Path::new(&file)).unwrap().digest(),
        tree.digest()
    );
}

#[tokio::test]
async fn a_piece_before_its_put_or_with_other_bytes_is_answered_not_taken() {
    let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let tree = read_of_file(from.path(), &write_session(from.path())).unwrap();
    let (transfers, host, sent) = (Transfers::new(), FakeHost::new(), Sent::default());
    let first = pieces(FILE, &bytes_of(from.path(), &tree, FILE).unwrap()).remove(0);
    transfers.take(to.path(), &host, &sent, frame(first)).await;
    let (have, _, _, detail) = done(&sent.ops());
    assert!(!have);
    assert!(detail.unwrap().contains("before the `put`"));

    let put = SessionOp::Put {
        dir: tree.dir.clone(),
        files: tree.files.clone(),
    };
    transfers.take(to.path(), &host, &sent, frame(put)).await;
    let SessionOp::Piece {
        path,
        sha256,
        total_bytes,
        ..
    } = pieces(FILE, b"x").remove(0)
    else {
        panic!("a piece")
    };
    let forged = SessionOp::Piece {
        path,
        sha256,
        total_bytes,
        offset: 0,
        data: "eA==".to_owned(),
    };
    transfers.take(to.path(), &host, &sent, frame(forged)).await;
    let (have, _, _, detail) = done(&sent.ops());
    assert!(!have);
    assert!(detail.unwrap().contains("the manifest"));
    assert!(!to.path().join(BUCKET).exists());

    // The transfer is over: the next piece is answered "before the `put`", the receiver it held being dropped.
    let again = pieces(FILE, &bytes_of(from.path(), &tree, FILE).unwrap()).remove(0);
    transfers.take(to.path(), &host, &sent, frame(again)).await;
    let (have, _, _, detail) = done(&sent.ops());
    assert!(!have);
    assert!(
        detail
            .as_deref()
            .unwrap_or_default()
            .contains("before the `put`"),
        "{detail:?}"
    );
}

#[tokio::test]
async fn an_abort_drops_what_the_transfer_held() {
    let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let tree = read_of_file(from.path(), &write_session(from.path())).unwrap();
    let (transfers, host, sent) = (Transfers::new(), FakeHost::new(), Sent::default());
    let put = SessionOp::Put {
        dir: tree.dir.clone(),
        files: tree.files.clone(),
    };
    transfers.take(to.path(), &host, &sent, frame(put)).await;
    let first = pieces(FILE, &bytes_of(from.path(), &tree, FILE).unwrap()).remove(0);
    transfers.take(to.path(), &host, &sent, frame(first)).await;
    transfers
        .take(
            to.path(),
            &host,
            &sent,
            frame(SessionOp::Abort {
                why: "the caller gave up".to_owned(),
            }),
        )
        .await;
    assert!(sent.ops().is_empty(), "an abort is answered with nothing");
    let again = pieces(FILE, &bytes_of(from.path(), &tree, FILE).unwrap()).remove(0);
    transfers.take(to.path(), &host, &sent, frame(again)).await;
    let (have, _, _, detail) = done(&sent.ops());
    assert!(!have);
    assert!(
        detail
            .as_deref()
            .unwrap_or_default()
            .contains("before the `put`"),
        "{detail:?}"
    );
}

#[tokio::test]
async fn a_manifest_or_done_from_the_caller_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let sent = Sent::default();
    let wrong = SessionOp::Done {
        have: true,
        file: None,
        digest: None,
        detail: None,
    };
    Transfers::new()
        .take(root.path(), &FakeHost::new(), &sent, frame(wrong))
        .await;
    let (have, _, _, detail) = done(&sent.ops());
    assert!(!have);
    assert!(detail.unwrap().contains("never the other way"));
}
