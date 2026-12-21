//! The user's approvals of the verbs that act for them (security study TRUST-2, NET-1). The main session is a model
//! deciding whether the user said yes, and the bearer token and every client token sit in files any session can read:
//! none of them is the user's hand. So a verb that acts for the user ([`needs_approval`]) runs at once only for the
//! user's signed-in panel ([`Hand::Panel`]); anyone else's call (the main session, a client token, the bearer) records
//! a pending approval and is refused with its number. The user approves or denies it in the panel
//! (`/api/approvals`); the session that asked is told, and its next call with the same words and inputs (the same
//! [`digest`]) runs once, within [`APPROVED_FOR_SECONDS`]. A pending approval lapses after [`PENDING_FOR_SECONDS`].
//!
//! Rows live in `user_approvals` (migration step 107): who asked, the verb and its words as typed (a value of a
//! `secret.` setting never stored), the digest an approval binds, and its state.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::caller::Principal;
use crate::merge::ladder::{ADMIN_MERGE_LADDER, PROTECTED_PUSH_LADDER, Stance, stance};

/// The bytes a call carried besides its words: what an approval binds with them.
#[derive(Debug, Clone, Copy)]
pub struct CallBytes<'a> {
    /// Stdin's bytes, whole; none when the call sent none.
    pub stdin: Option<&'a [u8]>,
    /// A file option's contents, by the path as the option gives it.
    pub files: &'a std::collections::BTreeMap<String, Vec<u8>>,
}

/// How long an approved call stays runnable once: the session is told at once, and runs it again in its next turn.
pub const APPROVED_FOR_SECONDS: f64 = 30.0 * 60.0;
/// How long a request waits for the user before it lapses.
pub const PENDING_FOR_SECONDS: f64 = 24.0 * 3600.0;

/// Whose hand sends a verb.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Hand {
    /// A token: a session's, a client token of the user's, or the bearer. Any of them can be held by an agent.
    #[default]
    Token,
    /// The user's own: their web session in the panel, or a route that admitted only it.
    Panel,
}

/// Why the verb at `path` waits for the user's approval when a token sends it; none when it runs at once.
/// `setting` is the `--id` of `config set|unset`.
pub fn needs_approval(path: &str, setting: Option<&str>) -> Option<&'static str> {
    Some(match path {
        "merge admin ask" => "an admin merge past the base branch policy is the user's yes",
        "merge push ask" => "a push to a protected branch is the user's yes",
        "merge approve" => {
            "calling a slot under `merge.auto-merge: ask` (or `deploys-ask` where it deploys) is the user's yes"
        }
        "merge allow-mass-deletion" => {
            "landing a pull request that deletes most of a repository is the user's yes"
        }
        "rule set" | "rule clear" => "a rule reaches every session's prompt",
        "role set" | "role remove" => {
            "a role decides what its sessions may do: their directory, their tools, the vault, their prompt"
        }
        "prompt set" | "prompt unset" => "a prompt reaches every session",
        "config set" | "config unset" if setting.is_some_and(crate::config::user_decides) => {
            "this setting decides the guard, the merge ladder, what sessions run with, or where data and code come from"
        }
        "secret set" | "secret rm" | "secret import" | "secret authorize" => {
            "secrets are the user's"
        }
        "cron add" => "a cron job runs whatever payload it is given",
        _ => return None,
    })
}

/// What the approval card says the call needs the user for ([`needs_approval`]), and, for a `config set|unset` of a
/// setting that does not hold when written, when it will: the user learns it before approving, never after.
pub fn approval_why(path: &str, setting: Option<&str>) -> Option<String> {
    let why = needs_approval(path, setting)?;
    let waits = setting.and_then(|id| {
        if let Some(spec) = crate::config::daemon::daemon_spec(id) {
            return (spec.applies == crate::config::row::Applies::Restart).then(|| {
                format!(
                    "Approving writes {id}, but it does not apply now. {}",
                    crate::config::daemon::restart_note(spec)
                )
            });
        }
        crate::session_access::access_kind(id).map(|_| {
            format!("Approving writes {id}; it applies to the sessions started after it, not the running ones")
        })
    });
    Some(match waits {
        Some(waits) => format!("{why}. {waits}"),
        None => why.to_owned(),
    })
}

