//! Which guard rules a session's guard skips: a rule's own Settings switch (`guard.rule.<id>`, on unless stored `off`,
//! for every session of the workspace, the main one included), and the passes the user gives one session from a refused
//! call's card (migration 118's `guard_rule_grant`): `once` for that exact call, spent by the check it lets through;
//! `minutes` until it lapses; `session` until the session ends. Only the user's signed-in panel gives or ends a pass
//! (`crate::api::routes::blockers`); `guard facts` hands the asking session its own, and `guard grant-spend` spends a
//! `once` pass the session's guard used.

use overlord_core::Error;
use overlord_core::guard::Rule;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use crate::store::stored::{stored_with_prefix, value_of};

/// The prefix of a rule's switch: `guard.rule.opaque-script`.
pub const SWITCH_PREFIX: &str = "guard.rule.";
/// How long an "Allow for 30 min" pass lasts, in minutes.
pub const PASS_MINUTES: u32 = 30;

/// The setting id of `rule`'s switch.
pub fn switch_id(rule: Rule) -> String {
    format!("{SWITCH_PREFIX}{}", rule.as_str())
}

/// The rule a `guard.rule.<id>` setting id switches; none for any other id, `process-queue`'s included.
pub fn switch_rule(id: &str) -> Option<Rule> {
    Rule::parse(id.strip_prefix(SWITCH_PREFIX)?).filter(|r| Rule::refusing().any(|x| x == *r))
}

/// Whether `rule`'s switch is on in `key`: on unless `off` is stored.
pub fn switched_on(db: &Db, key: &str, rule: Rule) -> Result<bool, Error> {
    Ok(value_of(db, key, &switch_id(rule))?.as_deref() != Some("off"))
}

/// The rules whose switch is off in `key`.
pub fn switched_off(db: &Db, key: &str) -> Result<Vec<Rule>, Error> {
    Ok(stored_with_prefix(db, key, SWITCH_PREFIX)?
        .into_iter()
        .filter(|(_, value)| value == "off")
        .filter_map(|(id, _)| switch_rule(&id))
        .collect())
}

/// How long a pass lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// The refused call, once.
    Once,
    /// [`PASS_MINUTES`] from the click.
    Minutes,
    /// Until the session ends.
    Session,
}

impl Scope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Scope::Once => "once",
            Scope::Minutes => "minutes",
            Scope::Session => "session",
        }
    }

    fn parse(text: &str) -> Option<Scope> {
        [Scope::Once, Scope::Minutes, Scope::Session]
            .into_iter()
            .find(|s| s.as_str() == text)
    }
}

/// One live pass.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct RuleGrant {
    pub id: i64,
    pub session: String,
    /// The rule id (`opaque-script`).
    pub rule: String,
    #[schema(inline)]
    pub scope: Scope,
    /// A `once` pass's call, as the card shows it; null otherwise.
    #[schema(required = true)]
    pub call: Option<String>,
    pub granted_by: String,
    pub granted_ts: f64,
    /// A `minutes` pass's end; null otherwise.
    #[schema(required = true)]
    pub expires_ts: Option<f64>,
}

/// The passes no spend, revoke, lapse or session end has ended, in `key` (of `session` alone when named), oldest first.
pub fn live(db: &Db, key: &str, session: Option<&str>, now: f64) -> Result<Vec<RuleGrant>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT g.id, g.session, g.rule, g.scope, g.call, g.granted_by, g.granted_ts, g.expires_ts
           FROM guard_rule_grant g
          WHERE g.workspace = ?1 AND g.ended_ts IS NULL AND (?2 IS NULL OR g.session = ?2)
            AND (g.expires_ts IS NULL OR g.expires_ts > ?3)
            AND (g.scope != 'session' OR EXISTS (
                  SELECT 1 FROM sessions s
                   WHERE s.workspace = g.workspace AND s.name = g.session
                     AND s.retired_ts IS NULL AND s.gone_ts IS NULL AND s.created_ts <= g.granted_ts))
          ORDER BY g.granted_ts, g.id",
    )?;
    let rows = stmt
        .query_map(params![key, session, now], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, f64>(6)?,
                r.get::<_, Option<f64>>(7)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(id, session, rule, scope, call, granted_by, granted_ts, expires_ts)| {
                Some(RuleGrant {
                    id,
                    session,
                    rule,
                    scope: Scope::parse(&scope)?,
                    call,
                    granted_by,
                    granted_ts,
                    expires_ts,
                })
            },
        )
        .collect())
}

