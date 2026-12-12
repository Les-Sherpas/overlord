#![allow(clippy::unwrap_used)]

use crate::store::host_alerts::{clear, live, put, valid_key};

const T0: f64 = 1_800_000_000.0;

#[test]
fn a_renewal_keeps_the_episode_and_replaces_the_text() {
    let db = overlord_db::testdb();
    let first = put(
        &db,
        "memory-pressure",
        "builds paused",
        "memory at 82%",
        Some(120),
        T0,
    )
    .unwrap();
    assert_eq!(first.since, T0);
    assert_eq!(first.expires, Some(T0 + 120.0));
    let renewed = put(
        &db,
        "memory-pressure",
        "builds paused",
        "memory at 88%",
        Some(120),
        T0 + 30.0,
    )
    .unwrap();
    assert_eq!(renewed.since, T0, "the episode began at the first raise");
    assert_eq!(renewed.expires, Some(T0 + 150.0));
    let open = live(&db, T0 + 31.0).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].why, "memory at 88%");
}

#[test]
fn an_alert_nobody_renews_expires_and_a_new_raise_is_a_new_episode() {
    let db = overlord_db::testdb();
    put(&db, "k", "w", "", Some(60), T0).unwrap();
    assert_eq!(live(&db, T0 + 59.0).unwrap().len(), 1);
    assert!(
        live(&db, T0 + 60.0).unwrap().is_empty(),
        "expires_ts <= now is gone"
    );
    let again = put(&db, "k", "w", "", Some(60), T0 + 500.0).unwrap();
    assert_eq!(
        again.since,
        T0 + 500.0,
        "an expired episode does not continue"
    );
}

#[test]
fn clearing_is_idempotent_and_ends_the_episode() {
    let db = overlord_db::testdb();
    put(&db, "k", "w", "", None, T0).unwrap();
    assert_eq!(
        live(&db, T0 + 1e9).unwrap().len(),
        1,
        "no ttl: stays until cleared"
    );
    assert!(clear(&db, "k").unwrap());
    assert!(!clear(&db, "k").unwrap());
    assert_eq!(live(&db, T0).unwrap().len(), 0);
    assert_eq!(
        put(&db, "k", "w", "", None, T0 + 5.0).unwrap().since,
        T0 + 5.0
    );
}

#[test]
fn live_lists_oldest_episode_first() {
    let db = overlord_db::testdb();
    put(&db, "b", "second", "", None, T0 + 2.0).unwrap();
    put(&db, "a", "first", "", None, T0 + 1.0).unwrap();
    let keys: Vec<_> = live(&db, T0 + 3.0)
        .unwrap()
        .into_iter()
        .map(|h| h.key)
        .collect();
    assert_eq!(keys, ["a", "b"]);
}

#[test]
fn keys_are_short_plain_names() {
    for ok in ["memory-pressure", "a", "disk.full_2", &"x".repeat(64)] {
        assert!(valid_key(ok), "{ok}");
    }
    for bad in [
        "",
        "has space",
        "slash/ed",
        "colon:ed",
        "é",
        &"x".repeat(65),
    ] {
        assert!(!valid_key(bad), "{bad}");
    }
}
