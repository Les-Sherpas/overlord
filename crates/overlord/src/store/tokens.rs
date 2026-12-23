//! The clients' bearer tokens: what a client proves who it is with, over the network, instead of sharing overlordd's
//! filesystem. A session's (`ovl_a_…`) is issued for each start of its rpc child and handed to it in its environment
//! (`bind::session_env`); its earlier ones are retired only once the child has started on the new one, since a start
//! the host refuses leaves the session on the token it holds. The user's own (`ovl_u_…`) are one per client they enroll.
//! Only each token's SHA-256 is stored (`client_tokens`).

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_core::Error;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::sessions::is_member;
use crate::digest::{random_bytes, sha256_hex};

const SESSION_PREFIX: &str = "ovl_a_";
const USER_PREFIX: &str = "ovl_u_";
const CONDITION_PREFIX: &str = "ovl_c_";

/// Reserve all client-token namespaces even when a token has expired or never existed.
pub(crate) fn has_client_token_prefix(token: &str) -> bool {
    [SESSION_PREFIX, USER_PREFIX, CONDITION_PREFIX]
        .into_iter()
        .any(|prefix| token.starts_with(prefix))
}

/// The kind a user's token is minted with: the previous release's name for the user, which is all it reads, so a
/// rollback keeps every client signed in. Schema step 86 admits [`USER_PRINCIPAL`] beside it; the next release mints
/// that, renames the rows and drops this.
const PREVIOUS_USER_KIND: &str = "loup";

/// Who a live token proves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenOwner {
    /// A workspace session, while it holds a role in its workspace and is not retired.
    Session { workspace: String, session: String },
    /// The user, through the client they enrolled under `name`.
    User { name: String },
    /// A condition script's, GET-only on the public API of `workspace` (see [`issue_condition_token`]); a lens's
    /// refresh script's names its `lens`, whose egress fetch it may also call ([`issue_lens_token`]).
    Condition {
        workspace: String,
        lens: Option<String>,
    },
}

fn hash(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

fn fresh(prefix: &str) -> Result<String, Error> {
    Ok(format!(
        "{prefix}{}",
        URL_SAFE_NO_PAD.encode(random_bytes(32)?)
    ))
}

/// A new token for `session` of workspace `key`, its earlier ones still proving it: the start it is issued for may be
/// refused, and the session then keeps the token its stored launch holds ([`retire_session_tokens`] once it started).
pub fn issue_session_token(db: &Db, key: &str, session: &str, now: f64) -> Result<String, Error> {
    let token = fresh(SESSION_PREFIX)?;
    let hashed = hash(&token);
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO client_tokens (hash, kind, workspace, session, created_ts) VALUES (?1, 'session', ?2, ?3, ?4)",
            rusqlite::params![hashed, key, session, now],
        )
    })?;
    Ok(token)
}

/// A new token for a condition script of workspace `key`: it proves nothing but the right to read
/// the public API of `key`, GET only (the gate refuses every other request). Its holder revokes it with [`revoke_token`]
/// once the script ran.
pub fn issue_condition_token(db: &Db, key: &str, now: f64) -> Result<String, Error> {
    let token = fresh(CONDITION_PREFIX)?;
    let hashed = hash(&token);
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO client_tokens (hash, kind, workspace, created_ts) VALUES (?1, 'condition', ?2, ?3)",
            rusqlite::params![hashed, key, now],
        )
    })?;
    Ok(token)
}

/// [`issue_condition_token`] for the refresh script of lens `lens`: the same reads, plus that lens's egress fetch
/// (`POST /api/lenses/{lens}/fetch`), which no other token of a script reaches.
pub fn issue_lens_token(db: &Db, key: &str, lens: &str, now: f64) -> Result<String, Error> {
    let token = fresh(CONDITION_PREFIX)?;
    let hashed = hash(&token);
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO client_tokens (hash, kind, workspace, lens, created_ts) VALUES (?1, 'condition', ?2, ?3, ?4)",
            rusqlite::params![hashed, key, lens, now],
        )
    })?;
    Ok(token)
}

/// `token` stops proving anyone at `now`; an unknown or already revoked one is left as it is.
pub fn revoke_token(db: &Db, token: &str, now: f64) -> Result<(), Error> {
    let hashed = hash(token);
    db.tx(|conn| {
        conn.execute(
            "UPDATE client_tokens SET revoked_ts=?1 WHERE hash=?2 AND revoked_ts IS NULL",
            rusqlite::params![now, hashed],
        )
    })?;
    Ok(())
}

/// Every token of `session` issued no later than `kept` stops proving it, `kept` aside: the session's child started on
/// `kept`, and no other child of it runs (a start is refused while one does). A token issued after `kept` belongs to a
/// later start, which retires the others once it starts in turn.
pub fn retire_session_tokens(
    db: &Db,
    key: &str,
    session: &str,
    kept: &str,
    now: f64,
) -> Result<(), Error> {
    db.tx(|conn| {
        conn.execute(
            "UPDATE client_tokens SET revoked_ts=?1
              WHERE kind='session' AND workspace=?2 AND session=?3 AND revoked_ts IS NULL AND hash<>?4
                AND created_ts <= (SELECT created_ts FROM client_tokens WHERE hash=?4)",
            rusqlite::params![now, key, session, hash(kept)],
        )
    })?;
    Ok(())
}

