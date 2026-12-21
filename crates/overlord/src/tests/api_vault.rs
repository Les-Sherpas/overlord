//! `GET /api/vault`: the items sessions asked a vault node to create, read back from their `vault.create` audit rows.

use crate::audit::{AuditEntry, audit};
use crate::tests::api_support::{Fixture, T0, app, get};
use serde_json::json;

fn entry(
    subject: &str,
    verb: &str,
    target: &str,
    outcome: &'static str,
    detail: &str,
) -> AuditEntry {
    AuditEntry {
        subject: Some(subject.to_owned()),
        verb: verb.to_owned(),
        target: Some(target.to_owned()),
        ip: None,
        outcome,
        detail: Some(detail.to_owned()),
    }
}

#[tokio::test]
async fn lists_the_vault_create_rows_newest_first_with_their_fields_and_nothing_else() {
    let f = Fixture::new();
    let db = f.open_db();
    let created = json!({
        "provider": "1password", "vault": "Loup", "title": "Qonto API", "category": "api_credential",
        "fields": [
            {"label": "client_id", "type": "text", "source": "capture"},
            {"label": "client_secret", "type": "concealed", "source": "paste"}
        ],
        "tags": ["billing"], "tickets": ["vault-write-tool"], "node": "loup-laptop-vault", "item_id": "abc123"
    });
    audit(
        &db,
        &entry(
            "session:Ann",
            "vault.create",
            "Qonto API",
            "ok",
            &created.to_string(),
        ),
        T0 - 30.0,
    );
    audit(
        &db,
        &entry("session:Ann", "vault.search", "Qonto", "ok", "{}"),
        T0 - 20.0,
    );
    let refused = json!({
        "provider": "bitwarden", "vault": "Loup", "title": "Stripe", "fields": [{"label": "key"}],
        "tickets": [], "node": null, "item_id": null, "error": "denied: Loup said no"
    });
    audit(
        &db,
        &entry(
            "user",
            "vault.create",
            "Stripe",
            "refused",
            &refused.to_string(),
        ),
        T0 - 10.0,
    );
    audit(
        &db,
        &entry("session:Bob", "vault.create", "", "error", "not json"),
        T0 - 5.0,
    );

    let answer = get(&app(f.deps()), "/api/vault").await;
    assert!(answer.status.is_success(), "{}", answer.text);
    let mut writes = answer.json()["writes"].take();
    let writes = writes.as_array_mut().unwrap();
    // Taken out to compare as numbers: a whole f64 may come back as a JSON integer.
    let ts: Vec<f64> = writes
        .iter_mut()
        .map(|w| {
            w.as_object_mut()
                .unwrap()
                .remove("ts")
                .unwrap()
                .as_f64()
                .unwrap()
        })
        .collect();
    assert_eq!(ts, [T0 - 5.0, T0 - 10.0, T0 - 30.0]);
    assert_eq!(
        *writes,
        [
            json!({
                "session": "Bob", "outcome": "error", "provider": null, "vault": null,
                "title": "", "fields": [], "tickets": [], "node": null, "error": null
            }),
            json!({
                "session": null, "outcome": "refused", "provider": "bitwarden", "vault": "Loup",
                "title": "Stripe", "fields": ["key"], "tickets": [], "node": null, "error": "denied: Loup said no"
            }),
            json!({
                "session": "Ann", "outcome": "ok", "provider": "1password", "vault": "Loup",
                "title": "Qonto API", "fields": ["client_id", "client_secret"], "tickets": ["vault-write-tool"],
                "node": "loup-laptop-vault", "error": null
            })
        ]
    );
}
