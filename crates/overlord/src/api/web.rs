//! The web app's dependencies as overlordd builds them: the one subject, the passkey origin
//! and RP ID, the proxy's address, and the enrollment password while this Overlord has never been enrolled.

use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::state::{StateDir, api_port};
use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::auth::enrolled::enrolled_before;
use super::token::{ensure_enroll_token, retire_enroll_token};
use crate::config::daemon::daemon_setting;

/// The first registration's password: `token()` answers `None` once enrolled or retired; retirement clears memory as
/// well as the file.
#[derive(Debug)]
pub struct Enroll {
    token: Mutex<Option<String>>,
    /// The state dir whose `web-enroll-token` retirement removes; none in a test that holds the token in memory.
    dir: Option<StateDir>,
}

impl Enroll {
    pub fn new(token: Option<String>, dir: Option<StateDir>) -> Enroll {
        Enroll {
            token: Mutex::new(token),
            dir,
        }
    }

    pub fn token(&self) -> Option<String> {
        self.token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn retire(&self) -> Result<(), Error> {
        *self.token.lock().unwrap_or_else(PoisonError::into_inner) = None;
        match &self.dir {
            Some(dir) => retire_enroll_token(dir),
            None => Ok(()),
        }
    }
}

/// TS `WebDeps`, but the db and the clock, which are the API's own (`ApiDeps`).
#[derive(Debug, Clone)]
pub struct WebDeps {
    /// The RP ID and the passkey origin; a ceremony from another origin is refused first.
    pub rp_id: String,
    pub origin: String,
    /// The single subject allowed to log in.
    pub subject: String,
    pub enroll: Arc<Enroll>,
    /// The reverse proxy whose `X-Forwarded-For` may be believed.
    pub trusted_proxy: Option<String>,
}

/// The browser origins overlordd accepts: `OVERLORD_WEB_ORIGINS` (overlordd.json), comma-separated, the first the
/// passkey origin; else this listener's loopback names and Vite's dev server.
pub fn configured_origins(env: &Env) -> Vec<String> {
    let listed: Vec<String> = daemon_setting(env, "OVERLORD_WEB_ORIGINS")
        .ok()
        .flatten()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .map(str::to_owned)
        .collect();
    if !listed.is_empty() {
        return listed;
    }
    let port = api_port(env);
    vec![
        format!("http://localhost:{port}"),
        format!("http://127.0.0.1:{port}"),
        "http://localhost:5173".to_owned(),
    ]
}

/// Who the web app signs in: `$OVERLORD_WEB_SUBJECT`, else the subject the first passkey was registered under (an
/// install enrolled before the default changed keeps its passkeys), else `user`. `loup`, the user's name before schema
/// step 86 renamed the passkeys' subject, reads as `user` for one release, so an install that set it is not locked out.
fn web_subject(db: &Db, env: &Env) -> Result<String, Error> {
    if let Some(subject) = env.get("OVERLORD_WEB_SUBJECT") {
        if subject == "loup" {
            return Ok(USER_PRINCIPAL.to_owned());
        }
        return Ok(subject.to_owned());
    }
    let first: Option<String> = db
        .conn()
        .query_row(
            "SELECT subject FROM web_passkeys ORDER BY created_ts, id LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(first.unwrap_or_else(|| USER_PRINCIPAL.to_owned()))
}

/// The web app as overlordd boots it over `db` and the state dir.
pub fn web_deps(db: &Db, env: &Env) -> Result<WebDeps, Error> {
    let dir = StateDir::resolve(env)?;
    let token = if enrolled_before(db)? {
        None
    } else {
        Some(ensure_enroll_token(&dir)?)
    };
    let origin = configured_origins(env)
        .into_iter()
        .next()
        .unwrap_or_default();
    Ok(WebDeps {
        rp_id: daemon_setting(env, "OVERLORD_WEB_RP_ID")?
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| "localhost".to_owned()),
        origin,
        subject: web_subject(db, env)?,
        enroll: Arc::new(Enroll::new(token, Some(dir))),
        trusted_proxy: env.get("OVERLORD_WEB_PROXY").map(str::to_owned),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use overlord_core::Env;
    use overlord_db::testdb;

    use super::web_subject;

    #[test]
    fn the_web_subject_is_the_env_s_else_the_first_passkey_s_else_user_and_a_previous_loup_reads_user()
     {
        let db = testdb();
        let env = Env::empty();
        assert_eq!(web_subject(&db, &env).unwrap(), "user");
        db.conn()
            .execute(
                "INSERT INTO web_passkeys (id, subject, passkey, sign_count, created_ts) VALUES ('k', 'ada', '{}', 0, 1)",
                [],
            )
            .unwrap();
        assert_eq!(web_subject(&db, &env).unwrap(), "ada");
        let named = Env::empty().with("OVERLORD_WEB_SUBJECT", "grace");
        assert_eq!(web_subject(&db, &named).unwrap(), "grace");
        let previous = Env::empty().with("OVERLORD_WEB_SUBJECT", "loup");
        assert_eq!(web_subject(&db, &previous).unwrap(), "user");
    }
}