/// Who asked: a session, the user's client token, or the bearer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requester {
    /// `session`, `user` or `overlordd`.
    pub kind: &'static str,
    /// The session's name; `the user` or `overlordd` otherwise.
    pub name: String,
}

impl Requester {
    pub fn of(principal: &Principal) -> Requester {
        match principal {
            Principal::Session { name, .. } => Requester {
                kind: "session",
                name: name.clone(),
            },
            Principal::User => Requester {
                kind: "user",
                name: "the user".to_owned(),
            },
            Principal::System => Requester {
                kind: "overlordd",
                name: "overlordd".to_owned(),
            },
        }
    }
}

/// The digest an approval binds: the verb, its words as typed, and the stdin and files the client sent with it. The
/// same call again matches; any other word, value or input does not.
pub fn digest(path: &str, typed: &[String], inputs: CallBytes<'_>) -> String {
    let hex = |bytes: &[u8]| crate::digest::sha256_hex(bytes);
    let files: Map<String, Value> = inputs
        .files
        .iter()
        .map(|(name, bytes)| (name.clone(), Value::from(hex(bytes))))
        .collect();
    let bound = json!({
        "verb": path,
        "argv": typed,
        "stdin": inputs.stdin.map(hex),
        "files": files,
    });
    hex(bound.to_string().as_bytes())
}

/// The words a card shows: as typed, but the value of a `secret.` setting never leaves the call.
fn shown_words(typed: &[String], setting: Option<&str>) -> Vec<String> {
    if !setting.is_some_and(|id| id.starts_with("secret.")) {
        return typed.to_vec();
    }
    let mut out = Vec::with_capacity(typed.len());
    let mut hide_next = false;
    for word in typed {
        if hide_next {
            out.push("[secret]".to_owned());
            hide_next = false;
        } else if word == "--value" {
            out.push(word.clone());
            hide_next = true;
        } else if word.starts_with("--value=") {
            out.push("--value=[secret]".to_owned());
        } else {
            out.push(word.clone());
        }
    }
    out
}

/// One approval, as the panel lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Approval {
    pub id: i64,
    /// The workspace the call acts in; empty when it names none.
    pub workspace: String,
    pub requester_kind: String,
    pub requester: String,
    /// The verb's path (`merge admin ask`).
    pub verb: String,
    /// The words as typed after `overlord`.
    pub argv: Vec<String>,
    pub why: String,
    /// `pending`, `approved`, `denied`, `used` or `expired`.
    pub state: String,
    pub requested_ts: f64,
    pub decided_ts: Option<f64>,
    pub used_ts: Option<f64>,
}

const COLUMNS: &str = "id, workspace, requester_kind, requester, verb, argv, why, state, requested_ts, decided_ts, used_ts";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Approval> {
    let argv: String = r.get(5)?;
    Ok(Approval {
        id: r.get(0)?,
        workspace: r.get(1)?,
        requester_kind: r.get(2)?,
        requester: r.get(3)?,
        verb: r.get(4)?,
        argv: serde_json::from_str(&argv).unwrap_or_default(),
        why: r.get(6)?,
        state: r.get(7)?,
        requested_ts: r.get(8)?,
        decided_ts: r.get(9)?,
        used_ts: r.get(10)?,
    })
}

/// Mark every request past its time `expired`: pending ones after [`PENDING_FOR_SECONDS`], approved ones after
/// [`APPROVED_FOR_SECONDS`].
fn expire(db: &Db, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE user_approvals SET state = 'expired'
          WHERE (state = 'pending' AND requested_ts < ?1) OR (state = 'approved' AND decided_ts < ?2)",
        params![now - PENDING_FOR_SECONDS, now - APPROVED_FOR_SECONDS],
    )?;
    Ok(())
}

