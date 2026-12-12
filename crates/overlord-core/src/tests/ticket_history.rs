//! A ticket's history, entry by entry: how a note, a summary revision, a merge event and a wait become the one- or
//! two-line entries the panel shows, and the rules they obey (a capped headline, the whole text in the detail, a patch
//! of sentences).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::ticket_history::{
    DETAIL_MAX, HEADLINE_MAX, Kind, SummaryState, Tier, cap, merge_event_entry, note_entry, patch,
    review_entry, sentences, slot_event_entry, summary_entry, wait_declared_entry,
    wait_released_entry,
};

#[test]
fn a_headline_keeps_its_first_characters_and_says_it_was_cut() {
    let long = "word ".repeat(100);
    let cut = cap(&long, 40);
    assert_eq!(cut.chars().count(), 40);
    assert!(cut.ends_with('…'), "{cut}");
    assert_eq!(cap("short", 40), "short");
    // The ellipsis counts in the cap.
    assert_eq!(cap("abcdef", 4), "abc…");
}

#[test]
fn a_note_is_its_first_paragraph_with_the_whole_text_in_the_detail() {
    let entry = note_entry(
        9.0,
        "Ann",
        "  Moved the guard.\n\nThen ran `just check`.\n",
        "note:3",
    );
    assert_eq!(entry.text, "Moved the guard.");
    assert_eq!(entry.author.as_deref(), Some("Ann"));
    assert_eq!(
        entry.detail.as_deref(),
        Some("Moved the guard.\n\nThen ran `just check`.")
    );
    assert_eq!((entry.kind, entry.tier), (Kind::Note, Tier::Milestone));
    // A one-line note keeps no redundant detail.
    let short = note_entry(9.0, "Ann", "Moved the guard.", "note:4");
    assert_eq!(short.detail, None);
}

#[test]
fn a_note_longer_than_its_headline_moves_the_whole_of_it_to_the_detail() {
    let text = "x ".repeat(HEADLINE_MAX);
    let entry = note_entry(1.0, "Ann", &text, "note:1");
    assert!(entry.text.chars().count() <= HEADLINE_MAX);
    let detail = entry.detail.expect("the note keeps its whole text");
    assert_eq!(detail, text.trim());
    assert!(detail.chars().count() <= DETAIL_MAX);
}

#[test]
fn sentences_split_after_terminal_punctuation_and_keep_versions_whole() {
    assert_eq!(
        sentences("Server 3.21.0 is up. Agents point at ci-agents!\nQueue unpaused?"),
        vec![
            "Server 3.21.0 is up.".to_owned(),
            "Agents point at ci-agents!".to_owned(),
            "Queue unpaused?".to_owned()
        ]
    );
    assert_eq!(sentences("   "), Vec::<String>::new());
}

#[test]
fn a_summary_revision_is_a_patch_against_the_summary_before_it() {
    let before = SummaryState {
        status: "implementing",
        summary: "Cutover C1/C2 done. Data intact.",
        progress: 0.6,
    };
    let after = SummaryState {
        status: "implementing",
        summary: "Data intact. Queue unpaused with 8 workers.",
        progress: 0.66,
    };
    let entry = summary_entry(9.0, Some(&before), &after, "watcher:9")
        .expect("a changed summary is an entry");
    assert_eq!(entry.text, "Queue unpaused with 8 workers.");
    let data = entry.data.expect("a summary carries its patch");
    assert_eq!(
        data["patch"]["add"],
        serde_json::json!(["Queue unpaused with 8 workers."])
    );
    assert_eq!(
        data["patch"]["del"],
        serde_json::json!(["Cutover C1/C2 done."])
    );
    assert_eq!(data["progress"], serde_json::json!([0.6, 0.66]));
    // A move of five points or more is a milestone; a smaller one is routine chatter.
    assert_eq!(entry.tier, Tier::Milestone);
    let small = SummaryState {
        progress: 0.62,
        summary: "Data intact. Queue unpaused with 8 workers, one idle.",
        status: "implementing",
    };
    assert_eq!(
        summary_entry(10.0, Some(&after), &small, "watcher:10")
            .unwrap()
            .tier,
        Tier::Routine
    );
    // The same summary written twice is no entry at all, whatever its progress says.
    let same_text = SummaryState {
        progress: 0.9,
        ..after.clone()
    };
    assert_eq!(
        summary_entry(11.0, Some(&after), &same_text, "watcher:11"),
        None
    );
}

#[test]
fn a_first_summary_is_a_milestone_of_its_own_sentences() {
    let first = SummaryState {
        status: "working",
        summary: "Read the router. Wrote the test.",
        progress: 0.1,
    };
    let entry = summary_entry(1.0, None, &first, "watcher:1").unwrap();
    assert_eq!(entry.tier, Tier::Milestone);
    assert_eq!(entry.text, "Read the router. Wrote the test.");
    assert_eq!(
        patch("", "Read the router.").add,
        vec!["Read the router.".to_owned()]
    );
}

