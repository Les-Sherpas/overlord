//! The main session sets and clears the secrets overlord reads itself ([`OVERLORD_SECRETS`]), behind two rules the
//! store enforces, never the prompt:
//!
//! - **One authorization per change.** The user alone (`overlord secret authorize`, a user-only verb) records a
//!   grant for one secret and one action ([`Action`]); the change it lets through spends it, so a second change needs
//!   a second grant. A grant lapses `secrets.authorization-ttl-seconds` after it was given.
//! - **A cooldown.** After a change is applied, the next one (any secret) waits `secrets.cooldown-seconds`; the
//!   refusal
//!   says how long is left. The cooldown reads the newest `applied` row of the audit, in the same transaction as the
//!   write, so two racing changes cannot both pass.
//!
//! Values are stored in the same rows `overlord secret set` writes, so every `${VAR}` consumer keeps working. Nothing
//! here returns, logs or journals a value, and no refusal names one: a name that is no secret of the registry is
//! audited as `(unknown)`, never as given, since a value pasted where the name goes would land in the audit.

use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::Serialize;

use super::store::{
    Journal, PutKind, SecretStore, hint_of, valid_name, valid_value, whole_seconds,
};
use super::{OVERLORD_SECRETS, PutOutcome, Scope, SecretRef};

/// How long after an applied change the next one is refused (`secrets.cooldown-seconds`, `overlordd.json`): the
/// self-service holds no workspace to read a stored setting from.
pub(crate) fn cooldown(env: &Env) -> i64 {
    crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::SECRET_COOLDOWN,
        crate::config::daemon::SECRET_COOLDOWN_DEFAULT,
    )
    .unwrap_or(crate::config::daemon::SECRET_COOLDOWN_DEFAULT)
}

/// How long a grant stays good if no change spends it (`secrets.authorization-ttl-seconds`).
pub(crate) fn authorization_ttl(env: &Env) -> i64 {
    crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::SECRET_AUTHORIZATION_TTL,
        crate::config::daemon::SECRET_AUTHORIZATION_TTL_DEFAULT,
    )
    .unwrap_or(crate::config::daemon::SECRET_AUTHORIZATION_TTL_DEFAULT)
}

/// How long an audit row is kept. The cooldown reads the audit, so this must stay far above the cooldown
/// (90 days against 15 minutes by default); the newest `applied` row is kept regardless ([`prune_audit`]).
pub const AUDIT_RETENTION_SECONDS: i64 = 90 * 24 * 60 * 60;

/// The most audit rows kept; refusals and applied changes share the rule, so a flood of refusals cannot grow the
/// table, and the oldest rows go first.
pub const AUDIT_MAX_ROWS: i64 = 5000;

/// What one grant lets the main session do to one secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Set,
    Clear,
}

impl Action {
    pub const fn name(self) -> &'static str {
        match self {
            Action::Set => "set",
            Action::Clear => "clear",
        }
    }
}

/// The secrets the main session may change: overlord's own registry, by scope and name.
pub fn registry_secret(scope: Scope, name: &str) -> Option<&'static SecretRef> {
    OVERLORD_SECRETS
        .all()
        .into_iter()
        .find(|secret| secret.scope == scope && secret.name == name)
}

fn registry_names() -> String {
    OVERLORD_SECRETS
        .all()
        .iter()
        .map(|secret| format!("{}/{}", secret.scope, secret.name))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The scope and name of a settings row id `secret.<scope>.<NAME>`; none for any other id.
pub fn secret_row_id(id: &str) -> Option<(Scope, &str)> {
    let (scope, name) = id.strip_prefix("secret.")?.split_once('.')?;
    Some((Scope::parse(scope)?, name))
}

/// The secret `scope`/`name`, refused unless the registry names it. The refusal echoes a name only once it is a valid
/// one (`valid_name` never echoes what it was given).
fn known(scope: Scope, name: &str) -> Result<&'static SecretRef, Error> {
    valid_name(name)?;
    registry_secret(scope, name).ok_or_else(|| {
        Error::refused(format!(
            "{scope}/{name} is not a secret overlord reads itself; the main session changes only {}",
            registry_names()
        ))
    })
}