/// A pass to give: the rule, how long, and the refused call a `once` pass names.
#[derive(Debug, Clone, Copy)]
pub struct NewPass<'a> {
    pub rule: Rule,
    pub scope: Scope,
    pub call: &'a str,
}

/// What the user gives from a card: `session` may run past the pass's rule for its scope.
pub fn grant(
    db: &Db,
    key: &str,
    session: &str,
    NewPass { rule, scope, call }: NewPass<'_>,
    by: &str,
    now: f64,
) -> Result<RuleGrant, Error> {
    if Rule::refusing().all(|r| r != rule) {
        return Err(Error::refused(format!(
            "{} refuses nothing: there is no pass to give",
            rule.as_str()
        )));
    }
    let call = (scope == Scope::Once).then(|| call.to_owned());
    let expires_ts = (scope == Scope::Minutes).then_some(now + 60.0 * f64::from(PASS_MINUTES));
    db.conn().execute(
        "INSERT INTO guard_rule_grant (workspace, session, rule, scope, call, granted_by, granted_ts, expires_ts)
         VALUES (?,?,?,?,?,?,?,?)",
        params![key, session, rule.as_str(), scope.as_str(), call, by, now, expires_ts],
    )?;
    Ok(RuleGrant {
        id: db.conn().last_insert_rowid(),
        session: session.to_owned(),
        rule: rule.as_str().to_owned(),
        scope,
        call,
        granted_by: by.to_owned(),
        granted_ts: now,
        expires_ts,
    })
}

/// End pass `id` early. False when it had already ended.
pub fn revoke(db: &Db, key: &str, id: i64, now: f64) -> Result<bool, Error> {
    let changed = db.conn().execute(
        "UPDATE guard_rule_grant SET ended_ts = ?, ended_how = 'revoked'
          WHERE workspace = ? AND id = ? AND ended_ts IS NULL",
        params![now, key, id],
    )?;
    Ok(changed > 0)
}

/// Spend `session`'s oldest live `once` pass for `call` under `rule`: the check it let through. False when none holds.
pub fn spend_once(
    db: &Db,
    key: &str,
    session: &str,
    rule: &str,
    call: &str,
    now: f64,
) -> Result<bool, Error> {
    let id: Option<i64> = db
        .conn()
        .query_row(
            "SELECT id FROM guard_rule_grant
              WHERE workspace = ? AND session = ? AND rule = ? AND scope = 'once' AND call = ? AND ended_ts IS NULL
              ORDER BY granted_ts, id LIMIT 1",
            params![key, session, rule, call],
            |r| r.get(0),
        )
        .optional()?;
    let Some(id) = id else {
        return Ok(false);
    };
    db.conn().execute(
        "UPDATE guard_rule_grant SET ended_ts = ?, ended_how = 'spent' WHERE id = ?",
        params![now, id],
    )?;
    Ok(true)
}

/// What `session`'s guard skips in `key` at `now`: every rule whose switch is off and every rule a lasting pass covers,
/// and, apart, its `once` passes as (rule, call). No session proven: the switches alone.
pub fn skipped_for(
    db: &Db,
    key: &str,
    session: Option<&str>,
    now: f64,
) -> Result<(Vec<String>, Vec<OncePass>), Error> {
    let mut off: Vec<String> = switched_off(db, key)?
        .into_iter()
        .map(|r| r.as_str().to_owned())
        .collect();
    let mut once = Vec::new();
    if let Some(session) = session {
        for g in live(db, key, Some(session), now)? {
            match g.scope {
                Scope::Once => once.push(OncePass {
                    rule: g.rule,
                    call: g.call.unwrap_or_default(),
                }),
                Scope::Minutes | Scope::Session => off.push(g.rule),
            }
        }
    }
    off.sort();
    off.dedup();
    Ok((off, once))
}