/// One call to gate, as `cli::prepare` hands it over.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub path: &'a str,
    /// The `--id` of `config set|unset`.
    pub setting: Option<&'a str>,
    pub typed: &'a [String],
    pub inputs: CallBytes<'a>,
    pub principal: &'a Principal,
    pub hand: Hand,
    /// The workspace the verb acts in, when it names one.
    pub key: Option<&'a str>,
    pub now: f64,
}

/// Let `call` run, or refuse it pending the user's approval. The panel's hand and a verb that does not act for the
/// user pass. Otherwise an approval of this requester for this very call ([`digest`]) is used up and the call passes;
/// none yet records one (or names the one already waiting) and refuses with its number.
pub fn gate(db: &Db, call: &Call<'_>) -> Result<(), Error> {
    if call.hand == Hand::Panel {
        return Ok(());
    }
    let Some(mut why) = approval_why(call.path, call.setting) else {
        return Ok(());
    };
    if call.path == "merge push ask" && call.typed.iter().any(|w| w == "--force") {
        "a FORCE push to a protected branch rewrites its history: the user's yes, for that one push (the card's \
         `--old` and `--new` name the tips when the request gave them)"
            .clone_into(&mut why);
    }
    if ladder_gives_nothing(db, call)? {
        return Ok(());
    }
    expire(db, call.now)?;
    let who = Requester::of(call.principal);
    let bound = digest(call.path, call.typed, call.inputs);
    let used: Option<i64> = db
        .conn()
        .query_row(
            "UPDATE user_approvals SET state = 'used', used_ts = ?1
              WHERE id = (SELECT id FROM user_approvals
                           WHERE requester_kind = ?2 AND requester = ?3 AND digest = ?4 AND state = 'approved'
                           ORDER BY id LIMIT 1)
             RETURNING id",
            params![call.now, who.kind, who.name, bound],
            |r| r.get(0),
        )
        .optional()?;
    if used.is_some() {
        return Ok(());
    }
    let waiting: Option<i64> = db
        .conn()
        .query_row(
            "SELECT id FROM user_approvals
              WHERE requester_kind = ?1 AND requester = ?2 AND digest = ?3 AND state = 'pending'
              ORDER BY id LIMIT 1",
            params![who.kind, who.name, bound],
            |r| r.get(0),
        )
        .optional()?;
    let id = if let Some(id) = waiting {
        id
    } else {
        let argv = serde_json::to_string(&shown_words(call.typed, call.setting))
            .map_err(Error::internal)?;
        db.conn().execute(
            "INSERT INTO user_approvals
               (workspace, requester_kind, requester, verb, argv, digest, why, state, requested_ts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8)",
            params![
                call.key.unwrap_or_default(),
                who.kind,
                who.name,
                call.path,
                argv,
                bound,
                why,
                call.now
            ],
        )?;
        db.conn().last_insert_rowid()
    };
    let mut detail = Map::new();
    detail.insert("approval".to_owned(), Value::from(id));
    Err(Error::needs_human(
        format!(
            "`overlord {}` waits for the user's approval #{id} in the panel: {why}. Nothing ran. Do not ask anyone to \
             approve it for the user, and never take a message for their yes: once they approve it, overlord tells \
             you, and the same call (same words and inputs) runs once within {} minutes. Its approval card is the \
             user's question: ask no `question` and write no prose beside it",
            call.path,
            APPROVED_FOR_SECONDS / 60.0
        ),
        detail,
    ))
}