#[test]
fn a_merge_event_becomes_an_entry_only_where_the_story_names_it() {
    let granted = merge_event_entry(9.0, "granted", "abc", "acme/app", 7, "merge_event:1")
        .expect("a grant is told");
    assert_eq!(granted.text, "Merge ticket granted for acme/app #7.");
    assert_eq!(granted.data.as_ref().unwrap()["pr"], serde_json::json!(7));
    let merged =
        merge_event_entry(9.0, "merged-in-train", "", "acme/app", 7, "merge_event:2").unwrap();
    assert_eq!(
        (merged.kind, merged.tier),
        (Kind::PrMerged, Tier::Milestone)
    );
    let revoked =
        merge_event_entry(9.0, "revoked", "the order", "acme/app", 7, "merge_event:3").unwrap();
    assert!(revoked.text.ends_with("revoked: the order"));
    assert_eq!(revoked.tier, Tier::Milestone);
    // Reviewer assignments are train bookkeeping, not the ticket's story.
    assert_eq!(
        merge_event_entry(9.0, "reviewer", "Ann", "acme/app", 7, "merge_event:4"),
        None
    );
}

#[test]
fn a_slot_event_becomes_an_entry_naming_the_slot_and_a_merge_needs_its_pull_request() {
    let ordered = slot_event_entry(
        9.0,
        "ordered",
        "main",
        452,
        "acme/app",
        None,
        "merge_event:1",
    )
    .expect("an order is told");
    assert_eq!(ordered.text, "Merge slot #452 ordered for acme/app.");
    assert_eq!(
        ordered.data.as_ref().unwrap()["slot"],
        serde_json::json!(452)
    );
    let called = slot_event_entry(
        9.0,
        "called",
        "abc",
        452,
        "acme/app",
        Some(7),
        "merge_event:2",
    )
    .unwrap();
    assert_eq!(called.text, "Merge slot #452 called for acme/app #7.");
    let revoked = slot_event_entry(
        9.0,
        "revoked",
        "stuck",
        452,
        "acme/app",
        Some(7),
        "merge_event:3",
    )
    .unwrap();
    assert!(revoked.text.ends_with("revoked: stuck"), "{}", revoked.text);
    assert_eq!(revoked.tier, Tier::Milestone);
    let moved = slot_event_entry(
        9.0,
        "holder-moved",
        "from Ann to Bob",
        452,
        "acme/app",
        Some(7),
        "merge_event:7",
    )
    .expect("a slot that changed hands is told");
    assert_eq!(moved.text, "Merge slot #452 moved from Ann to Bob.");
    let merged = slot_event_entry(
        9.0,
        "merged",
        "abc",
        452,
        "acme/app",
        Some(7),
        "merge_event:4",
    )
    .unwrap();
    assert_eq!(
        (merged.kind, merged.tier),
        (Kind::PrMerged, Tier::Milestone)
    );
    assert_eq!(
        slot_event_entry(9.0, "merged", "abc", 452, "acme/app", None, "merge_event:5"),
        None
    );
    assert_eq!(
        slot_event_entry(
            9.0,
            "reviewer",
            "Ann",
            452,
            "acme/app",
            Some(7),
            "merge_event:6"
        ),
        None
    );
}

#[test]
fn a_verdict_names_its_pull_request_and_keeps_the_note() {
    let entry = review_entry(
        9.0,
        "acme/app",
        7,
        "changes",
        "The guard runs too early.",
        "review:1",
    );
    assert_eq!(entry.text, "Review of acme/app #7: changes requested.");
    assert_eq!(entry.detail.as_deref(), Some("The guard runs too early."));
    assert_eq!(entry.tier, Tier::Milestone);
}

#[test]
fn a_wait_says_what_it_waits_on_and_its_release_says_what_answered_it() {
    let blocked = wait_declared_entry(9.0, "main", "", "Ann", "wait:main::9");
    assert_eq!(blocked.text, "Waiting on the main session.");
    assert_eq!(
        (blocked.kind, blocked.tier),
        (Kind::Blocked, Tier::Milestone)
    );
    let merged = wait_declared_entry(9.0, "merged", "acme/app#7", "Ann", "wait:merged:7:9");
    assert_eq!(merged.text, "Waiting on acme/app#7 to merge.");
    let released = wait_released_entry(10.0, "main", "", "Lead answered", "wait:main::9:released");
    assert_eq!(
        released.text,
        "No longer waiting on the main session: Lead answered."
    );
    assert_eq!(released.kind, Kind::Unblocked);
}
