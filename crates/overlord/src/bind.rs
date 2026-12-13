//! The environment that tells a session who it is, and where it reaches overlordd.

use std::collections::BTreeMap;

use overlord_core::Env;
use overlord_core::state::api_port;

use crate::profile::Profile;

/// Who a session speaks for: the `OVERLORD_SESSION` and `OVERLORD_KEY` its start gave it (`session_env`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionIdentity {
    pub session: String,
    pub workspace: String,
}

/// The session's identity; none when either variable is missing or empty.
pub fn session_identity(env: &Env) -> Option<SessionIdentity> {
    Some(SessionIdentity {
        session: env.get("OVERLORD_SESSION")?.to_owned(),
        workspace: env.get("OVERLORD_KEY")?.to_owned(),
    })
}

/// The identity a *stored* spawn environment names, the two variables of [`session_identity`] read out of a session
/// host's `session-host.json` entry ([`crate::rpc::supervisor::store::StoredEntry`]); `None` for an entry that names no
/// session, which is a home the host keeps before its first start. The two variables are the session's own: its row is
/// found by them, never by the store's key, which a standing spawn renames in place
/// (`crate::store::sessions::record_standing`).
pub fn stored_identity(env: &BTreeMap<String, String>) -> Option<SessionIdentity> {
    let get = |name: &str| env.get(name).filter(|value| !value.is_empty()).cloned();
    Some(SessionIdentity {
        session: get("OVERLORD_SESSION")?,
        workspace: get("OVERLORD_KEY")?,
    })
}

/// The environment every session starts with: its [`session_layer`], and how it reaches overlordd (`OVERLORD_URL`).
pub fn session_env(
    name: &str,
    profile: Option<Profile>,
    main: bool,
    key: &str,
    env: &Env,
    token: &str,
) -> BTreeMap<String, String> {
    let mut out = session_layer(name, profile, main, key, token);
    out.insert("OVERLORD_URL".to_owned(), overlord_url(env));
    out
}

/// Who a session is (`OVERLORD_SESSION`), its profile (`OVERLORD_PROFILE`, empty for a bare session),
/// `OVERLORD_MAIN=1` on the main session only, its workspace (`OVERLORD_KEY`) and the token that proves it to
/// overlordd (`OVERLORD_TOKEN`, minted for this spawn: `store::tokens`): what the Overlord extensions, the merge guard
/// and the `overlord` MCP entry read, without where overlordd is. No other secret: a child's environment is readable
/// by whatever it runs.
pub fn session_layer(
    name: &str,
    profile: Option<Profile>,
    main: bool,
    key: &str,
    token: &str,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::from([
        ("OVERLORD_SESSION".to_owned(), name.to_owned()),
        (
            "OVERLORD_PROFILE".to_owned(),
            profile.map_or("", Profile::name).to_owned(),
        ),
        ("OVERLORD_KEY".to_owned(), key.to_owned()),
        ("OVERLORD_TOKEN".to_owned(), token.to_owned()),
    ]);
    if main {
        out.insert("OVERLORD_MAIN".to_owned(), "1".to_owned());
    }
    out
}

/// The variables of a [`session_layer`]: all a node session takes of its spawn's environment.
pub const SESSION_LAYER_VARS: [&str; 5] = [
    "OVERLORD_SESSION",
    "OVERLORD_PROFILE",
    "OVERLORD_KEY",
    "OVERLORD_MAIN",
    "OVERLORD_TOKEN",
];

/// The variables of a [`session_layer`] that `env` lacks, `OVERLORD_MAIN` aside (the main session's only); empty
/// counts as missing, but for `OVERLORD_PROFILE`, empty on a bare session.
pub fn missing_layer(env: &BTreeMap<String, String>) -> Vec<&'static str> {
    [
        "OVERLORD_SESSION",
        "OVERLORD_PROFILE",
        "OVERLORD_KEY",
        "OVERLORD_TOKEN",
    ]
    .into_iter()
    .filter(|var| {
        env.get(*var)
            .is_none_or(|value| value.is_empty() && *var != "OVERLORD_PROFILE")
    })
    .collect()
}

/// Why a spawn without its session's layer is refused: the session would run with no Overlord extension (no merge
/// guard) and no `overlord` MCP tool.
pub fn missing_layer_refusal(session: &str, missing: &[&str]) -> String {
    format!(
        "{session} starts without {}: it would run with no Overlord extension (no merge guard) and no overlord MCP tool; \
         a session's start gives it its session layer (`bind::session_layer`)",
        missing.join(", ")
    )
}

