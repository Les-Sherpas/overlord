//! The environment, as a value.
//!
//! Edition 2024 makes `std::env::set_var` unsafe, and the workspace denies `unsafe` (its one exception, DESIGN.md, is
//! an Accessibility check): nothing may change the process environment, so nothing reads it either but
//! [`Env::process`]. Every function that needs a variable takes an `&Env`; a test builds its own instead of editing
//! the process's.

use crate::http::{HttpRoute, HttpRoutes};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A snapshot of environment variables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Env {
    vars: BTreeMap<String, String>,
    http_routes: HttpRoutes,
    /// The platform's home directory, read by [`Env::process`] alone: the fallback of [`Env::home`] when `$HOME` is
    /// unset. Every other `Env` (a test's) has none, so its home never reaches the process's (the live state dir).
    platform_home: Option<PathBuf>,
}

impl Env {
    /// The process's environment, read once: variables whose name or value is not UTF-8 are left out.
    pub fn process() -> Env {
        let mut env: Env = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        env.platform_home = std::env::home_dir();
        env
    }

    /// The process's `PATH` alone, and a git identity: what a test needs to run git or a shell, and nothing of the
    /// caller's own environment (an agent session's `OVERLORD_*`, its `HOME` and git config). Its network is sealed:
    /// an HTTP request to an origin it does not route ([`Env::with_http_route`]) is refused, never sent.
    pub fn for_tests() -> Env {
        let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_owned());
        Env::empty()
            .with_http_routes(HttpRoutes::sealed())
            .with("PATH", path)
            .with("GIT_CONFIG_GLOBAL", "/dev/null")
            .with("GIT_CONFIG_NOSYSTEM", "1")
            .with("GIT_AUTHOR_NAME", "overlord test")
            .with("GIT_AUTHOR_EMAIL", "test@overlord.invalid")
            .with("GIT_COMMITTER_NAME", "overlord test")
            .with("GIT_COMMITTER_EMAIL", "test@overlord.invalid")
    }

    /// No variable at all.
    pub fn empty() -> Env {
        Env::default()
    }

    /// This environment with `name` set to `value`.
    #[must_use]
    pub fn with(mut self, name: &str, value: impl Into<String>) -> Env {
        self.vars.insert(name.to_owned(), value.into());
        self
    }

    /// This environment with `origin` (`http://vigie.test`, `http://127.0.0.1:7380`) answered in this process by
    /// `route`, no socket involved; every origin it does not route is refused from now on.
    #[must_use]
    pub fn with_http_route(mut self, origin: &str, route: HttpRoute) -> Env {
        self.http_routes = self.http_routes.with(origin, route);
        self
    }

    /// This environment with `routes` as its in-process network.
    #[must_use]
    pub fn with_http_routes(mut self, routes: HttpRoutes) -> Env {
        self.http_routes = routes;
        self
    }

    /// The origins this environment answers in process, and whether it refuses the rest.
    pub fn http_routes(&self) -> &HttpRoutes {
        &self.http_routes
    }

    /// This environment without `name`.
    #[must_use]
    pub fn without(mut self, name: &str) -> Env {
        self.vars.remove(name);
        self
    }

    /// One variable; unset and empty are both absent, as Python's `environ.get(x) or …`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.raw(name).filter(|value| !value.is_empty())
    }

    /// One variable as set, empty included.
    pub fn raw(&self, name: &str) -> Option<&str> {
        self.vars.get(name).map(String::as_str)
    }

    /// Every variable, sorted by name: what a spawned command inherits.
    pub fn vars(&self) -> impl Iterator<Item = (&str, &str)> {
        self.vars
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// `$HOME`, else the platform's home directory when this is [`Env::process`], else `/`. An `Env` a test builds
    /// never falls back to the process's home: a bug that loses its `HOME` lands under `/`, never in the live state.
    pub fn home(&self) -> PathBuf {
        self.get("HOME")
            .map(PathBuf::from)
            .or_else(|| self.platform_home.clone())
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    /// Node's `os.tmpdir()`: `$TMPDIR`, `$TMP` or `$TEMP`, a trailing `/` dropped, else `/tmp`.
    pub fn tmpdir(&self) -> PathBuf {
        let dir = ["TMPDIR", "TMP", "TEMP"]
            .into_iter()
            .find_map(|name| self.get(name))
            .unwrap_or("/tmp");
        let trimmed = if dir.len() > 1 {
            dir.strip_suffix('/').unwrap_or(dir)
        } else {
            dir
        };
        PathBuf::from(trimmed)
    }
}

/// The variables that open a password manager or name its credentials, never handed to an agent or to a command
/// `with_credentials` runs (docs/specs/2026-12-06-privileged-access.md section 8).
pub const VAULT_VARS: [&str; 7] = [
    "OP_SERVICE_ACCOUNT_TOKEN",
    "OP_CONNECT_TOKEN",
    "BW_SESSION",
    "BW_PASSWORD",
    "BW_CLIENTID",
    "BW_CLIENTSECRET",
    "BITWARDENCLI_APPDATA_DIR",
];

/// Every vault variable to strip from a child of `env`: [`VAULT_VARS`], and each `OP_SESSION_<account>` `env` sets.
pub fn vault_names(env: &Env) -> Vec<String> {
    let mut names: Vec<String> = VAULT_VARS.iter().map(|name| (*name).to_owned()).collect();
    names.extend(
        env.vars()
            .map(|(name, _)| name)
            .filter(|name| name.starts_with("OP_SESSION_"))
            .map(str::to_owned),
    );
    names
}

impl<K: Into<String>, V: Into<String>> FromIterator<(K, V)> for Env {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Env {
        Env {
            vars: iter
                .into_iter()
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
            http_routes: HttpRoutes::default(),
            platform_home: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Env;
    use std::path::PathBuf;

    #[test]
    fn unset_and_empty_are_both_absent() {
        let env = Env::empty().with("SET", "x").with("EMPTY", "");
        assert_eq!(env.get("SET"), Some("x"));
        assert_eq!(env.get("EMPTY"), None);
        assert_eq!(env.raw("EMPTY"), Some(""));
        assert_eq!(env.get("UNSET"), None);
    }

    #[test]
    fn with_and_without_build_a_new_world() {
        let env: Env = [("A", "1"), ("B", "2")].into_iter().collect();
        let env = env.with("C", "3").without("A");
        assert_eq!(env.vars().collect::<Vec<_>>(), vec![("B", "2"), ("C", "3")]);
    }

    #[test]
    fn home_is_home() {
        assert_eq!(Env::empty().with("HOME", "/h").home(), PathBuf::from("/h"));
    }

    #[test]
    fn a_built_env_without_home_never_reaches_the_process_home() {
        let root = PathBuf::from("/");
        assert_eq!(Env::empty().home(), root);
        assert_eq!(Env::for_tests().home(), root);
        assert_eq!(Env::empty().with("HOME", "").home(), root);
        assert_eq!(
            crate::state::live_state_dir(&Env::for_tests()),
            root.join(crate::state::STATE_TAIL)
        );
    }

    #[test]
    fn the_process_env_without_home_keeps_the_platform_home() {
        assert_eq!(
            Env::process().without("HOME").home(),
            std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"))
        );
    }

    #[test]
    fn vault_names_hold_the_fixed_names_and_each_op_session_set() {
        let env = Env::empty()
            .with("OP_SESSION_abc", "x")
            .with("OP_SESSIONS", "y")
            .with("PATH", "/bin");
        let names = super::vault_names(&env);
        assert!(names.contains(&"OP_SESSION_abc".to_owned()));
        assert!(names.contains(&"BW_SESSION".to_owned()));
        assert!(names.contains(&"BITWARDENCLI_APPDATA_DIR".to_owned()));
        assert!(!names.contains(&"OP_SESSIONS".to_owned()));
        assert!(!names.contains(&"PATH".to_owned()));
    }

    #[test]
    fn tmpdir_is_nodes() {
        assert_eq!(Env::empty().tmpdir(), PathBuf::from("/tmp"));
        assert_eq!(
            Env::empty().with("TMPDIR", "/var/x/").tmpdir(),
            PathBuf::from("/var/x")
        );
        assert_eq!(
            Env::empty().with("TMPDIR", "").with("TEMP", "/t").tmpdir(),
            PathBuf::from("/t")
        );
        assert_eq!(
            Env::empty().with("TMPDIR", "/").tmpdir(),
            PathBuf::from("/")
        );
    }
}