/// What `authorize` recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Authorization {
    pub scope: Scope,
    pub name: String,
    pub action: Action,
    pub expires_ts: i64,
}

/// The user lets the main session make one change: `action` to `scope`/`name`. A second `authorize` of the same
/// change renews it; it is never two. The caller's gate (`Access::User`) has already proven who asks.
pub fn authorize(
    db: &Db,
    env: &Env,
    scope: Scope,
    name: &str,
    action: Action,
    granted_by: &str,
    now: f64,
) -> Result<Authorization, Error> {
    known(scope, name)?;
    let ts = whole_seconds(now);
    let expires_ts = ts + authorization_ttl(env);
    db.conn().execute(
        "INSERT INTO secret_tool_grant (scope, name, action, granted_by, granted_ts, expires_ts)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (scope, name, action) DO UPDATE SET
             granted_by=excluded.granted_by, granted_ts=excluded.granted_ts, expires_ts=excluded.expires_ts",
        params![scope.name(), name, action.name(), granted_by, ts, expires_ts],
    )?;
    Ok(Authorization {
        scope,
        name: name.to_owned(),
        action,
        expires_ts,
    })
}

/// One audit row: who tried what to which secret, who had authorized it, and how it ended. Never a value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditEntry {
    pub ts: i64,
    pub scope: String,
    pub name: String,
    pub action: String,
    pub by: String,
    pub authorized_by: Option<String>,
    /// `applied` or `refused`.
    pub outcome: String,
    /// Why it was refused; empty for an applied change.
    pub detail: String,
}

/// The audit, newest first.
pub fn audit(db: &Db) -> Result<Vec<AuditEntry>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT ts, scope, name, action, by, authorized_by, outcome, detail
           FROM secret_tool_audit ORDER BY ts DESC, id DESC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(AuditEntry {
                ts: r.get(0)?,
                scope: r.get(1)?,
                name: r.get(2)?,
                action: r.get(3)?,
                by: r.get(4)?,
                authorized_by: r.get(5)?,
                outcome: r.get(6)?,
                detail: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// What an applied change did to the stored row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    Added,
    Rotated,
    Cleared,
}

/// The change asked for: the value only a `Set` carries.
enum Change<'a> {
    Set(&'a str),
    Clear,
}

impl Change<'_> {
    fn action(&self) -> Action {
        match self {
            Change::Set(_) => Action::Set,
            Change::Clear => Action::Clear,
        }
    }
}

/// Who asks and when: the audit's `by`, and the clock.
#[derive(Debug, Clone, Copy)]
pub struct Asker<'a> {
    pub by: &'a str,
    pub now: f64,
}

/// Set `scope`/`name` to `value` for the main session. Refused unless the registry names the secret, a grant for this
/// change is live and no applied change is within the cooldown; the grant is spent by the write.
pub fn set(
    db: &Db,
    env: &Env,
    scope: Scope,
    name: &str,
    value: &str,
    asker: Asker<'_>,
) -> Result<Applied, Error> {
    apply(db, env, scope, name, &Change::Set(value), asker)
}

/// Clear `scope`/`name` for the main session, under the same rules as [`set`].
pub fn clear(
    db: &Db,
    env: &Env,
    scope: Scope,
    name: &str,
    asker: Asker<'_>,
) -> Result<Applied, Error> {
    apply(db, env, scope, name, &Change::Clear, asker)
}

/// Why a change was not made.
enum Refusal {
    Unauthorized,
    Expired,
    Cooldown { remaining: i64 },
    NotSet,
}