/// What a session placed on a node starts with from `env`, its spawn's: its [`session_layer`], nothing else of the
/// central's (not its `OVERLORD_URL`, which names the central as the central reaches itself: the node binds the URL
/// it reaches the central at). Refused when the layer is incomplete.
pub fn node_session_env(
    session: &str,
    env: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, overlord_core::Error> {
    let missing = missing_layer(env);
    if !missing.is_empty() {
        return Err(overlord_core::Error::refused(missing_layer_refusal(
            session, &missing,
        )));
    }
    Ok(env
        .iter()
        .filter(|(var, _)| SESSION_LAYER_VARS.contains(&var.as_str()))
        .map(|(var, value)| (var.clone(), value.clone()))
        .collect())
}

/// Where a client reaches overlordd's API, without a trailing slash (the managed MCP entry appends `/api/mcp`):
/// `OVERLORD_URL` when overlordd's config names one (a host another machine can reach), else its own loopback port.
pub fn overlord_url(env: &Env) -> String {
    env.get("OVERLORD_URL").map_or_else(
        || format!("http://127.0.0.1:{}", api_port(env)),
        |url| url.trim_end_matches('/').to_owned(),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{
        missing_layer, node_session_env, overlord_url, session_env, session_layer, stored_identity,
    };
    use crate::profile::Profile;
    use overlord_core::Env;
    use std::collections::BTreeMap;

    #[test]
    fn a_stored_entry_names_its_session_and_workspace_or_nothing_at_all() {
        let named = BTreeMap::from([
            ("OVERLORD_SESSION".to_owned(), "Ann".to_owned()),
            ("OVERLORD_KEY".to_owned(), "/w".to_owned()),
            ("OVERLORD_PROFILE".to_owned(), "worker".to_owned()),
        ]);
        let identity = stored_identity(&named).unwrap();
        assert_eq!(
            (identity.session.as_str(), identity.workspace.as_str()),
            ("Ann", "/w")
        );
        // A home the host keeps before its first start: no name, so nothing to look a row up by. An empty value is
        // missing, as it is in `session_identity`.
        for missing in ["OVERLORD_SESSION", "OVERLORD_KEY"] {
            let mut partial = named.clone();
            partial.remove(missing);
            assert!(stored_identity(&partial).is_none(), "without {missing}");
            let mut empty = named.clone();
            empty.insert(missing.to_owned(), String::new());
            assert!(stored_identity(&empty).is_none(), "{missing} empty");
        }
    }

    #[test]
    fn overlord_url_has_no_trailing_slash_for_the_mcp_entry_appends_a_path() {
        let named = Env::empty().with("OVERLORD_URL", "https://overlord.example//");
        assert_eq!(overlord_url(&named), "https://overlord.example");
        let own = Env::empty().with("OVERLORD_API_PORT", "7391");
        assert_eq!(overlord_url(&own), "http://127.0.0.1:7391");
    }

    #[test]
    fn a_node_session_takes_its_layer_and_nothing_else_of_the_central_s_environment() {
        let central = Env::empty().with("OVERLORD_URL", "http://127.0.0.1:7380");
        let mut env = session_env(
            "Ann",
            Some(Profile::Worker),
            false,
            "/w",
            &central,
            "ovl_a_t",
        );
        env.insert("OMP_SOMETHING".to_owned(), "central-only".to_owned());
        assert_eq!(
            node_session_env("Ann", &env).unwrap(),
            session_layer("Ann", Some(Profile::Worker), false, "/w", "ovl_a_t")
        );
        let bare = session_layer("Bob", None, false, "/w", "ovl_a_u");
        assert_eq!(
            missing_layer(&bare),
            Vec::<&str>::new(),
            "a bare session's profile is empty"
        );
    }

    #[test]
    fn a_node_session_without_its_layer_is_refused_naming_what_it_lacks() {
        let mut env = session_layer("Ann", Some(Profile::Worker), false, "/w", "");
        env.remove("OVERLORD_KEY");
        let refused = node_session_env("Ann", &env).unwrap_err();
        assert!(
            refused.message().starts_with(
                "Ann starts without OVERLORD_KEY, OVERLORD_TOKEN: it would run with no Overlord extension (no merge guard)"
            ),
            "{refused}"
        );
    }
}