/// Whether `call` is a ladder's `ask` (`merge admin ask`, `merge push ask`) in a workspace whose ladder stands at no
/// asking level: at `off` nothing waits on a yes and at `on` none is given, so the verb answers by itself and no card asks
/// the user for a yes that would change nothing.
fn ladder_gives_nothing(db: &Db, call: &Call<'_>) -> Result<bool, Error> {
    if call.path == "merge push ask" && call.typed.iter().any(|w| w == "--force") {
        // A force yes is given only under `guard.push-force` `ask` with `guard.push` not `on`: anywhere else the verb
        // refuses by itself.
        let Some(key) = call.key else {
            return Ok(false);
        };
        return Ok(PROTECTED_PUSH_LADDER.level(db, key)? == "on"
            || crate::merge::push_grants::force_mode(db, key)? != "ask");
    }
    let ladder = match call.path {
        "merge admin ask" => ADMIN_MERGE_LADDER,
        "merge push ask" => PROTECTED_PUSH_LADDER,
        _ => return Ok(false),
    };
    let Some(key) = call.key else {
        return Ok(false);
    };
    Ok(stance(ladder.level(db, key)?) != Stance::Ask)
}

/// A request for the user's yes that is no verb: a lens's or a plugin's first use of a secret for a host
/// (`crate::egress::store`). Its requester is the lens or the plugin; no session is told the answer, and the asker reads
/// it with [`state_of`].
#[derive(Debug, Clone, Copy)]
pub struct OtherRequest<'a> {
    pub workspace: &'a str,
    /// `lens` or `plugin`.
    pub requester_kind: &'static str,
    pub requester: &'a str,
    pub verb: &'a str,
    /// The words the card shows.
    pub argv: &'a [String],
    pub why: &'a str,
    /// What the answer binds: the same request again finds this row.
    pub digest: &'a str,
}

/// Record `request` pending at `now` and answer its number.
pub fn record_other(db: &Db, request: &OtherRequest<'_>, now: f64) -> Result<i64, Error> {
    let argv = serde_json::to_string(request.argv).map_err(Error::internal)?;
    db.conn().execute(
        "INSERT INTO user_approvals
           (workspace, requester_kind, requester, verb, argv, digest, why, state, requested_ts)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8)",
        params![
            request.workspace,
            request.requester_kind,
            request.requester,
            request.verb,
            argv,
            request.digest,
            request.why,
            now
        ],
    )?;
    Ok(db.conn().last_insert_rowid())
}