impl Refusal {
    fn text(&self, env: &Env, scope: Scope, name: &str, action: Action) -> String {
        match self {
            Refusal::Unauthorized => {
                let clear = if action == Action::Clear {
                    " --clear"
                } else {
                    ""
                };
                format!(
                    "{scope}/{name} cannot be changed: the user has not authorized this change. Ask them to run \
                     `overlord secret authorize --scope {scope} {name}{clear}`; it covers one change."
                )
            }
            Refusal::Expired => format!(
                "the user's authorization to {} {scope}/{name} lapsed after {} minutes unused: ask them to run \
                 `overlord secret authorize` again",
                action.name(),
                authorization_ttl(env) / 60
            ),
            Refusal::Cooldown { remaining } => format!(
                "a secret was changed less than {} minutes ago: wait {}m{:02}s before the next change (the user's \
                 authorization is kept)",
                cooldown(env) / 60,
                remaining / 60,
                remaining % 60
            ),
            Refusal::NotSet => format!("{scope}/{name} is not set: there is nothing to clear"),
        }
    }
}

fn record(
    conn: &Connection,
    ts: i64,
    target: (Scope, &str),
    action: Action,
    by: &str,
    authorized_by: Option<&str>,
    outcome: (&str, &str),
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO secret_tool_audit (ts, scope, name, action, by, authorized_by, outcome, detail)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            ts,
            target.0.name(),
            target.1,
            action.name(),
            by,
            authorized_by,
            outcome.0,
            outcome.1
        ],
    )?;
    prune_audit(conn, ts, AUDIT_MAX_ROWS)
}

/// Drop audit rows older than [`AUDIT_RETENTION_SECONDS`] and rows beyond the newest `max_rows`. The newest
/// `applied` row never goes: the cooldown in [`refusal_for`] reads it, and no cap may lift the cooldown.
fn prune_audit(conn: &Connection, now: i64, max_rows: i64) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM secret_tool_audit
          WHERE id IS NOT (SELECT id FROM secret_tool_audit WHERE outcome='applied' ORDER BY ts DESC, id DESC LIMIT 1)
            AND (ts < ?1 OR id <= (SELECT id FROM secret_tool_audit ORDER BY id DESC LIMIT 1 OFFSET ?2))",
        params![now - AUDIT_RETENTION_SECONDS, max_rows],
    )?;
    Ok(())
}

/// The refusal that applies to `grant` at `ts`, if one does: no grant, a lapsed one, the cooldown, a clear of a
/// secret that is not stored. In that order, so an unauthorized call never learns the cooldown.
fn refusal_for(
    conn: &Connection,
    env: &Env,
    grant: Option<&(String, i64)>,
    target: (Scope, &str),
    action: Action,
    ts: i64,
) -> rusqlite::Result<Option<Refusal>> {
    let Some((_, expires)) = grant else {
        return Ok(Some(Refusal::Unauthorized));
    };
    if ts >= *expires {
        return Ok(Some(Refusal::Expired));
    }
    let last: Option<i64> = conn.query_row(
        "SELECT max(ts) FROM secret_tool_audit WHERE outcome='applied'",
        [],
        |r| r.get(0),
    )?;
    let cooldown = cooldown(env);
    if let Some(last) = last
        && ts < last + cooldown
    {
        return Ok(Some(Refusal::Cooldown {
            remaining: last + cooldown - ts,
        }));
    }
    if action == Action::Clear {
        let stored = conn
            .query_row(
                "SELECT 1 FROM secrets WHERE scope=? AND name=?",
                params![target.0.name(), target.1],
                |_| Ok(()),
            )
            .optional()?;
        if stored.is_none() {
            return Ok(Some(Refusal::NotSet));
        }
    }
    Ok(None)
}

fn spend(conn: &Connection, target: (Scope, &str), action: Action) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM secret_tool_grant WHERE scope=? AND name=? AND action=?",
        params![target.0.name(), target.1, action.name()],
    )?;
    Ok(())
}

/// How [`apply_in_tx`] ended: the change made, or refused with the text the caller is told. A refusal still commits
/// its audit row, so it is an outcome of the transaction, not an error that would roll it back.
enum TxOutcome {
    Applied(Applied),
    Refused(String),
}