/// True when a token was ever issued to `session` as a session of workspace `key`, revoked or not: its child ran as a
/// session of `key`, so `key` owns that child even once its `sessions` row is gone.
pub fn ever_issued(db: &Db, key: &str, session: &str) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM client_tokens WHERE kind='session' AND workspace=? AND session=? LIMIT 1",
            [key, session],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Test fixture: a session's token issued at `now`, every earlier one retired.
#[cfg(test)]
pub fn mint_session_token(db: &Db, key: &str, session: &str, now: f64) -> Result<String, Error> {
    let token = issue_session_token(db, key, session, now)?;
    retire_session_tokens(db, key, session, &token, now)?;
    Ok(token)
}

/// A new token for a client of the user's named `name`.
pub fn mint_user_token(db: &Db, name: &str, now: f64) -> Result<String, Error> {
    let token = fresh(USER_PREFIX)?;
    let hashed = hash(&token);
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO client_tokens (hash, kind, name, created_ts) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![hashed, PREVIOUS_USER_KIND, name, now],
        )
    })?;
    Ok(token)
}

/// A `client_tokens` row's kind, workspace, session, name and lens.
type TokenRow = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Who `token` proves, or `None`: unknown, revoked, or a session's whose session retired or left its workspace. A token
/// without either prefix is never looked up.
pub fn token_owner(db: &Db, token: &str) -> Result<Option<TokenOwner>, Error> {
    if ![SESSION_PREFIX, USER_PREFIX, CONDITION_PREFIX]
        .iter()
        .any(|p| token.starts_with(p))
    {
        return Ok(None);
    }
    let row: Option<TokenRow> = db
        .conn()
        .query_row(
            "SELECT kind, workspace, session, name, lens FROM client_tokens WHERE hash=? AND revoked_ts IS NULL",
            [hash(token)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    Ok(match row {
        Some((kind, Some(workspace), Some(session), _, _)) if kind == "session" => {
            is_member(db, &workspace, &session)?
                .then_some(TokenOwner::Session { workspace, session })
        }
        Some((kind, Some(workspace), None, _, lens)) if kind == "condition" => {
            Some(TokenOwner::Condition { workspace, lens })
        }
        Some((kind, _, _, Some(name), _))
            if kind == USER_PRINCIPAL || kind == PREVIOUS_USER_KIND =>
        {
            Some(TokenOwner::User { name })
        }
        _ => None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{TokenOwner, hash, mint_session_token, mint_user_token, token_owner};
    use crate::store::sessions::{NewSession, add_worker};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_db::{Db, testdb};

    const KEY: &str = "/t/ws";

    fn db() -> Db {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            0.0,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        add_worker(
            &db,
            KEY,
            NewSession {
                name: "Ann",
                ..NewSession::default()
            },
            0.0,
        )
        .unwrap();
        db
    }

    #[test]
    fn a_session_token_proves_its_session_until_the_next_spawn() {
        let db = db();
        let first = mint_session_token(&db, KEY, "Ann", 1.0).unwrap();
        assert!(first.starts_with("ovl_a_"));
        let ann = Some(TokenOwner::Session {
            workspace: KEY.into(),
            session: "Ann".into(),
        });
        assert_eq!(token_owner(&db, &first).unwrap(), ann);
        let second = mint_session_token(&db, KEY, "Ann", 2.0).unwrap();
        assert_eq!(token_owner(&db, &first).unwrap(), None);
        assert_eq!(token_owner(&db, &second).unwrap(), ann);
    }

    #[test]
    fn a_retired_or_unknown_session_is_nobody() {
        let db = db();
        let ann = mint_session_token(&db, KEY, "Ann", 1.0).unwrap();
        let ghost = mint_session_token(&db, KEY, "Ghost", 1.0).unwrap();
        assert_eq!(token_owner(&db, &ghost).unwrap(), None);
        db.conn()
            .execute("UPDATE sessions SET retired_ts=5 WHERE name='Ann'", [])
            .unwrap();
        assert_eq!(token_owner(&db, &ann).unwrap(), None);
    }

    #[test]
    fn a_user_token_proves_the_user_and_anything_else_is_nobody() {
        let db = db();
        let token = mint_user_token(&db, "laptop", 1.0).unwrap();
        assert_eq!(
            token_owner(&db, &token).unwrap(),
            Some(TokenOwner::User {
                name: "laptop".into()
            })
        );
        assert_eq!(token_owner(&db, "ovl_u_forged").unwrap(), None);
        assert_eq!(token_owner(&db, "Bearer x").unwrap(), None);
    }

    /// A minted token keeps the previous release's kind, so a rollback still reads it, and a row of the next
    /// release's kind `user` proves the user too.
    #[test]
    fn a_user_token_is_minted_of_the_kind_a_rollback_reads_and_either_kind_proves_the_user() {
        let db = db();
        let minted = mint_user_token(&db, "laptop", 1.0).unwrap();
        let kind: String = db
            .conn()
            .query_row(
                "SELECT kind FROM client_tokens WHERE hash = ?1",
                [hash(&minted)],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kind, "loup");
        db.conn()
            .execute(
                "INSERT INTO client_tokens (hash, kind, name, created_ts) VALUES (?1, 'user', 'phone', 1)",
                [hash("ovl_u_next")],
            )
            .unwrap();
        assert_eq!(
            token_owner(&db, "ovl_u_next").unwrap(),
            Some(TokenOwner::User {
                name: "phone".into()
            })
        );
    }
}
