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
    use super::{missing_layer, node_session_env, overlord_url, session_env, session_layer};
    use crate::profile::Profile;
    use overlord_core::Env;

    #[test]
    fn overlord_url_has_no_trailing_slash_for_the_mcp_entry_appends_a_path() {
        let named = Env::empty().with("OVERLORD_URL", "https://overlord.example//");
        assert_eq!(overlord_url(&named), "https://overlord.example");
        let own = Env::empty().with("OVERLORD_API_PORT", "7391");
        assert_eq!(overlord_url(&own), "http://127.0.0.1:7391");
    }
}
