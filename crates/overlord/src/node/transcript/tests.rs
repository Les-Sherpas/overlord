#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::Path;

use overlord_node_proto::SessionOp;

use super::{
    PIECE_BYTES, Receiver, Tree, bytes_of, check_manifest, decode, dir_of, pieces, read_of_file,
};

const BUCKET: &str = "--node-home-folders-s--";
const FILE: &str = "2026-12-13T06-15-12-238Z_s.jsonl";

/// A session omp wrote under `root`: its file, one subagent transcript and a spill beside it.
fn write_session(root: &Path) -> std::path::PathBuf {
    let bucket = root.join(BUCKET);
    let beside = bucket.join(FILE.trim_end_matches(".jsonl"));
    std::fs::create_dir_all(beside.join("local")).unwrap();
    std::fs::write(bucket.join(FILE), "{\"type\":\"session\"}\n").unwrap();
    std::fs::write(beside.join("0-Scout.jsonl"), "{\"type\":\"subagent\"}\n").unwrap();
    std::fs::write(beside.join("local/2.log"), "tool output").unwrap();
    bucket.join(FILE)
}

/// Every piece of every file of `tree`, as a sender sends them.
fn feed(root: &Path, tree: &Tree, receiver: &mut Receiver) {
    for file in &tree.files {
        for piece in pieces(&file.path, &bytes_of(root, tree, &file.path).unwrap()) {
            let SessionOp::Piece {
                path,
                sha256,
                total_bytes,
                offset,
                data,
            } = piece
            else {
                panic!("pieces makes pieces")
            };
            receiver
                .piece(
                    &path,
                    &sha256,
                    total_bytes,
                    offset,
                    &decode(&path, &data).unwrap(),
                )
                .unwrap();
        }
    }
}

#[test]
fn a_session_file_brings_its_subagent_transcripts_and_spills() {
    let root = tempfile::tempdir().unwrap();
    let file = write_session(root.path());
    let tree = read_of_file(root.path(), &file).unwrap();
    assert_eq!(tree.dir, BUCKET);
    let paths: Vec<&str> = tree.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            FILE,
            "2026-12-13T06-15-12-238Z_s/0-Scout.jsonl",
            "2026-12-13T06-15-12-238Z_s/local/2.log",
        ]
    );
    assert_eq!(tree.session(), Some(FILE));
}

#[test]
fn a_transcript_written_elsewhere_digests_as_the_one_it_came_from() {
    let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let tree = read_of_file(from.path(), &write_session(from.path())).unwrap();
    let mut receiver = Receiver::new(to.path(), &tree.dir, tree.files.clone()).unwrap();
    feed(from.path(), &tree, &mut receiver);
    let written = receiver.finish().unwrap();
    assert_eq!(written.digest(), tree.digest());
    let again = read_of_file(to.path(), &written.session_path(to.path()).unwrap()).unwrap();
    assert_eq!(again.digest(), tree.digest());
    assert_eq!(
        std::fs::read_to_string(
            to.path()
                .join(BUCKET)
                .join("2026-12-13T06-15-12-238Z_s/local/2.log")
        )
        .unwrap(),
        "tool output"
    );
}

#[test]
fn a_changed_byte_changes_the_digest() {
    let root = tempfile::tempdir().unwrap();
    let file = write_session(root.path());
    let before = read_of_file(root.path(), &file).unwrap().digest();
    std::fs::write(&file, "{\"type\":\"session\"}\n{}\n").unwrap();
    assert_ne!(read_of_file(root.path(), &file).unwrap().digest(), before);
}

#[test]
fn a_file_changed_after_its_manifest_is_not_sent() {
    let root = tempfile::tempdir().unwrap();
    let file = write_session(root.path());
    let tree = read_of_file(root.path(), &file).unwrap();
    std::fs::write(&file, "rewritten").unwrap();
    let refused = bytes_of(root.path(), &tree, FILE).unwrap_err();
    assert!(
        refused
            .message()
            .contains("changed while its transcript was read"),
        "{refused:?}"
    );
}

#[test]
fn a_file_past_one_piece_travels_in_several_and_lands_whole() {
    let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let file = write_session(from.path());
    std::fs::write(&file, vec![b'x'; PIECE_BYTES + 3]).unwrap();
    let tree = read_of_file(from.path(), &file).unwrap();
    assert_eq!(pieces(FILE, &vec![b'x'; PIECE_BYTES + 3]).len(), 2);
    let mut receiver = Receiver::new(to.path(), &tree.dir, tree.files.clone()).unwrap();
    feed(from.path(), &tree, &mut receiver);
    assert_eq!(receiver.finish().unwrap().digest(), tree.digest());
}

#[test]
fn a_transfer_cut_short_writes_nothing() {
    let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let tree = read_of_file(from.path(), &write_session(from.path())).unwrap();
    let receiver = Receiver::new(to.path(), &tree.dir, tree.files.clone()).unwrap();
    let refused = receiver.finish().unwrap_err();
    assert!(refused.message().contains("not over"), "{refused:?}");
    assert!(!to.path().join(BUCKET).exists());
}

#[test]
fn a_piece_out_of_place_or_unnamed_is_refused() {
    let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let tree = read_of_file(from.path(), &write_session(from.path())).unwrap();
    let mut receiver = Receiver::new(to.path(), &tree.dir, tree.files.clone()).unwrap();
    let session = &tree.files[0];
    let at = receiver
        .piece(&session.path, &session.sha256, session.size, 5, b"x")
        .unwrap_err();
    assert!(at.message().contains("a piece at 5"), "{at:?}");
    let unnamed = receiver
        .piece("other.jsonl", &session.sha256, session.size, 0, b"x")
        .unwrap_err();
    assert!(
        unnamed.message().contains("not a file of this transcript"),
        "{unnamed:?}"
    );
    let lied = receiver
        .piece(
            &session.path,
            &session.sha256,
            session.size,
            0,
            b"not the bytes it names",
        )
        .unwrap_err();
    assert!(lied.message().contains("past the"), "{lied:?}");
}

#[test]
fn a_manifest_reaching_outside_its_root_or_without_a_session_file_is_refused() {
    let (root, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let outside = read_of_file(root.path(), &write_session(other.path())).unwrap_err();
    assert!(
        outside.message().contains("not under the sessions root"),
        "{outside:?}"
    );
    let file = |path: &str| overlord_node_proto::SessionFile {
        path: path.to_owned(),
        size: 0,
        sha256: crate::node::replica::sha256(b""),
    };
    for (dir, files, why) in [
        ("../up", vec![file(FILE)], "no `..`"),
        ("/abs", vec![file(FILE)], "no `..`"),
        (
            BUCKET,
            vec![file("../../etc/passwd"), file(FILE)],
            "no `..`",
        ),
        (BUCKET, vec![file(FILE), file(FILE)], "named twice"),
        (BUCKET, vec![file("notes.txt")], "no .jsonl session file"),
    ] {
        let refused = check_manifest(dir, &files).unwrap_err();
        assert!(refused.message().contains(why), "{dir} {why}: {refused:?}");
    }
}

#[test]
fn a_bucket_is_the_session_file_s_directory_under_the_root() {
    let root = Path::new("/agent/sessions");
    assert_eq!(dir_of(root, &root.join(BUCKET).join(FILE)).unwrap(), BUCKET);
    assert!(dir_of(root, &root.join(FILE)).is_err());
    assert!(dir_of(root, Path::new("/elsewhere/x.jsonl")).is_err());
}
