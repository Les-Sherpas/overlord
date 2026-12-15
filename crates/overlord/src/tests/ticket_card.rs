#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! `card_problem` against the rows the tool and the web test their copies with (`overlord-core/tests/fixtures/lead-rules.json`),
//! `card_of`, `card_line`.

use crate::session_files::ticket_card::{Card, CardKind, card_line, card_of, card_problem};
use serde_json::{Value, json};

/// The card's rule, row for row as the tool and the web hold it (`fixtures/lead-rules.json`).
#[test]
fn card_problem_rows() {
    let rules: Value = serde_json::from_str(include_str!(
        "../../../overlord-core/tests/fixtures/lead-rules.json"
    ))
    .unwrap();
    for row in rules["card"].as_array().unwrap() {
        assert_eq!(
            card_problem(&row["kind"], &row["slugs"]).as_deref(),
            row["problem"].as_str(),
            "{row}"
        );
    }
}

#[test]
fn reads_a_calls_arguments_as_the_card_or_none() {
    let args = json!({"kind": "live", "slugs": ["backup-host-key"]});
    assert_eq!(
        card_of(args.as_object()),
        Some(Card {
            kind: CardKind::Live,
            slugs: vec!["backup-host-key".into()]
        })
    );
    let two = json!({"kind": "live", "slugs": ["a", "b"]});
    assert_eq!(card_of(two.as_object()), None);
    assert_eq!(card_of(None), None);
}

#[test]
fn says_the_card_in_words() {
    let card = Card {
        kind: CardKind::Upgrade,
        slugs: vec!["install-cats".into(), "backup-host-key".into()],
    };
    assert_eq!(card_line(&card), "upgrade: install-cats, backup-host-key");
}
