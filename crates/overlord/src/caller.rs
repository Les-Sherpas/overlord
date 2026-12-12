//! The identity and main-session gates: who runs a verb, and whether that caller may.
//!
//! A verb overlordd runs for a client ([`crate::cli::Registry::run_as`]) carries the [`Principal`] the client's token
//! proved: that is who the caller is, and nothing in the process's environment is read. A verb run in-process carries
//! none: a `local` leaf typed in a shell. Then a spawn-time name (`OVERLORD_SESSION`) is only an environment variable, a
//! claim nothing proves: the caller is nobody, refused wherever a session or the user is needed. A shell with no spawn-time
//! name is the user's (on overlordd's host, or the panel's session).

use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::json::js_trim;
use overlord_core::{Env, Error};
use overlord_db::Db;

use crate::profile::Profile;
use crate::store::sessions::{main_name, read_session};
use crate::store::workspaces::{assert_workspace, list_workspaces};

/// What a gate tells a caller it refuses: what only the main session (or the user) `does`, and what to do `instead`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    pub does: &'static str,
    pub instead: &'static str,
}

/// Who a client proved it is to overlordd, by its token or the user's session: a verb overlordd runs for it acts as that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Principal {
    /// A workspace session, by the token minted at its spawn.
    Session { name: String, workspace: String },
    /// The user: their client token, or their session in the panel.
    User,
    /// overlordd itself, or a script on its host holding its bearer token: passes the user's gates, sends as `overlordd`.
    System,
}

/// Where a caller's identity comes from: the principal overlordd proved, else nobody but the user's own shell.
#[derive(Debug, Clone)]
pub struct Caller {
    pub env: Env,
    pub principal: Option<Principal>,
}

impl Caller {
    /// The process's caller: its environment, no principal.
    pub fn new(env: Env) -> Caller {
        Caller {
            env,
            principal: None,
        }
    }

    /// The same caller, acting as `principal` when one is given.
    #[must_use]
    pub fn with_principal(mut self, principal: Option<Principal>) -> Caller {
        self.principal = principal;
        self
    }

    /// The session this caller says it is, unproven: the principal's, else its spawn-time name. None for the user, overlordd
    /// and a plain shell.
    pub fn claimed_session(&self) -> Option<String> {
        match &self.principal {
            Some(Principal::Session { name, .. }) => Some(name.clone()),
            Some(Principal::User | Principal::System) => None,
            None => spawned_session(&self.env),
        }
    }
}

fn lock(db: &Mutex<Db>) -> MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Refused unless the caller's principal is `agent`: a spawn-time name alone proves nothing.
fn prove(session: &str, caller: &Caller) -> Result<(), Error> {
    match &caller.principal {
        Some(Principal::Session { name, .. }) if name == session => Ok(()),
        Some(_) => Err(Error::refused(format!("this caller is not {session}"))),
        None => Err(Error::refused(format!(
            "{session} is not proven here: a session's verbs run through overlordd, with the token its spawn gave it (OVERLORD_TOKEN)"
        ))),
    }
}

/// The session this process was spawned as, when its harness says: `OVERLORD_SESSION`, trimmed. None on a plain shell.
pub fn spawned_session(env: &Env) -> Option<String> {
    let value = js_trim(env.raw("OVERLORD_SESSION")?);
    (!value.is_empty()).then(|| value.to_owned())
}

/// The session this caller runs as, a fact about the caller and never something a flag can carry (who recorded a
/// finding): its principal's; none otherwise, never a guess.
pub fn proven_spawned(caller: &Caller) -> Option<String> {
    match &caller.principal {
        Some(Principal::Session { name, .. }) => Some(name.clone()),
        _ => None,
    }
}

/// Who a mail is from when no `--from` names it: the session and workspace the caller's token proves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sender {
    pub session: String,
    pub project: String,
}