/// A sealed value to store and its hint; none for a clear.
type SealedChange = Option<(Vec<u8>, Option<String>)>;

/// The transaction: the grant, the cooldown, the write, the audit row. A refusal commits its audit row and nothing
/// else, so the grant stays for the retry (a lapsed one goes).
fn apply(
    db: &Db,
    env: &Env,
    scope: Scope,
    name: &str,
    change: &Change<'_>,
    asker: Asker<'_>,
) -> Result<Applied, Error> {
    let action = change.action();
    let ts = whole_seconds(asker.now);
    if let Err(unknown) = known(scope, name) {
        refuse_unknown(db, ts, scope, action, asker.by)?;
        return Err(unknown);
    }
    let sealed = match change {
        Change::Set(value) => {
            valid_value(value)?;
            Some((
                SecretStore::new(db, env).seal(scope, name, value)?,
                hint_of(value),
            ))
        }
        Change::Clear => None,
    };
    let outcome =
        db.tx(|conn| apply_in_tx(conn, env, (scope, name), action, ts, asker.by, &sealed))?;
    match outcome {
        TxOutcome::Applied(applied) => Ok(applied),
        TxOutcome::Refused(text) => Err(Error::refused(text)),
    }
}

/// Audit a change to a secret the registry does not name: refused, under `(unknown)` so no caller-chosen name is kept.
fn refuse_unknown(
    db: &Db,
    ts: i64,
    scope: Scope,
    action: Action,
    by: &str,
) -> rusqlite::Result<()> {
    record(
        db.conn(),
        ts,
        (scope, "(unknown)"),
        action,
        by,
        None,
        ("refused", "not a secret overlord reads itself"),
    )
}

