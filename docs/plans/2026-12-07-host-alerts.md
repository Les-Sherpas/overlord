# Host alerts Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** Any process outside overlordd (a memory watcher in the Docker container, a host script, a webhook relay) can raise and clear an alert over HTTP, and the app's Alerts band shows it with a Dismiss button.

**Architecture:** A workspace-free `host_alerts` table (migration 48) holds the open alerts by the caller's own key, each with an optional expiry so a dead caller's alert does not stay forever. `PUT /api/host-alerts/{key}` raises or renews one, `DELETE /api/host-alerts/{key}` clears it; both are bearer-callable like every non-session route. `swarm/alerts.rs` reads them as one more detector (`AlertKind::Host`) in every workspace, so dismissals persist through the existing `forget_cleared` path; the snapshot carries them as `host_alerts`, and the TypeScript `readAlerts` draws them. The shipped container watcher (`docker/mem-guard.inner`) calls the API when it pauses builds.

**Tech Stack:** Rust (axum, utoipa 3.1, rusqlite), SQLite migrations in `crates/overlord-db`, TypeScript (vitest, hey-api generated client, zod), React, sh.

**Spec:** the request: "Make the in-app alert for memory pauses, as an Overlord code change, kind of agnostic of the container: an API or a webhook." No spec file; this plan's Goal and Global Constraints are the spec.

## Global Constraints

- The API knows nothing of containers or memory. A host alert is `{key, what, why, ttl_seconds?}`; the memory watcher is one caller of it.
- `key`: 1 to 64 characters of `[A-Za-z0-9._-]`. `what`: 1 to 200 characters. `why`: 0 to 1000 characters. `ttl_seconds`: an integer from 1 to 86400, absent means the alert stays until cleared.
- Alert episode key (the id dismissals use): `host:<key>:<since>` where `<since>` is the epoch seconds the episode began, written with three decimals (`format!("{since:.3}")`, e.g. `host:memory-pressure:1800000000.000`). It is not the ISO text: `overlord_core::state::iso` floors to the second, so a clear and a re-raise within one second would share an id and an old dismissal would hide the new episode. A renewal keeps `since`; a clear, or an expiry, then a new PUT starts a new episode with a new `since`, so an earlier dismissal does not hide it. The web only ever echoes the id the server sends; it never builds one.
- A host alert never tells the main session (`MainNotice::None`): it is for the owner, on the panel.
- Bearer and user tokens may PUT and DELETE; a session-token (child) caller is refused by the existing gate. No `loup_only`.
- Audit verbs: `host_alert.set` and `host_alert.clear`, target = the key (`Target::Param("key")`).
- Every non-test Rust change passes `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`; test code may unwrap. New product code needs tests (coverage floor 92%).
- `openapi.json` is regenerated with `just openapi`, never edited by hand. The web client in `packages/api/src/client` is generated (`just web-gen`) and git-ignored.
- Commit messages are Conventional Commits (`feat(alerts): …`); release-please writes the changelog, do not edit `CHANGELOG.md`.
- Tests of Rust live in `crates/overlord/src/tests/` (declared in `tests/mod.rs`) and `crates/overlord-db/src/tests/`.

---

### Task 1: The `host_alerts` table and its store

**Files:**
- Modify: `crates/overlord-db/src/migrations.rs` (new constant before `MIGRATIONS`, new step 48 after the `// 47` entry at ~line 463-465)
- Modify: `crates/overlord-db/src/tests/schema.rs` (two `Deviation` rows)
- Create: `crates/overlord/src/store/host_alerts.rs`
- Modify: `crates/overlord/src/store/mod.rs` (`pub mod host_alerts;`, keep alphabetical)
- Create: `crates/overlord/src/tests/host_alerts.rs`
- Modify: `crates/overlord/src/tests/mod.rs` (`mod host_alerts;`)

**Interfaces:**
- Produces (used by Tasks 2 and 3):
  ```rust
  // crates/overlord/src/store/host_alerts.rs
  pub struct HostAlert { pub key: String, pub what: String, pub why: String, pub since: f64, pub expires: Option<f64> }
  pub fn valid_key(key: &str) -> bool;
  pub fn put(db: &Db, key: &str, what: &str, why: &str, ttl_seconds: Option<u32>, now: f64) -> Result<HostAlert, Error>;
  pub fn clear(db: &Db, key: &str) -> Result<bool, Error>;
  pub fn live(db: &Db, now: f64) -> Result<Vec<HostAlert>, Error>;
  ```

- [ ] **Step 1: Write the failing tests**

Create `crates/overlord/src/tests/host_alerts.rs`:

```rust
#![allow(clippy::unwrap_used)]

use crate::store::host_alerts::{clear, live, put, valid_key};

const T0: f64 = 1_800_000_000.0;

#[test]
fn a_renewal_keeps_the_episode_and_replaces_the_text() {
    let db = overlord_db::testdb();
    let first = put(&db, "memory-pressure", "builds paused", "memory at 82%", Some(120), T0).unwrap();
    assert_eq!(first.since, T0);
    assert_eq!(first.expires, Some(T0 + 120.0));
    let renewed = put(&db, "memory-pressure", "builds paused", "memory at 88%", Some(120), T0 + 30.0).unwrap();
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
    assert!(live(&db, T0 + 59.0).unwrap().len() == 1);
    assert!(live(&db, T0 + 60.0).unwrap().is_empty(), "expires_ts <= now is gone");
    let again = put(&db, "k", "w", "", Some(60), T0 + 500.0).unwrap();
    assert_eq!(again.since, T0 + 500.0, "an expired episode does not continue");
}

#[test]
fn clearing_is_idempotent_and_ends_the_episode() {
    let db = overlord_db::testdb();
    put(&db, "k", "w", "", None, T0).unwrap();
    assert_eq!(live(&db, T0 + 1e9).unwrap().len(), 1, "no ttl: stays until cleared");
    assert!(clear(&db, "k").unwrap());
    assert!(!clear(&db, "k").unwrap());
    assert!(live(&db, T0).unwrap().is_empty());
    assert_eq!(put(&db, "k", "w", "", None, T0 + 5.0).unwrap().since, T0 + 5.0);
}

#[test]
fn live_lists_oldest_episode_first() {
    let db = overlord_db::testdb();
    put(&db, "b", "second", "", None, T0 + 2.0).unwrap();
    put(&db, "a", "first", "", None, T0 + 1.0).unwrap();
    let keys: Vec<_> = live(&db, T0 + 3.0).unwrap().into_iter().map(|h| h.key).collect();
    assert_eq!(keys, ["a", "b"]);
}

#[test]
fn keys_are_short_plain_names() {
    for ok in ["memory-pressure", "a", "disk.full_2", &"x".repeat(64)] {
        assert!(valid_key(ok), "{ok}");
    }
    for bad in ["", "has space", "slash/ed", "colon:ed", "é", &"x".repeat(65)] {
        assert!(!valid_key(bad), "{bad}");
    }
}
```

