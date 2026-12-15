//! The web app's dependencies as overlordd builds them: the one subject, the web origin, the proxy's address, and who
//! may sign in with Google.

use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::state::api_port;
use overlord_core::{Env, Error};

use crate::config::daemon::daemon_setting;

/// What the web routes are handed, but the db and the clock, which are the API's own (`ApiDeps`).
#[derive(Debug, Clone)]
pub struct WebDeps {
    /// The web origin: the first CORS and the guards accept, and the one whose scheme sets the cookies' rules.
    pub origin: String,
    /// The single subject a sign-in opens a session for.
    pub subject: String,
    /// The reverse proxy whose `X-Forwarded-For` may be believed.
    pub trusted_proxy: Option<String>,
}

/// The browser origins overlordd accepts: `OVERLORD_WEB_ORIGINS` (overlordd.json), comma-separated, the first the
/// web origin; else this listener's loopback names and Vite's dev server.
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

/// Who may sign in: the email addresses `OVERLORD_AUTH_ALLOW` (overlordd.json) lists, comma-separated, lower-cased, so
/// an address Google answers in any case matches. Read at each sign-in: an edit holds at once. Empty: nobody signs in.
/// A file that cannot be read is refused, never read as an empty list or as anyone's.
pub fn allowed_emails(env: &Env) -> Result<Vec<String>, Error> {
    Ok(daemon_setting(env, "OVERLORD_AUTH_ALLOW")?
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|email| !email.is_empty())
        .map(str::to_lowercase)
        .collect())
}

/// Who a sign-in opens the session of: `$OVERLORD_WEB_SUBJECT`, else `user`. `loup`, the user's name before schema step
/// 86, reads as `user`, so an install that set it keeps its principal.
fn web_subject(env: &Env) -> String {
    match env.get("OVERLORD_WEB_SUBJECT") {
        Some(subject) if subject != "loup" => subject.to_owned(),
        _ => USER_PRINCIPAL.to_owned(),
    }
}

/// The web app as overlordd boots it.
pub fn web_deps(env: &Env) -> WebDeps {
    let origin = configured_origins(env)
        .into_iter()
        .next()
        .unwrap_or_default();
    WebDeps {
        origin,
        subject: web_subject(env),
        trusted_proxy: env.get("OVERLORD_WEB_PROXY").map(str::to_owned),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use overlord_core::Env;

    use super::{allowed_emails, web_subject};
    use crate::config::daemon::DaemonFile;

    #[test]
    fn the_web_subject_is_the_env_s_else_user_and_a_previous_loup_reads_user() {
        assert_eq!(web_subject(&Env::empty()), "user");
        let named = Env::empty().with("OVERLORD_WEB_SUBJECT", "grace");
        assert_eq!(web_subject(&named), "grace");
        let previous = Env::empty().with("OVERLORD_WEB_SUBJECT", "loup");
        assert_eq!(web_subject(&previous), "user");
    }

    #[test]
    fn the_allowlist_is_the_file_s_else_the_env_s_trimmed_and_lower_cased_and_a_malformed_file_is_refused()
     {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join("overlordd.json");
        let env = Env::empty()
            .with("OVERLORD_DAEMON_CONFIG", config.to_string_lossy())
            .with("OVERLORD_AUTH_ALLOW", "env@example.com");
        assert_eq!(allowed_emails(&env).unwrap(), ["env@example.com"]);
        DaemonFile::of(&env)
            .write(
                "OVERLORD_AUTH_ALLOW",
                " Ada@Example.com ,, grace@example.com",
            )
            .unwrap();
        assert_eq!(
            allowed_emails(&env).unwrap(),
            ["ada@example.com", "grace@example.com"]
        );
        std::fs::write(&config, "[").unwrap();
        assert!(allowed_emails(&env).is_err());
    }
}