/// [`apply`]'s transaction on `conn`: the grant read, a refusal audited (a lapsed grant spent), else the grant spent,
/// the write or the clear, and the applied audit row.
fn apply_in_tx(
    conn: &Connection,
    env: &Env,
    target: (Scope, &str),
    action: Action,
    ts: i64,
    by: &str,
    sealed: &SealedChange,
) -> Result<TxOutcome, Error> {
    let (scope, name) = target;
    let grant: Option<(String, i64)> = conn
        .query_row(
            "SELECT granted_by, expires_ts FROM secret_tool_grant WHERE scope=? AND name=? AND action=?",
            params![scope.name(), name, action.name()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let authorized_by = grant.as_ref().map(|(by, _)| by.as_str());
    if let Some(refusal) = refusal_for(conn, env, grant.as_ref(), target, action, ts)? {
        let text = refusal.text(env, scope, name, action);
        record(
            conn,
            ts,
            target,
            action,
            by,
            authorized_by,
            ("refused", &text),
        )?;
        if matches!(refusal, Refusal::Expired) {
            spend(conn, target, action)?;
        }
        return Ok(TxOutcome::Refused(text));
    }
    spend(conn, target, action)?;
    let journal = Journal { ts, by };
    let applied = if let Some((sealed, hint)) = sealed {
        let put =
            SecretStore::write_on(conn, target, sealed, hint.as_deref(), PutKind::Set, journal)?;
        if put == PutOutcome::Added {
            Applied::Added
        } else {
            Applied::Rotated
        }
    } else {
        SecretStore::remove_on(conn, target, journal)?;
        Applied::Cleared
    };
    record(conn, ts, target, action, by, authorized_by, ("applied", ""))?;
    Ok(TxOutcome::Applied(applied))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_core::Env;
    use overlord_db::{Db, testdb};

    use super::{
        AUDIT_RETENTION_SECONDS, Action, Applied, Asker, audit, authorize, clear, prune_audit,
        secret_row_id, set,
    };
    use crate::secrets::age::tests::Keys;
    use crate::secrets::store::{EventKind, SecretStore};
    use crate::secrets::{OVERLORD_SECRETS, Scope};

    const T0: f64 = 1_800_000_000.0;
    const COOLDOWN: f64 = 900.0;
    const GRANT_LAPSE: f64 = 1800.0;
    const VALUE: &str = "tok-0123456789-abcdef-LEAK";
    const NAME: &str = OVERLORD_SECRETS.slack_user_token.name;
    const OTHER: &str = OVERLORD_SECRETS.ntfy_token.name;

    fn asker(now: f64) -> Asker<'static> {
        Asker { by: "Main", now }
    }

    fn grant(db: &Db, name: &str, action: Action, now: f64) {
        authorize(
            db,
            &Env::empty(),
            Scope::Perso,
            name,
            action,
            "the user",
            now,
        )
        .unwrap();
    }

    fn stored(keys: &Keys, db: &Db, name: &str) -> Option<String> {
        let store = SecretStore::new(db, &keys.env);
        store
            .stored_one(Scope::Perso, name)
            .unwrap()
            .map(|row| store.open(&row).unwrap())
    }

    /// Everything a refusal, the audit and the journal say, as one string to search for a value.
    fn trail(db: &Db, env: &Env, error: &str) -> String {
        let events = SecretStore::new(db, env).events(None, None).unwrap();
        format!("{error} {:?} {events:?}", audit(db).unwrap())
    }

    #[test]
    fn a_change_without_the_users_authorization_is_refused_and_audited() {
        let keys = Keys::new();
        let db = testdb();
        let e = set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(T0)).unwrap_err();
        assert!(
            e.message().contains("has not authorized this change"),
            "{}",
            e.message()
        );
        assert!(
            e.message()
                .contains(format!("overlord secret authorize --scope perso {NAME}").as_str())
        );
        assert_eq!(stored(&keys, &db, NAME), None);
        let log = audit(&db).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(
            (log[0].outcome.as_str(), log[0].by.as_str()),
            ("refused", "Main")
        );
        assert!(!trail(&db, &keys.env, e.message()).contains(VALUE));
    }

    #[test]
    fn an_authorized_change_is_stored_where_secret_set_stores_it_and_spends_the_grant() {
        let keys = Keys::new();
        let db = testdb();
        grant(&db, NAME, Action::Set, T0);
        let applied = set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(T0 + 60.0)).unwrap();
        assert_eq!(applied, Applied::Added);
        assert_eq!(stored(&keys, &db, NAME).as_deref(), Some(VALUE));
        let events = SecretStore::new(&db, &keys.env)
            .events(Some(Scope::Perso), Some(NAME))
            .unwrap();
        assert_eq!(
            (events[0].kind, events[0].by.as_str()),
            (EventKind::Set, "Main")
        );
        let log = audit(&db).unwrap();
        assert_eq!(
            (log[0].outcome.as_str(), log[0].authorized_by.as_deref()),
            ("applied", Some("the user"))
        );
        // The grant is spent: the same change again, after the cooldown, needs a new one.
        let e = set(
            &db,
            &keys.env,
            Scope::Perso,
            NAME,
            "another",
            asker(T0 + 60.0 + COOLDOWN),
        )
        .unwrap_err();
        assert!(
            e.message().contains("has not authorized"),
            "{}",
            e.message()
        );
        assert_eq!(stored(&keys, &db, NAME).as_deref(), Some(VALUE));
        assert!(!trail(&db, &keys.env, e.message()).contains("another"));
        assert!(!trail(&db, &keys.env, e.message()).contains(VALUE));
    }

    #[test]
    fn the_cooldown_refuses_the_next_change_with_the_time_left_and_keeps_the_grant() {
        let keys = Keys::new();
        let db = testdb();
        grant(&db, NAME, Action::Set, T0);
        set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(T0)).unwrap();
        grant(&db, OTHER, Action::Set, T0 + 60.0);
        let e = set(
            &db,
            &keys.env,
            Scope::Perso,
            OTHER,
            "second",
            asker(T0 + 60.0),
        )
        .unwrap_err();
        assert!(e.message().contains("wait 14m00s"), "{}", e.message());
        assert_eq!(stored(&keys, &db, OTHER), None);
        // The refusal kept the grant: the retry at the cooldown's end lands.
        let landed = set(
            &db,
            &keys.env,
            Scope::Perso,
            OTHER,
            "second",
            asker(T0 + COOLDOWN),
        )
        .unwrap();
        assert_eq!(landed, Applied::Added);
        assert_eq!(stored(&keys, &db, OTHER).as_deref(), Some("second"));
        let outcomes: Vec<_> = audit(&db).unwrap().into_iter().map(|e| e.outcome).collect();
        assert_eq!(outcomes, ["applied", "refused", "applied"]);
    }

    #[test]
    fn a_refused_change_does_not_start_the_cooldown() {
        let keys = Keys::new();
        let db = testdb();
        assert!(set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(T0)).is_err());
        grant(&db, NAME, Action::Set, T0);
        set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(T0 + 1.0)).unwrap();
    }

    #[test]
    fn a_grant_unused_past_its_lapse_is_refused_and_removed() {
        let keys = Keys::new();
        let db = testdb();
        grant(&db, NAME, Action::Set, T0);
        let late = T0 + GRANT_LAPSE;
        let e = set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(late)).unwrap_err();
        assert!(e.message().contains("lapsed"), "{}", e.message());
        let e = set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(late)).unwrap_err();
        assert!(
            e.message().contains("has not authorized"),
            "{}",
            e.message()
        );
        assert_eq!(stored(&keys, &db, NAME), None);
    }

    #[test]
    fn a_grant_covers_its_action_and_its_secret_only() {
        let keys = Keys::new();
        let db = testdb();
        grant(&db, NAME, Action::Clear, T0);
        for name in [NAME, OTHER] {
            let e = set(&db, &keys.env, Scope::Perso, name, VALUE, asker(T0)).unwrap_err();
            assert!(
                e.message().contains("has not authorized"),
                "{}",
                e.message()
            );
        }
    }

    #[test]
    fn a_name_the_registry_does_not_know_is_refused_and_never_audited_as_given() {
        let keys = Keys::new();
        let db = testdb();
        let e = authorize(
            &db,
            &Env::empty(),
            Scope::Perso,
            "ANTHROPIC_API_KEY",
            Action::Set,
            "the user",
            T0,
        )
        .unwrap_err();
        assert!(
            e.message().contains("not a secret overlord reads itself"),
            "{}",
            e.message()
        );
        let pasted = format!("not a name {VALUE}");
        for name in ["ANTHROPIC_API_KEY", pasted.as_str()] {
            let e = set(&db, &keys.env, Scope::Perso, name, VALUE, asker(T0)).unwrap_err();
            assert!(!e.message().contains(VALUE), "{}", e.message());
        }
        // Right name, wrong scope.
        let e = set(&db, &keys.env, Scope::Work, NAME, VALUE, asker(T0)).unwrap_err();
        assert!(
            e.message().contains("not a secret overlord reads itself"),
            "{}",
            e.message()
        );
        let log = audit(&db).unwrap();
        assert_eq!(log.len(), 3);
        assert!(
            log.iter()
                .all(|e| e.name == "(unknown)" && e.outcome == "refused")
        );
        assert!(!trail(&db, &keys.env, "").contains(VALUE));
        assert_eq!(stored(&keys, &db, "ANTHROPIC_API_KEY"), None);
    }

    #[test]
    fn clearing_needs_its_own_grant_and_cooldown_and_a_stored_value() {
        let keys = Keys::new();
        let db = testdb();
        grant(&db, NAME, Action::Clear, T0);
        let e = clear(&db, &keys.env, Scope::Perso, NAME, asker(T0)).unwrap_err();
        assert!(e.message().contains("nothing to clear"), "{}", e.message());
        grant(&db, NAME, Action::Set, T0);
        set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(T0)).unwrap();
        let e = clear(&db, &keys.env, Scope::Perso, NAME, asker(T0 + 10.0)).unwrap_err();
        assert!(e.message().contains("wait 14m50s"), "{}", e.message());
        let cleared = clear(&db, &keys.env, Scope::Perso, NAME, asker(T0 + COOLDOWN)).unwrap();
        assert_eq!(cleared, Applied::Cleared);
        assert_eq!(stored(&keys, &db, NAME), None);
        let kinds: Vec<_> = SecretStore::new(&db, &keys.env)
            .events(Some(Scope::Perso), Some(NAME))
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert_eq!(kinds, [EventKind::Delete, EventKind::Set]);
    }

    #[test]
    fn an_invalid_value_is_refused_without_spending_the_grant() {
        let keys = Keys::new();
        let db = testdb();
        grant(&db, NAME, Action::Set, T0);
        let e = set(&db, &keys.env, Scope::Perso, NAME, "", asker(T0)).unwrap_err();
        assert!(e.message().contains("empty"), "{}", e.message());
        set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(T0)).unwrap();
    }

    #[test]
    fn a_settings_row_id_names_its_scope_and_secret() {
        assert_eq!(
            secret_row_id("secret.perso.NTFY_TOKEN"),
            Some((Scope::Perso, "NTFY_TOKEN"))
        );
        assert_eq!(secret_row_id("secret.other.NTFY_TOKEN"), None);
        assert_eq!(secret_row_id("merge.admin"), None);
    }

    fn insert_audit(db: &Db, ts: i64, outcome: &str) {
        db.conn()
            .execute(
                "INSERT INTO secret_tool_audit (ts, scope, name, action, by, outcome) VALUES (?, 'perso', 'n', 'set', 'Main', ?)",
                rusqlite::params![ts, outcome],
            )
            .unwrap();
    }

    #[test]
    fn audit_rows_past_the_window_are_removed_and_recent_ones_stay() {
        let db = testdb();
        let now = 1_800_000_000;
        insert_audit(&db, now - AUDIT_RETENTION_SECONDS - 1, "refused");
        insert_audit(&db, now - AUDIT_RETENTION_SECONDS + 1, "refused");
        prune_audit(db.conn(), now, 100).unwrap();
        let rows = audit(&db).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].ts, now - AUDIT_RETENTION_SECONDS + 1);
    }

    #[test]
    fn the_audit_row_cap_keeps_the_newest_rows() {
        let db = testdb();
        let now = 1_800_000_000;
        for i in 0..10 {
            insert_audit(&db, now - 100 + i, "refused");
        }
        prune_audit(db.conn(), now, 3).unwrap();
        let ts: Vec<i64> = audit(&db).unwrap().iter().map(|r| r.ts).collect();
        assert_eq!(ts, vec![now - 91, now - 92, now - 93]);
    }

    #[test]
    fn the_newest_applied_row_survives_window_and_cap_so_the_cooldown_still_reads_it() {
        let db = testdb();
        let now = 1_800_000_000;
        insert_audit(&db, now - AUDIT_RETENTION_SECONDS - 10, "applied");
        for i in 0..5 {
            insert_audit(&db, now - 50 + i, "refused");
        }
        prune_audit(db.conn(), now, 2).unwrap();
        let rows = audit(&db).unwrap();
        assert!(rows.iter().any(|r| r.outcome == "applied"));
        assert_eq!(rows.len(), 3);
        // The audit must outlive the cooldown it is read through: 90 days against the default 15 minutes.
        const { assert!(AUDIT_RETENTION_SECONDS > 1000 * 900) };
    }

    #[test]
    fn writing_an_audit_row_prunes_and_no_value_reaches_the_audit() {
        let keys = Keys::new();
        let db = testdb();
        let old = T0 - 90.0 * 86_400.0 - 10.0;
        let err = set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(old)).unwrap_err();
        assert_eq!(audit(&db).unwrap().len(), 1);
        let err2 = set(&db, &keys.env, Scope::Perso, NAME, VALUE, asker(T0)).unwrap_err();
        let rows = audit(&db).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].ts, 1_800_000_000);
        assert!(!trail(&db, &keys.env, &format!("{err} {err2}")).contains(VALUE));
    }
}