Add `mod host_alerts;` to `crates/overlord/src/tests/mod.rs` in alphabetical position among the other `mod` lines.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --locked -p overlord --lib tests::host_alerts`
Expected: FAIL to compile: `unresolved import crate::store::host_alerts`.

- [ ] **Step 3: Add the migration**

In `crates/overlord-db/src/migrations.rs`, next to the other table constants (e.g. after `VIGIE_INBOX_TABLE`):

```rust
/// The `host_alerts` table (step 48): alerts a process outside overlordd (a watcher in the container, a host script)
/// raised through `PUT /api/host-alerts/{key}`, by the caller's own key. `since_ts` is when the episode began and stays
/// while the caller renews it; `expires_ts` ends an episode the caller stopped renewing (null: it stays until cleared).
pub const HOST_ALERTS_TABLE: &str = "CREATE TABLE host_alerts (
        key TEXT PRIMARY KEY,
        what TEXT NOT NULL,
        why TEXT NOT NULL,
        since_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        expires_ts REAL
    )";
```

and append after the `// 47` entry (before the closing `];` of `MIGRATIONS`):

```rust
    // 48: alerts raised from outside overlordd (`host_alerts`), shown on every workspace's panel.
    &|c: &Connection| c.execute_batch(HOST_ALERTS_TABLE),
```

- [ ] **Step 4: Add the schema deviations**

In `crates/overlord-db/src/tests/schema.rs`, in the `DEVIATIONS` list (after the migration 44 rows), add:

```rust
    Deviation {
        layer: "migration 48",
        kind: Change::Added,
        row: ["table", "host_alerts", "host_alerts"],
        sql: Some(crate::migrations::HOST_ALERTS_TABLE),
        why: "alerts a process outside overlordd raised over the API, by the caller's key, with when each episode began and when it lapses",
    },
    Deviation {
        layer: "migration 48",
        kind: Change::Added,
        row: ["index", "sqlite_autoindex_host_alerts_1", "host_alerts"],
        sql: None,
        why: "`host_alerts`' primary key",
    },
```

