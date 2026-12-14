#![allow(clippy::unwrap_used)]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_node_proto::{NodeId, TailBody};

use super::{TranscriptMirrors, Why};

const FILE: &str =
    "/Users/loup/.local/share/overlord-node/agent/sessions/-.overlord-home-folders-a/2026_s.jsonl";

fn laptop() -> NodeId {
    NodeId("nd_laptop".to_owned())
}

fn piece(text: &str) -> String {
    STANDARD.encode(text)
}

#[test]
fn the_copy_of_a_node_s_file_sits_under_its_node_and_bucket_and_names_the_node_s_file_back() {
    let root = tempfile::tempdir().unwrap();
    let mirrors = TranscriptMirrors::new(root.path().to_owned());
    let copy = root
        .path()
        .join("nd_laptop/-.overlord-home-folders-a/2026_s.jsonl");
    assert_eq!(mirrors.path_of(&laptop(), FILE), Some(copy.clone()));
    assert_eq!(
        mirrors.held(&laptop(), FILE),
        None,
        "no copy before a piece"
    );
    mirrors
        .write(&laptop(), "A", FILE, 0, &piece("{\"a\":1}\n"))
        .unwrap();
    let held = mirrors.held(&laptop(), FILE).unwrap();
    assert_eq!(held, copy.to_string_lossy());
    assert_eq!(
        mirrors.on_node(&laptop(), &held).as_deref(),
        Some("-.overlord-home-folders-a/2026_s.jsonl"),
        "a restore of the copy resumes the node's own file, relative to its sessions root"
    );
    assert_eq!(mirrors.on_node(&NodeId("nd_other".to_owned()), &held), None);
    assert_eq!(mirrors.on_node(&laptop(), FILE), None);
    assert_eq!(mirrors.path_of(&laptop(), "/etc/passwd"), None);
}

#[test]
fn pieces_land_at_their_offset_a_repeat_changes_nothing_and_a_gap_asks_again_from_the_copy_s_end() {
    let root = tempfile::tempdir().unwrap();
    let mirrors = TranscriptMirrors::new(root.path().to_owned());
    assert_eq!(
        mirrors
            .write(&laptop(), "A", FILE, 0, &piece("one\n"))
            .unwrap(),
        None
    );
    assert_eq!(
        mirrors
            .write(&laptop(), "A", FILE, 4, &piece("two\n"))
            .unwrap(),
        None
    );
    assert_eq!(
        mirrors
            .write(&laptop(), "A", FILE, 0, &piece("one\n"))
            .unwrap(),
        None,
        "a tail restarted earlier writes the same bytes over"
    );
    let gap = mirrors
        .write(&laptop(), "A", FILE, 20, &piece("lost\n"))
        .unwrap();
    assert_eq!(
        gap,
        Some(TailBody {
            session: "A".to_owned(),
            file: FILE.to_owned(),
            from: 8,
        })
    );
    assert_eq!(
        mirrors
            .write(&laptop(), "A", FILE, 21, &piece("x\n"))
            .unwrap(),
        None,
        "one ask per length of the copy"
    );
    let copy = mirrors.held(&laptop(), FILE).unwrap();
    assert_eq!(std::fs::read_to_string(copy).unwrap(), "one\ntwo\n");
}

#[test]
fn a_status_asks_once_per_file_and_a_link_always_asks_from_the_copy_s_length() {
    let root = tempfile::tempdir().unwrap();
    let mirrors = TranscriptMirrors::new(root.path().to_owned());
    let first = mirrors.ask(&laptop(), "A", FILE, Why::Status).unwrap();
    assert_eq!(first.from, 0);
    assert_eq!(mirrors.ask(&laptop(), "A", FILE, Why::Status), None);
    mirrors
        .write(&laptop(), "A", FILE, 0, &piece("one\n"))
        .unwrap();
    assert_eq!(
        mirrors.ask(&laptop(), "A", FILE, Why::Linked).unwrap().from,
        4
    );
    let other = FILE.replace("2026_s", "2027_t");
    assert_eq!(
        mirrors
            .ask(&laptop(), "A", &other, Why::Status)
            .unwrap()
            .from,
        0,
        "a fresh session file is asked for from its start"
    );
    assert_eq!(
        mirrors.ask(&laptop(), "A", "/no/bucket.txt", Why::Linked),
        None
    );
}