/// The state of approval `id` at `now` (`pending`, `approved`, `denied`, `used`, `expired`); none for no such row.
pub fn state_of(db: &Db, id: i64, now: f64) -> Result<Option<String>, Error> {
    expire(db, now)?;
    Ok(db
        .conn()
        .query_row(
            "SELECT state FROM user_approvals WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Approval `id`, approved, is used up at `now`: its yes holds for good where its asker keeps it.
pub fn mark_used(db: &Db, id: i64, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE user_approvals SET state = 'used', used_ts = ?1 WHERE id = ?2 AND state = 'approved'",
        params![now, id],
    )?;
    Ok(())
}

/// Every approval of the last [`PENDING_FOR_SECONDS`], newest first; the ones past their time read `expired`.
pub fn list(db: &Db, now: f64) -> Result<Vec<Approval>, Error> {
    expire(db, now)?;
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM user_approvals WHERE requested_ts >= ?1 ORDER BY id DESC"
    ))?;
    let rows = stmt
        .query_map(params![now - PENDING_FOR_SECONDS], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// What the change stream fingerprints: the newest request and the latest decision or use.
pub fn generation(db: &Db) -> Result<(i64, f64), Error> {
    Ok(db.conn().query_row(
        "SELECT COALESCE(MAX(id), 0), COALESCE(MAX(MAX(COALESCE(decided_ts, 0), COALESCE(used_ts, 0))), 0)
           FROM user_approvals",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

/// The user's answer to approval `id`: `approve` or deny. Only a pending one is answered.
pub fn decide(db: &Db, id: i64, approve: bool, now: f64) -> Result<Approval, Error> {
    expire(db, now)?;
    let state = if approve { "approved" } else { "denied" };
    let changed = db.conn().execute(
        "UPDATE user_approvals SET state = ?1, decided_ts = ?2 WHERE id = ?3 AND state = 'pending'",
        params![state, now, id],
    )?;
    let approval = db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM user_approvals WHERE id = ?1"),
            params![id],
            row,
        )
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("no approval #{id}")))?;
    if changed == 0 {
        return Err(Error::refused(format!(
            "approval #{id} is {}, no longer waiting for an answer",
            approval.state
        )));
    }
    Ok(approval)
}

/// The notice the session that asked gets once the user answered: its subject and body.
pub fn decided_notice(approval: &Approval) -> (String, String) {
    let words = approval.argv.join(" ");
    if approval.state == "approved" {
        (
            format!("#{} approved: overlord {}", approval.id, approval.verb),
            format!(
                "The user approved `overlord {words}` in the panel. Make the same call again (same words and inputs) \
                 within {} minutes: it runs once.",
                APPROVED_FOR_SECONDS / 60.0
            ),
        )
    } else {
        (
            format!("#{} denied: overlord {}", approval.id, approval.verb),
            format!(
                "The user denied `overlord {words}` in the panel. Do not make the call again for this request."
            ),
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use overlord_core::Error;
    use overlord_db::Db;

    use super::{Call, Hand, approval_why, decide, gate, list, needs_approval, shown_words};
    use crate::caller::Principal;
    use crate::cli::Inputs;
    use crate::config::stored::{ADMIN_MERGE, PROTECTED_PUSH};
    use crate::store::stored::store_value;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    /// Workspace `/w` with both ladders (`merge.admin`, `guard.push`) at `level`.
    fn ladder_at(level: &str) -> Db {
        let db = overlord_db::testdb();
        init_workspace(&db, "/w", "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        for ladder in [ADMIN_MERGE, PROTECTED_PUSH] {
            store_value(&db, "/w", ladder, level, 0.0).unwrap();
        }
        db
    }

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|s| (*s).to_owned()).collect()
    }

    fn main_session() -> Principal {
        Principal::Session {
            name: "Lead".to_owned(),
            workspace: "/w".to_owned(),
        }
    }

    fn call<'a>(
        typed: &'a [String],
        inputs: &'a Inputs,
        principal: &'a Principal,
        hand: Hand,
        now: f64,
    ) -> Call<'a> {
        Call {
            path: "merge admin ask",
            setting: None,
            typed,
            inputs: inputs.bytes(),
            principal,
            hand,
            key: Some("/w"),
            now,
        }
    }

    fn approval_of(e: &Error) -> i64 {
        let Error::NeedsHuman { detail, .. } = e else {
            panic!("not a wait for the user: {e:?}");
        };
        detail["approval"].as_i64().unwrap()
    }

    #[test]
    fn the_main_sessions_call_waits_and_runs_once_after_the_users_click() {
        let db = ladder_at("ask-every-time");
        let typed = words(&[
            "merge",
            "admin",
            "ask",
            "--repo",
            "o/r",
            "--pr",
            "7",
            "--session",
            "Ann",
        ]);
        let inputs = Inputs::default();
        let main = main_session();
        let first = gate(&db, &call(&typed, &inputs, &main, Hand::Token, 10.0)).unwrap_err();
        let id = approval_of(&first);
        assert!(
            first.message().contains("approval #"),
            "{}",
            first.message()
        );
        let again = gate(&db, &call(&typed, &inputs, &main, Hand::Token, 11.0)).unwrap_err();
        assert_eq!(
            approval_of(&again),
            id,
            "the same call names the approval already waiting"
        );
        assert_eq!(list(&db, 11.0).unwrap().len(), 1);
        decide(&db, id, true, 20.0).unwrap();
        gate(&db, &call(&typed, &inputs, &main, Hand::Token, 21.0)).unwrap();
        let used = list(&db, 21.0).unwrap();
        assert_eq!(used[0].state, "used");
        let next = gate(&db, &call(&typed, &inputs, &main, Hand::Token, 22.0)).unwrap_err();
        assert_ne!(
            approval_of(&next),
            id,
            "an approval runs one call, never two"
        );
    }

    /// A force yes waits for the user's click, its card saying FORCE, only where one is given: `guard.push-force` at
    /// `ask` and `guard.push` not `on`. Elsewhere the verb answers by itself (a refusal), and no card asks for nothing.
    #[test]
    fn a_force_push_yes_waits_for_the_user_only_under_the_ask_mode() {
        let typed = words(&[
            "merge",
            "push",
            "ask",
            "--repo",
            "o/r",
            "--branch",
            "main",
            "--session",
            "Ann",
            "--force",
            "--old",
            "aaaaaaa",
            "--new",
            "bbbbbbb",
        ]);
        let inputs = Inputs::default();
        let main = main_session();
        let force_call = |db: &Db| {
            gate(
                db,
                &Call {
                    path: "merge push ask",
                    ..call(&typed, &inputs, &main, Hand::Token, 1.0)
                },
            )
        };
        for (level, mode, waits) in [
            ("ask-every-time", "ask", true),
            ("off", "ask", true),
            ("on", "ask", false),
            ("off", "refuse", false),
            ("off", "with-lease", false),
            ("off", "allow", false),
        ] {
            let db = ladder_at(level);
            store_value(&db, "/w", "guard.push-force", mode, 0.0).unwrap();
            let gated = force_call(&db);
            assert_eq!(gated.is_err(), waits, "{level} {mode}: {gated:?}");
            if waits {
                let id = approval_of(&gated.unwrap_err());
                let card = list(&db, 1.0)
                    .unwrap()
                    .into_iter()
                    .find(|a| a.id == id)
                    .unwrap();
                assert!(card.why.contains("FORCE"), "{}", card.why);
                assert!(card.argv.iter().any(|w| w == "aaaaaaa"), "{:?}", card.argv);
            }
        }
    }

    #[test]
    fn an_approval_binds_the_exact_call_and_its_requester() {
        let db = ladder_at("ask-every-time");
        let typed = words(&[
            "merge",
            "admin",
            "ask",
            "--repo",
            "o/r",
            "--pr",
            "7",
            "--session",
            "Ann",
        ]);
        let other_pr = words(&[
            "merge",
            "admin",
            "ask",
            "--repo",
            "o/r",
            "--pr",
            "8",
            "--session",
            "Ann",
        ]);
        let inputs = Inputs::default();
        let main = main_session();
        let id =
            approval_of(&gate(&db, &call(&typed, &inputs, &main, Hand::Token, 1.0)).unwrap_err());
        decide(&db, id, true, 2.0).unwrap();
        assert!(gate(&db, &call(&other_pr, &inputs, &main, Hand::Token, 3.0)).is_err());
        let bearer = Principal::System;
        assert!(gate(&db, &call(&typed, &inputs, &bearer, Hand::Token, 3.0)).is_err());
        let stdin = Inputs {
            stdin: Some(b"other".to_vec()),
            ..Inputs::default()
        };
        assert!(gate(&db, &call(&typed, &stdin, &main, Hand::Token, 3.0)).is_err());
        gate(&db, &call(&typed, &inputs, &main, Hand::Token, 4.0)).unwrap();
    }

    #[test]
    fn a_denied_or_late_approval_runs_nothing_and_the_panel_runs_at_once() {
        let db = ladder_at("ask-every-time");
        let typed = words(&[
            "merge",
            "admin",
            "ask",
            "--repo",
            "o/r",
            "--pr",
            "7",
            "--session",
            "Ann",
        ]);
        let inputs = Inputs::default();
        let user_token = Principal::User;
        let denied = approval_of(
            &gate(&db, &call(&typed, &inputs, &user_token, Hand::Token, 1.0)).unwrap_err(),
        );
        decide(&db, denied, false, 2.0).unwrap();
        assert!(decide(&db, denied, true, 3.0).is_err(), "a denial is final");
        let late = approval_of(
            &gate(&db, &call(&typed, &inputs, &user_token, Hand::Token, 4.0)).unwrap_err(),
        );
        assert_ne!(late, denied);
        decide(&db, late, true, 5.0).unwrap();
        assert!(
            gate(
                &db,
                &call(&typed, &inputs, &user_token, Hand::Token, 5.0 + 31.0 * 60.0)
            )
            .is_err()
        );
        gate(
            &db,
            &call(&typed, &inputs, &user_token, Hand::Panel, 9_999.0),
        )
        .unwrap();
    }

    #[test]
    fn the_verbs_that_act_for_the_user_wait_and_the_others_run() {
        for path in [
            "merge admin ask",
            "merge push ask",
            "merge approve",
            "merge allow-mass-deletion",
            "rule set",
            "rule clear",
            "role set",
            "role remove",
            "prompt set",
            "secret set",
            "secret authorize",
            "cron add",
        ] {
            assert!(needs_approval(path, None).is_some(), "{path}");
        }
        assert!(needs_approval("config set", Some("guard.push")).is_some());
        assert!(needs_approval("config set", Some("guard.push-force")).is_some());
        assert!(needs_approval("config unset", Some("guard.push-force")).is_some());
        assert!(needs_approval("config unset", Some("sessions.mcp.worker")).is_some());
        for (path, setting) in [
            ("config set", Some("user.name")),
            ("merge admin request", None),
            ("merge order", None),
            ("dispatch", None),
            ("subject note", None),
        ] {
            assert_eq!(needs_approval(path, setting), None, "{path}");
        }
    }

    #[test]
    fn the_card_says_before_approval_when_a_setting_will_not_apply_at_once() {
        let live = approval_why("config set", Some("github.token-source")).unwrap();
        assert!(!live.contains("does not apply now"), "{live}");
        let restart = approval_why("config set", Some("otel.enabled")).unwrap();
        assert!(restart.contains("does not apply now"), "{restart}");
        assert!(restart.contains("overlordd restarts"), "{restart}");
        let next_sessions = approval_why("config set", Some("sessions.mcp.worker")).unwrap();
        assert!(
            next_sessions.contains("sessions started after"),
            "{next_sessions}"
        );
    }

    #[test]
    fn a_ladders_ask_waits_for_the_user_only_where_its_level_asks() {
        let typed = words(&[
            "merge",
            "admin",
            "ask",
            "--repo",
            "o/r",
            "--pr",
            "7",
            "--session",
            "Ann",
        ]);
        let inputs = Inputs::default();
        let main = main_session();
        for path in ["merge admin ask", "merge push ask"] {
            // `off` needs no yes and `on` gives none: the verb answers by itself, no card is raised.
            for level in ["off", "on"] {
                let db = ladder_at(level);
                let asked = Call {
                    path,
                    ..call(&typed, &inputs, &main, Hand::Token, 10.0)
                };
                gate(&db, &asked).unwrap();
                assert!(list(&db, 10.0).unwrap().is_empty(), "{path} at {level}");
            }
            for level in ["ask-every-time", "ask-until-revoked", "ask-once"] {
                let db = ladder_at(level);
                let asked = Call {
                    path,
                    ..call(&typed, &inputs, &main, Hand::Token, 10.0)
                };
                assert!(
                    matches!(gate(&db, &asked), Err(Error::NeedsHuman { .. })),
                    "{path} at {level}"
                );
                assert_eq!(list(&db, 10.0).unwrap().len(), 1, "{path} at {level}");
            }
        }
    }

    #[test]
    fn a_secret_settings_value_never_reaches_the_card() {
        let typed: Vec<String> = [
            "config",
            "set",
            "--id",
            "secret.perso.K",
            "--value",
            "s3cr3t",
        ]
        .map(str::to_owned)
        .to_vec();
        let shown = shown_words(&typed, Some("secret.perso.K"));
        assert!(!shown.iter().any(|w| w.contains("s3cr3t")), "{shown:?}");
        let inline: Vec<String> = ["config", "set", "--id", "secret.perso.K", "--value=s3cr3t"]
            .map(str::to_owned)
            .to_vec();
        assert!(
            !shown_words(&inline, Some("secret.perso.K"))
                .iter()
                .any(|w| w.contains("s3cr3t"))
        );
        let plain: Vec<String> = ["config", "set", "--id", "guard.push", "--value", "on"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(shown_words(&plain, Some("guard.push")), plain);
    }
}