Run `grep -rn "47" crates/overlord-db/src/tests/*.rs crates/overlord/src/tests/*.rs | grep -i -E "version|schema"` and update any test that pins the schema version to 47 (the DB crate's `SCHEMA_VERSION` is `MIGRATIONS.len()`, so most tests follow it).

- [ ] **Step 5: Write the store**

Create `crates/overlord/src/store/host_alerts.rs`:

```rust
//! Alerts raised from outside overlordd: a watcher in the container, a host script, a webhook relay. One row per
//! caller key; an episode begins at the first raise, lasts while the caller renews it, and ends when it clears the key
//! or the row lapses (`expires_ts`). Every workspace's alerts read them (`swarm::alerts`).

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

/// One open host alert.
#[derive(Debug, Clone, PartialEq)]
pub struct HostAlert {
    pub key: String,
    pub what: String,
    pub why: String,
    /// Epoch seconds the episode began.
    pub since: f64,
    /// Epoch seconds it lapses, none while it stays until cleared.
    pub expires: Option<f64>,
}

/// A key is 1 to 64 characters of `[A-Za-z0-9._-]`: it names the caller's alert in a URL and in an episode id.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Raise `key`, or renew it: the episode keeps its `since` while the row is still live, and a lapsed or cleared one
/// starts a new episode.
pub fn put(
    db: &Db,
    key: &str,
    what: &str,
    why: &str,
    ttl_seconds: Option<u32>,
    now: f64,
) -> Result<HostAlert, Error> {
    let expires = ttl_seconds.map(|t| now + f64::from(t));
    let since = db.tx::<_, rusqlite::Error>(|conn| {
        let held: Option<f64> = conn
            .query_row(
                "SELECT since_ts FROM host_alerts WHERE key=?1 AND (expires_ts IS NULL OR expires_ts > ?2)",
                rusqlite::params![key, now],
                |r| r.get(0),
            )
            .optional()?;
        let since = held.unwrap_or(now);
        conn.execute(
            "INSERT INTO host_alerts (key, what, why, since_ts, updated_ts, expires_ts) VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(key) DO UPDATE SET what=?2, why=?3, since_ts=?4, updated_ts=?5, expires_ts=?6",
            rusqlite::params![key, what, why, since, now, expires],
        )?;
        Ok(since)
    })?;
    Ok(HostAlert {
        key: key.to_owned(),
        what: what.to_owned(),
        why: why.to_owned(),
        since,
        expires,
    })
}

/// Clear `key`; whether a row was there. Clearing what is not raised is not an error.
pub fn clear(db: &Db, key: &str) -> Result<bool, Error> {
    let n = db.tx(|conn| conn.execute("DELETE FROM host_alerts WHERE key=?1", [key]))?;
    Ok(n > 0)
}

/// The alerts open at `now`, the oldest episode first.
pub fn live(db: &Db, now: f64) -> Result<Vec<HostAlert>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT key, what, why, since_ts, expires_ts FROM host_alerts
          WHERE expires_ts IS NULL OR expires_ts > ?1 ORDER BY since_ts, key",
    )?;
    let rows = stmt
        .query_map([now], |r| {
            Ok(HostAlert {
                key: r.get(0)?,
                what: r.get(1)?,
                why: r.get(2)?,
                since: r.get(3)?,
                expires: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}
```

`Db::tx<T, E: From<rusqlite::Error>>(&self, f: impl FnOnce(&Connection) -> Result<T, E>) -> Result<T, E>` (`crates/overlord-db/src/lib.rs:305`) cannot infer `E` in `put`, hence the `::<_, rusqlite::Error>` turbofish; `?` then converts it to `overlord_core::Error` as the neighbouring store modules do. Add `pub mod host_alerts;` to `store/mod.rs`.

- [ ] **Step 6: Run the tests to verify they pass**

Run: `cargo test --locked -p overlord-db && cargo test --locked -p overlord --lib tests::host_alerts`
Expected: PASS (the db crate's schema test passes with the two deviations).

- [ ] **Step 7: Commit**

```bash
git add crates/overlord-db/src/migrations.rs crates/overlord-db/src/tests/schema.rs crates/overlord/src/store/host_alerts.rs crates/overlord/src/store/mod.rs crates/overlord/src/tests/host_alerts.rs crates/overlord/src/tests/mod.rs
git commit -m "feat(alerts): host_alerts table and store for alerts raised from outside overlordd"
```

---

### Task 2: Host alerts as an alert detector

**Files:**
- Modify: `crates/overlord/src/swarm/alerts.rs` (`AlertKind`, new `HostAlertFact`, `AlertFacts.host`, `host_alerts()`, `alerts()`, `current_alerts()`, new `host_alert_id`)
- Modify: `crates/overlord/src/tests/swarm_alert_facts.rs` (existing `AlertFacts { … }` literals get `..Default::default()` if they lack it; one new test)
- Modify: `crates/overlord/src/tests/passes.rs` (one new test next to the alert-pass tests)

**Interfaces:**
- Consumes: `store::host_alerts::{live, put, HostAlert}` from Task 1.
- Produces:
  ```rust
  // swarm/alerts.rs
  pub enum AlertKind { …, Host }   // serializes "host"
  pub struct HostAlertFact { pub key: String, pub what: String, pub why: String, pub since: Option<String> /* ISO, display */, pub episode: String }
  pub fn host_episode(since: f64) -> String;               // "1800000000.000"
  pub fn host_alert_id(key: &str, episode: &str) -> String; // "host:<key>:<episode>"
  ```
  Task 3 uses `host_episode` and `host_alert_id` for the snapshot's `id`.

- [ ] **Step 1: Write the failing tests**

In `crates/overlord/src/tests/swarm_alert_facts.rs`, add (use the same imports and `Vocabulary::default()` style the file already uses):

```rust
#[test]
fn a_host_alert_is_a_panel_only_alert_named_by_its_caller_and_episode() {
    let facts = AlertFacts {
        host: vec![HostAlertFact {
            key: "memory-pressure".to_owned(),
            what: "builds paused".to_owned(),
            why: "memory at 82%".to_owned(),
            since: Some("2026-12-07T12:00:00Z".to_owned()),
            episode: "1796644800.000".to_owned(),
        }],
        ..AlertFacts::default()
    };
    let found = alerts(&facts, &Vocabulary::default());
    assert_eq!(found.len(), 1);
    let a = &found[0];
    assert_eq!(a.key, "host:memory-pressure:1796644800.000");
    assert_eq!(a.kind, AlertKind::Host);
    assert_eq!(a.notice, MainNotice::None);
    assert_eq!((a.what.as_str(), a.why.as_str()), ("builds paused", "memory at 82%"));
    assert_eq!(a.since.as_deref(), Some("2026-12-07T12:00:00Z"), "the display time is the floored ISO second");
    assert!(a.session.is_none() && a.subject.is_none());
}
```

Add `HostAlertFact` to that file's `use crate::swarm::alerts::{…}` list (and `AlertKind`, `MainNotice` if absent).

In `crates/overlord/src/tests/passes.rs`, next to the existing alert-pass tests (`alert(fx, t)`, `alert_fx()`, ~line 1100-1230), add a test that follows their pattern. The file's own helpers are `alert_fx()` (the fixture), `alert(&fx, t).await` (runs `AlertPass` at time `t`), `fx.db()`, `fx.told.sent()` and `none(&sent)` (asserts nothing was told); `KEY` and `T0` are the file's private constants:

```rust
#[tokio::test]
async fn a_host_alert_shows_in_every_workspace_but_tells_nobody() {
    let fx = alert_fx();
    crate::store::host_alerts::put(&fx.db(), "memory-pressure", "builds paused", "memory at 82%", Some(120), T0).unwrap();
    let now = current_alerts(&fx.swarm, KEY, T0 + 1.0, false).await.unwrap();
    let host: Vec<_> = now.iter().filter(|a| a.kind == AlertKind::Host).collect();
    assert_eq!(host.len(), 1);
    assert_eq!(host[0].what, "builds paused");

    alert(&fx, T0 + 1.0).await;
    none(&fx.told.sent());

    let lapsed = current_alerts(&fx.swarm, KEY, T0 + 121.0, false).await.unwrap();
    assert!(lapsed.iter().all(|a| a.kind != AlertKind::Host), "an alert nobody renews lapses");
}
```

A host alert is `MainNotice::None`, so `none(&fx.told.sent())` passing is the whole assertion that it tells nobody; it still lands in `alerts.json` as an open episode (the pass records every alert), which is fine.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --locked -p overlord --lib tests::swarm_alert_facts tests::passes -- host`
Expected: FAIL to compile: `HostAlertFact`, `AlertKind::Host`, `AlertFacts.host` not found.

- [ ] **Step 3: Implement**

In `swarm/alerts.rs`:

1. `AlertKind`: add `Host` after `Backup`.
2. Below `BackupFact`:
   ```rust
   /// A host alert as the alerts read it: raised over the API by a process outside overlordd.
   #[derive(Debug, Clone, PartialEq, Eq)]
   pub struct HostAlertFact {
       pub key: String,
       pub what: String,
       pub why: String,
       /// When the episode began, ISO (the panel's time).
       pub since: Option<String>,
       /// The episode's token ([`host_episode`]); `AlertFacts` is `Eq`, which an `f64` would break.
       pub episode: String,
   }

   /// A host alert episode's token: when it began, epoch seconds with three decimals (`iso` floors to the second, so a
   /// clear and a re-raise within one second would share an id).
   pub fn host_episode(since: f64) -> String {
       format!("{since:.3}")
   }

   /// A host alert's episode id: the caller's key and the episode's token, so one cleared and raised again is a new
   /// episode a dismissal of the old one does not hide.
   pub fn host_alert_id(key: &str, episode: &str) -> String {
       format!("host:{key}:{episode}")
   }
   ```
3. `AlertFacts`: add `pub host: Vec<HostAlertFact>,` (it derives `Default`, so literals elsewhere need `..Default::default()`; fix each `AlertFacts { … }` literal the compiler flags, in `current_alerts` below and in the two in `tests/swarm_alert_facts.rs`).
4. `alerts()`: `found.extend(host_alerts(facts));` after `singleton_alerts`.
5. New function after `singleton_alerts`:
   ```rust
   fn host_alerts(facts: &AlertFacts) -> Vec<Alert> {
       facts
           .host
           .iter()
           .map(|h| Alert {
               session: None,
               key: host_alert_id(&h.key, &h.episode),
               kind: AlertKind::Host,
               // Whoever raised it chose to say so on the panel: the main session is not told.
               notice: MainNotice::None,
               since: h.since.clone(),
               subject: None,
               what: h.what.clone(),
               why: h.why.clone(),
           })
           .collect()
   }
   ```
6. `current_alerts`: in the `AlertFacts { … }` literal add
   ```rust
        host: crate::store::host_alerts::live(&db, now)?
            .into_iter()
            .map(|h| HostAlertFact {
                key: h.key,
                what: h.what,
                why: h.why,
                since: iso(Some(h.since)),
                episode: host_episode(h.since),
            })
            .collect(),
   ```
7. Update the module doc comment's detector order sentence ("…the mail path, the checkout and the backup") to end "…the backup, then the host's own".

Fix any exhaustive `match` on `AlertKind` the compiler reports (`grep -rn "AlertKind::" crates --include=*.rs`).

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --locked -p overlord --lib tests::swarm_alert_facts tests::passes tests::host_alerts`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/overlord/src/swarm/alerts.rs crates/overlord/src/tests/swarm_alert_facts.rs crates/overlord/src/tests/passes.rs
git commit -m "feat(alerts): read host alerts as a detector on every workspace"
```

---

### Task 3: The HTTP API and the snapshot field

**Files:**
- Modify: `crates/overlord/src/api/schema.rs` (`HostAlertBody`, `HostAlert`, `HostAlertCleared`, `Snapshot.host_alerts`)
- Create: `crates/overlord/src/api/routes/host_alerts.rs`
- Modify: `crates/overlord/src/api/routes/mod.rs` (declare the module, merge its `router()`)
- Modify: `crates/overlord/src/api/routes/reads.rs` (`snapshot()` adds `host_alerts`)
- Modify: `crates/overlord/src/tests/api_server.rs` (`snapshot_is_the_panel_read_plus_dismissals`: add `"host_alerts"` to `want`)
- Create: `crates/overlord/src/tests/api_host_alerts.rs`; modify `crates/overlord/src/tests/mod.rs` (`mod api_host_alerts;`)
- Modify: `openapi.json` (generated)

**Interfaces:**
- Consumes: `store::host_alerts::{valid_key, put, clear, live, HostAlert}` (Task 1), `swarm::alerts::host_alert_id` (Task 2).
- Produces (the wire contract Task 4 and the watcher use):
  - `PUT /api/host-alerts/{key}` body `{ "what": string, "why"?: string, "ttl_seconds"?: integer }` → 200 `HostAlert`.
  - `DELETE /api/host-alerts/{key}` → 200 `{ "key": string, "cleared": boolean }`.
  - `HostAlert = { id: string, key: string, what: string, why: string, since: string, expires: string | null }` (ISO times; `id` is the episode id `host:<key>:<since>`).
  - `GET /api/snapshot` gains `host_alerts: HostAlert[]` (the alerts open now, oldest first).

- [ ] **Step 1: Write the failing API tests**

Create `crates/overlord/src/tests/api_host_alerts.rs`. Use the harness of `api_support` (`Fixture`, `app`, `send`, `As`, `get`, `T0`, `TOKEN`) exactly as `api_settings.rs`'s secrets tests and `api_panel.rs` do; the shape below names what each test must assert, and the helper names follow `api_support` (check its exports: `send(&app, Method, path, &As, Option<String>) -> Answer`):

```rust
#![allow(clippy::unwrap_used)]

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::api_support::{As, Fixture, app, get, send, T0};

fn put_body(what: &str) -> Option<String> {
    Some(json!({ "what": what, "why": "memory at 82%", "ttl_seconds": 120 }).to_string())
}

#[tokio::test]
async fn a_bearer_caller_raises_renews_and_clears_an_alert() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    let raised = send(&api, Method::PUT, "/api/host-alerts/memory-pressure", &As::Bearer, put_body("builds paused")).await;
    assert_eq!(raised.status, StatusCode::OK);
    let body = raised.json();
    assert_eq!(body["key"], "memory-pressure");
    assert_eq!(body["what"], "builds paused");
    assert_eq!(body["id"], format!("host:memory-pressure:{}", body["since"].as_str().unwrap()));
    assert!(body["expires"].is_string());

    let snap = get(&api, "/api/snapshot?project=%2Ftest%2Fworkspace").await.json();
    assert_eq!(snap["host_alerts"].as_array().unwrap().len(), 1);
    assert_eq!(snap["host_alerts"][0]["id"], body["id"]);

    let cleared = send(&api, Method::DELETE, "/api/host-alerts/memory-pressure", &As::Bearer, None).await;
    assert_eq!(cleared.status, StatusCode::OK);
    assert_eq!(cleared.json(), json!({ "key": "memory-pressure", "cleared": true }));
    let again = send(&api, Method::DELETE, "/api/host-alerts/memory-pressure", &As::Bearer, None).await;
    assert_eq!(again.json(), json!({ "key": "memory-pressure", "cleared": false }), "clearing twice is not an error");
    let snap = get(&api, "/api/snapshot?project=%2Ftest%2Fworkspace").await.json();
    assert_eq!(snap["host_alerts"], json!([]));
}

#[tokio::test]
async fn bad_input_is_a_400_and_nobody_is_a_401() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    for (path, body) in [
        ("/api/host-alerts/has%20space", put_body("w")),
        ("/api/host-alerts/ok", Some(json!({ "what": "" }).to_string())),
        ("/api/host-alerts/ok", Some(json!({ "what": "x".repeat(201) }).to_string())),
        ("/api/host-alerts/ok", Some(json!({ "what": "w", "why": "x".repeat(1001) }).to_string())),
        ("/api/host-alerts/ok", Some(json!({ "what": "w", "ttl_seconds": 0 }).to_string())),
        ("/api/host-alerts/ok", Some(json!({ "what": "w", "ttl_seconds": 86401 }).to_string())),
        ("/api/host-alerts/ok", Some("{}".to_owned())),
    ] {
        let r = send(&api, Method::PUT, path, &As::Bearer, body).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{path}");
    }
    let r = send(&api, Method::PUT, "/api/host-alerts/ok", &As::Nobody, put_body("w")).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_lapsed_alert_leaves_the_snapshot_and_a_new_raise_is_a_new_episode() {
    let f = Fixture::new();
    let early = app(f.deps_at(T0));
    let first = send(&early, Method::PUT, "/api/host-alerts/k", &As::Bearer, put_body("w")).await.json();
    let late = app(f.deps_at(T0 + 121.0));
    let snap = get(&late, "/api/snapshot?project=%2Ftest%2Fworkspace").await.json();
    assert_eq!(snap["host_alerts"], json!([]));
    let second = send(&late, Method::PUT, "/api/host-alerts/k", &As::Bearer, put_body("w")).await.json();
    assert_ne!(first["id"], second["id"]);
}

#[tokio::test]
async fn the_audit_names_the_verb_and_the_key_and_never_the_text() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    send(&api, Method::PUT, "/api/host-alerts/memory-pressure", &As::Bearer, put_body("builds paused")).await;
    // `audit_rows` newest first: (subject, verb, target, outcome, detail).
    let (subject, verb, target, outcome, detail) =
        super::api_support::audit_rows(&f.open_db()).into_iter().next().unwrap();
    assert_eq!((subject.as_str(), verb.as_str(), outcome.as_str()), ("api", "host_alert.set", "ok"));
    assert_eq!(target.as_deref(), Some("memory-pressure"));
    assert!(detail.is_none_or(|d| !d.contains("builds paused")), "the caller's words are not the audit's to keep");
}
```

If `Fixture` already exposes `open_db()` differently (BackendMap: `Fixture::open_db()` opens the state dir's db), use that; keep the intent: the audit row's verb is `host_alert.set`, its target the key, its outcome `ok`. Add a fifth test using the session-principal helper (`sign_in` + `As::Session(s)`) asserting that a web session PUT without its CSRF header is 403, matching `api_settings.rs`'s secret tests. Add a sixth asserting a child token (`ovl_a_…`, see how `api_panel.rs`/`api_server.rs` make one) is 403.

In `crates/overlord/src/tests/api_server.rs::snapshot_is_the_panel_read_plus_dismissals`, add `"host_alerts",` to `want` (the list is sorted by `sort_unstable` right after, order in the literal does not matter).

Add `mod api_host_alerts;` to `tests/mod.rs`.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --locked -p overlord --lib tests::api_host_alerts tests::api_server`
Expected: FAIL (404 on the new routes, missing `host_alerts` key).