const NO_SENDER: &str =
    "no sender: run from a workspace's session (its OVERLORD_TOKEN), or pass --from";

/// The session and workspace the caller's principal names; refused for anyone else.
pub fn sender_of(caller: &Caller) -> Result<Sender, Error> {
    match &caller.principal {
        Some(Principal::Session { name, workspace }) => Ok(Sender {
            session: name.clone(),
            project: workspace.clone(),
        }),
        _ => Err(Error::refused(NO_SENDER)),
    }
}

/// The profile `name` runs in the workspace, and whether it is the main session; none for a name that is no session
/// of it (or a bare session).
pub fn profile_in(db: &Db, key: &str, name: &str) -> Result<Option<(Profile, bool)>, Error> {
    assert_workspace(db, key)?;
    Ok(read_session(db, key, name)?.and_then(|s| s.profile.map(|p| (p, s.main))))
}

/// The caller's agent: its principal's, or the name its harness spawned it as, proven by the session host. No name is
/// no identity.
pub fn require_session(
    db: &Mutex<Db>,
    key: &str,
    gate: &Gate,
    caller: &Caller,
) -> Result<String, Error> {
    assert_workspace(&lock(db), key)?;
    let Some(spawned) = caller.claimed_session() else {
        return Err(Error::refused(format!(
            "no session identity here: {}",
            gate.instead
        )));
    };
    prove(&spawned, caller)?;
    Ok(spawned)
}

/// Only the workspace's main session passes, proven; the refusal says what only it `does` and what to do `instead`.
pub fn require_main(
    db: &Mutex<Db>,
    key: &str,
    gate: &Gate,
    caller: &Caller,
) -> Result<String, Error> {
    let main = main_name(&lock(db), key)?;
    let session = proven_spawned(caller);
    match session {
        Some(session) if session == main => Ok(session),
        _ => Err(Error::refused(format!(
            "only {main}, this workspace's main session, {}{}: {}",
            gate.does,
            session.map_or_else(String::new, |a| format!(" (you are {a})")),
            gate.instead
        ))),
    }
}

/// The main session, or a caller that is no session at all: the user (their shell, their token, the panel) or overlordd. Every
/// other session is refused. A shell session that strips `OVERLORD_SESSION` reads as the user's shell; the guard refuses that
/// in the session itself (rule `identity-forge`).
pub fn require_main_or_user(
    db: &Mutex<Db>,
    key: &str,
    gate: &Gate,
    caller: &Caller,
) -> Result<Option<String>, Error> {
    assert_workspace(&lock(db), key)?;
    if caller.claimed_session().is_none() {
        return Ok(None);
    }
    require_main(db, key, gate, caller).map(Some)
}

/// The user alone: a caller that is no session (their shell, their token, the panel's session, overlordd). Every session is
/// refused, the main session included.
pub fn require_user(db: &Db, key: &str, gate: &Gate, caller: &Caller) -> Result<(), Error> {
    assert_workspace(db, key)?;
    match caller.claimed_session() {
        None => Ok(()),
        Some(session) => Err(Error::refused(format!(
            "only the user {}, from the panel (you are {session}): {}",
            gate.does, gate.instead
        ))),
    }
}

/// `require_main_or_user` for a verb that may name a workspace not recorded yet (`create`, a `restart` whose row was
/// lost): with no workspace there is no main session, so only the user passes.
pub fn require_main_or_user_at(
    db: &Mutex<Db>,
    key: &str,
    gate: &Gate,
    caller: &Caller,
) -> Result<Option<String>, Error> {
    let recorded = list_workspaces(&lock(db))?.iter().any(|w| w.key == key);
    if recorded {
        return require_main_or_user(db, key, gate, caller);
    }
    match caller.claimed_session() {
        None => Ok(None),
        Some(session) => Err(Error::refused(format!(
            "no workspace {key} is recorded, so only the user {} (you are {session}): {}",
            gate.does, gate.instead
        ))),
    }
}