/// A `once` pass as the guard reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OncePass {
    pub rule: String,
    pub call: String,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

    use overlord_db::testdb;

    use super::*;
    use crate::store::stored::store_value;

    const KEY: &str = "/test/rule-grants";
    const T0: f64 = 1_800_000_000.0;

    fn db() -> Db {
        let db = testdb();
        crate::store::workspaces::init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &crate::store::workspaces::WorkspaceFields::default(),
        )
        .unwrap();
        db
    }

    fn pass(rule: Rule, scope: Scope, call: &str) -> NewPass<'_> {
        NewPass { rule, scope, call }
    }

    fn session(db: &Db, name: &str, created: f64) {
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, created_ts) VALUES (?,?,?)",
                params![KEY, name, created],
            )
            .unwrap();
    }

    #[test]
    fn a_switch_is_on_until_stored_off_and_process_queue_has_none() {
        let db = db();
        assert!(switched_on(&db, KEY, Rule::OpaqueScript).unwrap());
        store_value(&db, KEY, "guard.rule.opaque-script", "off", T0).unwrap();
        assert!(!switched_on(&db, KEY, Rule::OpaqueScript).unwrap());
        assert_eq!(switched_off(&db, KEY).unwrap(), vec![Rule::OpaqueScript]);
        assert_eq!(switch_rule("guard.rule.process-queue"), None);
        assert_eq!(switch_rule("guard.push"), None);
    }

    #[test]
    fn a_minutes_pass_lapses_and_holds_only_for_its_session() {
        let db = db();
        session(&db, "Ann", T0);
        grant(
            &db,
            KEY,
            "Ann",
            pass(Rule::OpaqueScript, Scope::Minutes, "x"),
            "user",
            T0,
        )
        .unwrap();
        let (off, _) = skipped_for(&db, KEY, Some("Ann"), T0 + 60.0).unwrap();
        assert_eq!(off, vec!["opaque-script".to_owned()]);
        assert!(
            skipped_for(&db, KEY, Some("Bob"), T0 + 60.0)
                .unwrap()
                .0
                .is_empty()
        );
        let after = T0 + 60.0 * f64::from(PASS_MINUTES) + 1.0;
        assert!(
            skipped_for(&db, KEY, Some("Ann"), after)
                .unwrap()
                .0
                .is_empty()
        );
    }

    #[test]
    fn a_session_pass_ends_with_its_session() {
        let db = db();
        session(&db, "Ann", T0);
        grant(
            &db,
            KEY,
            "Ann",
            pass(Rule::KillPattern, Scope::Session, ""),
            "user",
            T0 + 1.0,
        )
        .unwrap();
        assert_eq!(
            skipped_for(&db, KEY, Some("Ann"), T0 + 2.0).unwrap().0,
            vec!["kill-pattern".to_owned()]
        );
        db.conn()
            .execute(
                "UPDATE sessions SET retired_ts = ? WHERE name = 'Ann'",
                [T0 + 3.0],
            )
            .unwrap();
        assert!(
            skipped_for(&db, KEY, Some("Ann"), T0 + 4.0)
                .unwrap()
                .0
                .is_empty()
        );
    }

    #[test]
    fn a_once_pass_is_spent_once_for_its_exact_call() {
        let db = db();
        session(&db, "Ann", T0);
        let g = grant(
            &db,
            KEY,
            "Ann",
            pass(Rule::OpaqueScript, Scope::Once, "./x.sh"),
            "user",
            T0,
        )
        .unwrap();
        let (off, once) = skipped_for(&db, KEY, Some("Ann"), T0).unwrap();
        assert!(off.is_empty());
        assert_eq!(
            once,
            vec![OncePass {
                rule: "opaque-script".into(),
                call: "./x.sh".into()
            }]
        );
        assert!(!spend_once(&db, KEY, "Ann", "opaque-script", "./y.sh", T0).unwrap());
        assert!(!spend_once(&db, KEY, "Bob", "opaque-script", "./x.sh", T0).unwrap());
        assert!(spend_once(&db, KEY, "Ann", "opaque-script", "./x.sh", T0).unwrap());
        assert!(!spend_once(&db, KEY, "Ann", "opaque-script", "./x.sh", T0).unwrap());
        assert!(!revoke(&db, KEY, g.id, T0).unwrap());
    }

    #[test]
    fn a_revoked_pass_skips_nothing() {
        let db = db();
        session(&db, "Ann", T0);
        let g = grant(
            &db,
            KEY,
            "Ann",
            pass(Rule::GhAdmin, Scope::Session, ""),
            "user",
            T0,
        )
        .unwrap();
        assert!(revoke(&db, KEY, g.id, T0 + 1.0).unwrap());
        assert!(live(&db, KEY, None, T0 + 2.0).unwrap().is_empty());
    }
}