- [ ] **Step 3: Add the schema types**

In `api/schema.rs`, near `Dismissed` (~line 1609):

```rust
/// The body of `PUT /host-alerts/{key}`: what an outside process says is wrong.
#[derive(Debug, Deserialize, ToSchema)]
pub struct HostAlertBody {
    /// What happened, in a few words (1 to 200 characters).
    #[schema(min_length = 1, max_length = 200)]
    pub what: String,
    /// What it means or the detail (up to 1000 characters).
    #[serde(default)]
    #[schema(nullable = false, max_length = 1000)]
    pub why: Option<String>,
    /// Seconds the alert lasts unless the caller renews it (1 to 86400); absent: until cleared.
    #[serde(default)]
    #[schema(nullable = false, minimum = 1, maximum = 86400)]
    pub ttl_seconds: Option<u32>,
}

/// An open host alert.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostAlert {
    /// The episode id a dismissal names: `host:<key>:<since>`.
    pub id: String,
    pub key: String,
    pub what: String,
    pub why: String,
    pub since: String,
    pub expires: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HostAlertCleared {
    pub key: String,
    /// Whether the key was raised; clearing one that is not is not an error.
    pub cleared: bool,
}
```

and add `pub host_alerts: Vec<HostAlert>,` after `dismissed` in `Snapshot`. Mirror how neighbouring request structs spell `Deserialize` derives and `ToSchema` imports (use the file's existing imports).

- [ ] **Step 4: Write the routes**

Create `crates/overlord/src/api/routes/host_alerts.rs`:

```rust
//! Host alerts as API operations: a process outside overlordd (a watcher in the container, a host script, a webhook
//! relay) raises an alert with `PUT /host-alerts/{key}` and clears it with `DELETE`; every workspace's Alerts band
//! shows it (`swarm::alerts`). Bearer and user tokens may call them, a session's child may not (the gate).

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::state::iso;
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Path};
use crate::api::gate::audited;
use crate::api::schema;
use crate::api::{ApiError, Call, Reply, Shared, Target, ok};
use crate::store::host_alerts::{self, HostAlert};
use crate::swarm::alerts::{host_alert_id, host_episode};

const WHAT_MAX: usize = 200;
const WHY_MAX: usize = 1000;
const TTL_MAX: u32 = 86_400;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(audited("host_alert.set", Target::Param("key")).on(routes!(host_alert_put)))
        .routes(audited("host_alert.clear", Target::Param("key")).on(routes!(host_alert_delete)))
}

/// A host alert's path: its caller's key.
#[derive(Debug, Deserialize)]
struct KeyPath {
    key: String,
}

fn checked(key: &str) -> Result<(), ApiError> {
    if host_alerts::valid_key(key) {
        Ok(())
    } else {
        Err(ApiError::Invalid(
            "a host alert key is 1 to 64 characters of letters, digits, dot, underscore and dash".to_owned(),
        ))
    }
}

/// An alert as the API and the snapshot answer it.
pub(crate) fn view(h: &HostAlert) -> schema::HostAlert {
    let since = iso(Some(h.since)).unwrap_or_default();
    schema::HostAlert {
        id: host_alert_id(&h.key, &host_episode(h.since)),
        key: h.key.clone(),
        what: h.what.clone(),
        why: h.why.clone(),
        since,
        expires: iso(h.expires),
    }
}

#[utoipa::path(
    put,
    path = "/host-alerts/{key}",
    tag = "panel",
    params(("key" = String, Path, min_length = 1, max_length = 64)),
    request_body = schema::HostAlertBody,
    responses(
        (status = 200, description = "The alert is open on every workspace's panel; a second PUT of the key renews it and keeps its episode", body = schema::HostAlert),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 413, description = "The body is larger than 64 KiB", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn host_alert_put(
    call: Call,
    Path(KeyPath { key }): Path<KeyPath>,
    Json(body): Json<schema::HostAlertBody>,
) -> Result<Reply, ApiError> {
    checked(&key)?;
    let what = body.what.trim().to_owned();
    if what.is_empty() || what.chars().count() > WHAT_MAX {
        return Err(ApiError::Invalid(format!("what is 1 to {WHAT_MAX} characters")));
    }
    let why = body.why.unwrap_or_default().trim().to_owned();
    if why.chars().count() > WHY_MAX {
        return Err(ApiError::Invalid(format!("why is at most {WHY_MAX} characters")));
    }
    if let Some(ttl) = body.ttl_seconds
        && !(1..=TTL_MAX).contains(&ttl)
    {
        return Err(ApiError::Invalid(format!("ttl_seconds is 1 to {TTL_MAX}")));
    }
    let now = call.now();
    let deps = Arc::clone(&call.deps);
    let stored = key.clone();
    let ttl = body.ttl_seconds;
    let raised = tokio::task::spawn_blocking(move || {
        let db = deps.db();
        host_alerts::put(&db, &stored, &what, &why, ttl, now)
    })
    .await
    .map_err(Error::internal)??;
    // The audit row names the key and never the text: a caller's words are not the audit's to keep.
    ok(view(&raised))
}

#[utoipa::path(
    delete,
    path = "/host-alerts/{key}",
    tag = "panel",
    params(("key" = String, Path, min_length = 1, max_length = 64)),
    responses(
        (status = 200, description = "The alert is gone; clearing a key that is not raised answers cleared: false", body = schema::HostAlertCleared),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn host_alert_delete(
    call: Call,
    Path(KeyPath { key }): Path<KeyPath>,
) -> Result<Reply, ApiError> {
    checked(&key)?;
    let cleared = {
        let db = call.deps.db();
        host_alerts::clear(&db, &key)?
    };
    ok(schema::HostAlertCleared { key, cleared })
}
```

Adapt to what `ok(...)` accepts (the existing handlers pass `json!({...})`; if `ok` takes a `serde_json::Value` or `impl Serialize`, use `ok(serde_json::to_value(view(&raised))?)` / `json!` accordingly) and to the exact `Target::Param` and `routes!` import paths used in `routes/panel.rs`/`routes/settings.rs`. Add `pub mod host_alerts;` and `.merge(host_alerts::router())` in `api/routes/mod.rs` beside the other groups. Do not call `loup_only`.

- [ ] **Step 5: Add the snapshot field**

In `api/routes/reads.rs::snapshot`, after the `"dismissed"` insert:

```rust
    let open = crate::store::host_alerts::live(&deps.db(), at)?;
    read.insert(
        "host_alerts".into(),
        serde_json::to_value(open.iter().map(super::host_alerts::view).collect::<Vec<_>>())?,
    );
```

(`deps.db()` and the `?` conversions follow the file's neighbouring code; if the module path to `view` differs, import it.)

- [ ] **Step 6: Regenerate the contract and run the tests**

Run: `just openapi && cargo test --locked -p overlord --lib tests::api_host_alerts tests::api_server tests::api_openapi`
Expected: PASS. `tests::api_openapi` checks every mutation lists its 403/429 and that each 2xx the tests produce conforms to its declared schema; if it names a missing response, add it to the `#[utoipa::path]` block.

- [ ] **Step 7: Commit**

```bash
git add crates/overlord/src/api crates/overlord/src/tests/api_host_alerts.rs crates/overlord/src/tests/api_server.rs crates/overlord/src/tests/mod.rs openapi.json
git commit -m "feat(alerts): PUT/DELETE /api/host-alerts/{key} and host_alerts in the snapshot"
```

---

### Task 4: The Alerts band draws host alerts

**Files:**
- Modify: `packages/core/src/workspace/alerts.ts` (`Alert.remedy` nullable, `readAlerts` reads `snapshot.host_alerts`)
- Modify: `web/src/features/workspace/Alerts.tsx` (`AlertRow`: no remedy button when the alert has none)
- Modify: `packages/api/src/testing/fixtures/snapshot.json` (add `"host_alerts": []` beside `"dismissed": []`)
- Modify: `web/src/features/workspace/Alerts.stories.tsx` (a `HostAlert` story)
- Create: `packages/core/src/workspace/alerts.test.ts`
- Modify: `web/src/features/sessions/sessions.test.tsx` (one test next to the alerts test at ~line 609)
- Modify: other readers of `Alert.remedy` the typechecker flags (the home's Needs strip uses `stoppedRemedy`; check `grep -rn "\.remedy" web/src packages`)

**Interfaces:**
- Consumes: the `Snapshot.host_alerts: HostAlert[]` generated by `just web-gen` from Task 3's `openapi.json` (`{id, key, what, why, since, expires: string | null}`).
- Produces: `Alert.remedy: Remedy | null`; a host alert is `{ keys: [id], sessions: [], what, why, short: what, detail: null, remedy: null }`.

- [ ] **Step 1: Generate the client and write the failing tests**

Run `just web-gen`. Add `"host_alerts": []` beside `"dismissed": []` in `packages/api/src/testing/fixtures/snapshot.json` first (the generated zod `zSnapshot` requires the field; every test that parses the fixture needs it). Create `packages/core/src/workspace/alerts.test.ts`, building panels the way `packages/core/src/home/needs.test.ts` does (`readPanel(zSnapshot.parse({ ...fixture, … }))`):

```ts
// @vitest-environment jsdom
import { zSnapshot } from "@overlord/api/client/zod.gen";
import { readPanel } from "@overlord/api/snapshot";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { describe, expect, it } from "vitest";
import { readAlerts } from "./alerts";

const panelOf = (patch: Record<string, unknown>) => readPanel(zSnapshot.parse({ ...fixture, ...patch }));

const host = {
  id: "host:memory-pressure:1796644800.000",
  key: "memory-pressure",
  what: "builds paused",
  why: "memory at 82%: the oldest build keeps running",
  since: "2026-12-07T12:00:00Z",
  expires: "2026-12-07T12:02:00Z",
};

describe("readAlerts host alerts", () => {
  it("draws a host alert with its own words and no remedy", () => {
    const panel = panelOf({ host_alerts: [host] });
    const [alert] = readAlerts(panel, panel.vocab);
    expect(alert).toMatchObject({
      keys: [host.id],
      sessions: [],
      what: "builds paused",
      why: "memory at 82%: the oldest build keeps running",
      short: "builds paused",
      detail: null,
      remedy: null,
    });
  });

  it("leaves a dismissed episode out and shows the next episode of the same key", () => {
    const dismissed = panelOf({ host_alerts: [host], dismissed: [host.id] });
    expect(readAlerts(dismissed, dismissed.vocab)).toEqual([]);
    const next = { ...host, id: "host:memory-pressure:1796648400.000" };
    const again = panelOf({ host_alerts: [next], dismissed: [host.id] });
    expect(readAlerts(again, again.vocab)).toHaveLength(1);
  });
});
```

In `web/src/features/sessions/sessions.test.tsx` next to the test at ~line 609, add one that patches `snapshot.host_alerts = [host]` in the fixture the same way it patches `status.incidents`, renders, and asserts: the region "Alerts" shows `builds paused`, there is **no** "Ask the lead to …" button for it, the Dismiss button `Dismiss until it recurs: builds paused` is present, and clicking it POSTs `/api/alerts/${encodeURIComponent(host.id)}/dismiss` with `query: { project: PROJECT }`. No existing web test clicks Dismiss, so register that route in the test's fake-daemon route table (`serve(...)` from `@overlord/api/testing/fakeOverlordd` answers only the `"METHOD /path"` keys it is given and fails the test on any other request; see how the prompt test above it registers `POST /api/sessions/Lead/prompt`), and confirm the encoding the generated client really sends by looking at the recorded `calls` entry before pinning it. Build the snapshot with `zSnapshot.parse({ ...fixture, host_alerts: [host] })` (`host` as above, with `id` `host:memory-pressure:1796644800.000`).

- [ ] **Step 2: Run the tests to verify they fail**

Run (from `web/`): `bun run test -- alerts sessions`
Expected: FAIL (`readAlerts` ignores `host_alerts`; typecheck of `host_alerts` may also fail until implemented).

- [ ] **Step 3: Implement**

`packages/core/src/workspace/alerts.ts`:
- `Alert.remedy: Remedy | null;` and extend the type's doc: "…and what the main session can be asked to do about it, none for an alert whose raiser (a host alert) has no remedy."
- In `readAlerts`, before the final `return`, append:
  ```ts
  for (const host of panel.snapshot.host_alerts) {
    found.push({
      sessions: [],
      detail: null,
      keys: [host.id],
      remedy: null,
      short: host.what,
      what: host.what,
      why: host.why,
    });
  }
  ```
  and update the function's doc comment to add "and the host alerts a process outside overlordd raised through the API (`PUT /api/host-alerts/{key}`)".

`web/src/features/workspace/Alerts.tsx` in `AlertRow`: `{main === null || a.remedy === null ? null : <AskMain main={main} remedy={a.remedy} />}`.

Run `cd web && bun run typecheck` and fix each other reader of `remedy` it flags (a `Remedy | null` there should render nothing for null; do not invent a remedy).

`packages/api/src/testing/fixtures/snapshot.json`: add `"host_alerts": []` next to `"dismissed": []` (line ~627).

`web/src/features/workspace/Alerts.stories.tsx`: add

```tsx
const HOST: Alert = {
  detail: null,
  keys: ["host:memory-pressure:1796644800.000"],
  remedy: null,
  sessions: [],
  short: "builds paused",
  what: "builds paused",
  why: "memory at 82%: the oldest build keeps running",
};
```
and a story `export const Host: Story = { args: { alerts: [HOST] } };` in the file's existing story style.

- [ ] **Step 4: Run the checks**

Run (from `web/`): `bun run lint && bun run typecheck && bun run test -- alerts sessions`
Expected: PASS. `readAlerts` has one consumer, `useSessionsPage`, so host alerts draw on the Sessions page's Alerts band only (like every other alert); the home's Needs strip reads stopped sessions directly and is unchanged. If the typecheck names another place that builds a whole `Snapshot` literal, add `host_alerts: []` there.

- [ ] **Step 5: Commit**

```bash
git add packages web
git commit -m "feat(web): the Alerts band draws host alerts, dismissable, with no remedy"
```

---

### Task 5: Docs and the container guard that raises the alert

**Files:**
- Modify: `README.md` (API section ~line 301: one subsection "Host alerts")
- Modify: `docs/FEATURES.md` (a row in "Alerts and stopped sessions")
- Modify: `docker-compose.yml` (limits, healthcheck, jobs)
- Create: `docker/disk-gc`, `docker/mem-guard`, `docker/mem-guard.inner`
- Create: `docker/launchd/com.overlord.disk-gc.plist`, `docker/launchd/com.overlord.mem-guard.plist`

**Interfaces:**
- Consumes: the wire contract of Task 3. The watcher reads the API token from `$OVERLORD_STATE_DIR/api-token` (the image sets `OVERLORD_STATE_DIR=/home/overlord/.local/state/overlord`; the daemon's `OVERLORD_ROOT` is the different `/home/overlord/.local/share/overlord`).

- [ ] **Step 1: Copy the deployed guard files out of the server**

These three scripts and the compose edits were written and tested on the server (`~/overlord-docker`); the repo has no copy. Copy them verbatim, then work on the repo copies:

```bash
scp server:overlord-docker/docker/disk-gc docker/disk-gc
scp server:overlord-docker/docker/mem-guard docker/mem-guard
scp server:overlord-docker/docker/mem-guard.inner docker/mem-guard.inner
chmod +x docker/disk-gc docker/mem-guard
scp server:overlord-docker/docker-compose.yml /tmp/server-compose.yml
diff docker-compose.yml /tmp/server-compose.yml
```

Bring from the server compose into `docker-compose.yml`: on the `overlord` service the `cpus`, `mem_limit`, `memswap_limit`, `pids_limit` lines with their comment, the `healthcheck:` block (unhealthy at 98% disk), and `CARGO_BUILD_JOBS: ${CARGO_BUILD_JOBS:-2}`. Take nothing else from the diff (the server copy may differ in unrelated lines; if it does, leave them).

- [ ] **Step 2: Make the watcher raise and clear the alert through the API**

In `docker/mem-guard.inner`:

1. Near the other settings add:
   ```sh
   API=${OVERLORD_URL:-http://127.0.0.1:7380}
   ALERT_KEY=${ALERT_KEY:-memory-pressure}
   ALERT_TTL=${ALERT_TTL:-120}
   TOKEN_FILE=${TOKEN_FILE:-${OVERLORD_STATE_DIR:-/home/overlord/.local/state/overlord}/api-token}
   ```
2. Add two functions after `log()`:
   ```sh
   # Raise (or renew) the host alert the app shows; a failure is only logged: the pause does not depend on it. The
   # alert lapses ALERT_TTL seconds after the last renewal, so a watcher that dies leaves no stale alert.
   alert_raise() {
     tok=$(cat "$TOKEN_FILE" 2>/dev/null) || { log "no API token at $TOKEN_FILE: no alert"; return 0; }
     curl -fsS -m 5 -X PUT -H "Authorization: Bearer $tok" -H 'Content-Type: application/json' \
       --data "{\"what\":\"builds paused: container memory at $1%\",\"why\":\"$2\",\"ttl_seconds\":$ALERT_TTL}" \
       "$API/api/host-alerts/$ALERT_KEY" >/dev/null 2>&1 || log "could not raise the host alert"
   }
   alert_clear() {
     tok=$(cat "$TOKEN_FILE" 2>/dev/null) || return 0
     curl -fsS -m 5 -X DELETE -H "Authorization: Bearer $tok" "$API/api/host-alerts/$ALERT_KEY" >/dev/null 2>&1 || log "could not clear the host alert"
   }
   ```
3. In the pause branch (where it currently calls `timeout 10 overlord notify …`) call `alert_raise "$p" "The oldest build keeps running; the rest resume at ${RESUME}%."` (keep the existing `overlord notify` line after it).
4. While paused, renew once per `ALERT_TTL / 2` seconds: in the paused branch, before the `sleep`, add
   ```sh
   if [ $((now - renewed)) -ge $((ALERT_TTL / 2)) ]; then alert_raise "$p" "The oldest build keeps running; the rest resume at ${RESUME}%."; renewed=$now; fi
   ```
   and set `renewed=$now` where the pause starts; initialise `renewed=0` with the other state variables.
5. In the resume branch and the MAX_PAUSE branch call `alert_clear`; in `cleanup()` also call `alert_clear` (a watcher that exits resumes its builds, so the alert is over).
6. In the "nothing to pause" announce branch (only one build running) raise the alert with `why` "Only one build is running, so nothing could be paused; the kernel is throttling." and clear it when `p` drops below `PAUSE` (where `noted=0` is set).

Check `sh -n docker/mem-guard.inner && bash -n docker/mem-guard && bash -n docker/disk-gc`, and `shellcheck docker/*` when `shellcheck` is installed (`brew install shellcheck`); fix what it reports other than SC2086/SC2046 on the intentional `kill -STOP $stops` lines already annotated.

- [ ] **Step 3: launchd templates**

Create `docker/launchd/com.overlord.mem-guard.plist` and `com.overlord.disk-gc.plist` from the two plists on the server (`~/Library/LaunchAgents/com.example.overlord-mem-guard.plist`, `com.example.overlord-disk-gc.plist`): rename the `Label`s to `com.overlord.mem-guard` / `com.overlord.disk-gc`, replace `/Users/admin/overlord-docker` with `@DEPLOY_DIR@` and every other `/Users/admin` with `@HOME@`. Each file's first line after the XML header is a comment: `<!-- Install: sed -e "s#@DEPLOY_DIR@#$PWD#g" -e "s#@HOME@#$HOME#g" docker/launchd/<name>.plist > ~/Library/LaunchAgents/<name>.plist && launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/<name>.plist -->`.

- [ ] **Step 4: Docs**

`README.md`, in "The daemon and its HTTP API" (~line 301), add a short subsection "Host alerts":

````markdown
### Host alerts

Anything that can make an HTTP request can put an alert on the panel: a watcher in the container, a host script, a
webhook relay. It shows in every workspace's Alerts band with a Dismiss button and tells no session.

```sh
curl -fsS -X PUT -H "Authorization: Bearer $(cat "$OVERLORD_STATE_DIR/api-token")" -H 'Content-Type: application/json' \
  -d '{"what":"disk almost full","why":"87% of /var/lib/docker","ttl_seconds":600}' \
  http://127.0.0.1:7380/api/host-alerts/disk-full
curl -fsS -X DELETE -H "Authorization: Bearer $(cat "$OVERLORD_STATE_DIR/api-token")" http://127.0.0.1:7380/api/host-alerts/disk-full
```

`key` is yours (letters, digits, `.`, `_`, `-`, up to 64): the same key renews one alert. `ttl_seconds` (1 to 86400) lets
the alert lapse if you stop renewing it; without it the alert stays until you `DELETE` it. A dismissed alert stays
hidden until its episode ends (cleared or lapsed) and the key is raised again. `docker/mem-guard` is one such caller: it
pauses cargo builds before the container runs out of memory and raises `memory-pressure` while they are paused.
````

`docs/FEATURES.md`, add a row to "Alerts and stopped sessions" in the table's format: ``| Host alerts: a process outside overlordd raises one over the API; Dismiss, no remedy | "builds paused: container memory at 82%" | — | — | `crates/overlord/src/api/routes/host_alerts.rs`, `packages/core/src/workspace/alerts.ts` |``.

- [ ] **Step 5: Verify**

Run: `sh -n docker/mem-guard.inner && bash -n docker/mem-guard docker/disk-gc && echo syntax-ok; git diff --stat docker-compose.yml`
Expected: `syntax-ok`; the compose diff shows only the limits, the healthcheck and the jobs default.

- [ ] **Step 6: Commit**

```bash
git add README.md docs/FEATURES.md docker-compose.yml docker/disk-gc docker/mem-guard docker/mem-guard.inner docker/launchd
git commit -m "feat(docker): memory guard raises a host alert; disk gc, limits and a disk-aware healthcheck"
```

---

### Task 6: Whole-repo checks

**Files:** none new.

- [ ] **Step 1: Rust gate**

Run: `just check` then `just test`
Expected: PASS; `committed_openapi_is_the_generated_document` is green (`openapi.json` matches), coverage at or above 92%.

- [ ] **Step 2: Web gate**

Run: `just web-gate`
Expected: PASS (lint, typecheck, coverage at 92, vigie-client-check).

- [ ] **Step 3: Commit any fixes the gates forced**

```bash
git add -A && git commit -m "fix(alerts): satisfy the gates"   # only if there is something to commit
```
