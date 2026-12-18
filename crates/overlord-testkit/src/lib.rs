//! What overlord's unit tests share: a throwaway world (state dir and environment) and the in-process fakes of its peers
//! (Anthropic, Vigie).
//!
//! [`World`] is the TS test preload as a value: a temp dir holding the state dir, a home and an install
//! dir, and the `Env` a test passes to the code under test, with `OVERLORD_UNDER_TEST` set
//! so the live state dir refuses. Nothing here reads or changes the process's own environment but `PATH`.

pub mod fake_anthropic;
pub mod fake_vigie;

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicU16, Ordering};

use overlord_core::Env;
use overlord_core::http::HttpRoutes;
use tempfile::TempDir;

/// A temp dir and the environment that points every overlord path into it.
#[derive(Debug)]
pub struct World {
    pub dir: TempDir,
    pub env: Env,
}

impl World {
    /// A fresh world: `HOME`, `OVERLORD_STATE_DIR`, `OVERLORD_INSTALL_DIR` and `OVERLORD_DAEMON_CONFIG` under the
    /// temp dir (none of them created), `OVERLORD_OMP` naming a program that does not exist (a session start fails:
    /// a test that starts one runs the fake agent as its omp), `OVERLORD_UNDER_TEST=1`, `LC_ALL=C`, and the process's
    /// `PATH`.
    ///
    /// # Panics
    ///
    /// When no temp dir can be created: no test can run then.
    #[allow(clippy::expect_used)]
    pub fn new() -> World {
        refuse_live_process_home();
        let dir = tempfile::Builder::new()
            .prefix("overlord-test-")
            .tempdir()
            .expect("a test needs a temp dir");
        let root = dir.path();
        let path = Env::process()
            .get("PATH")
            .unwrap_or("/usr/bin:/bin")
            .to_owned();
        let env = Env::empty()
            .with_http_routes(HttpRoutes::sealed())
            .with("PATH", path)
            .with("HOME", root.join("home").to_string_lossy())
            .with("OVERLORD_STATE_DIR", root.join("state").to_string_lossy())
            .with(
                "OVERLORD_INSTALL_DIR",
                root.join("install").to_string_lossy(),
            )
            .with(
                "OVERLORD_DAEMON_CONFIG",
                root.join("overlordd.json").to_string_lossy(),
            )
            .with("OVERLORD_OMP", root.join("no-omp").to_string_lossy())
            .with("OVERLORD_UNDER_TEST", "1")
            .with("LC_ALL", "C");
        World { dir, env }
    }

    /// The temp dir.
    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// `$OVERLORD_STATE_DIR`.
    pub fn state_dir(&self) -> PathBuf {
        self.root().join("state")
    }
}

/// The first live overlord state a test process could reach through its own environment, as the variable to fix and
/// the directory it found: `<HOME>/.local/state/overlord` or `<HOME>/.local/share/overlord` (the live state and agent
/// dirs), or the same under `XDG_STATE_HOME` / `XDG_DATA_HOME`.
pub fn live_state_reachable(
    home: Option<&str>,
    xdg_state_home: Option<&str>,
    xdg_data_home: Option<&str>,
) -> Option<(&'static str, PathBuf)> {
    let candidates = [
        (
            "HOME",
            home.map(|h| Path::new(h).join(".local/state/overlord")),
        ),
        (
            "HOME",
            home.map(|h| Path::new(h).join(".local/share/overlord")),
        ),
        (
            "XDG_STATE_HOME",
            xdg_state_home.map(|d| Path::new(d).join("overlord")),
        ),
        (
            "XDG_DATA_HOME",
            xdg_data_home.map(|d| Path::new(d).join("overlord")),
        ),
    ];
    candidates
        .into_iter()
        .find_map(|(var, dir)| dir.filter(|d| d.exists()).map(|d| (var, d)))
}

/// Refuses to start a test world in a process whose `HOME` or `XDG_*` hold a live overlord state: a test that loses its
/// own `Env` (a mutant, a bug) would write it.
///
/// # Panics
///
/// When such a state exists; the message names the variable to fix. Run the tests through `just test`,
/// `cargo nextest run` (`.config/nextest.toml`) or `scripts/ci/isolated-env.sh <command>`, which give them a throwaway home.
#[allow(clippy::panic)]
pub fn refuse_live_process_home() {
    static CHECKED: Once = Once::new();
    CHECKED.call_once(|| {
        let var = |name| std::env::var(name).ok();
        if let Some((name, dir)) = live_state_reachable(
            var("HOME").as_deref(),
            var("XDG_STATE_HOME").as_deref(),
            var("XDG_DATA_HOME").as_deref(),
        ) {
            panic!(
                "this test process's {name} reaches a live overlord state ({}): tests must run with a throwaway {name}. \
                 Run them through `just test`, `cargo nextest run` or `scripts/ci/isolated-env.sh <command>`",
                dir.display()
            );
        }
    });
}

/// A fresh origin for an in-process fake: `http://127.0.0.1:<port>`, a port no other fake of this process was given.
/// Nothing listens on it; the fake's route on the test's network answers it.
pub fn fake_origin() -> String {
    static NEXT: AtomicU16 = AtomicU16::new(20_000);
    format!("http://127.0.0.1:{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// A whole reply: `status`, `headers`, `body`; `content-type: application/json` unless `headers` name another.
///
/// # Panics
///
/// When a header name or value is not valid HTTP: a fake's script is wrong then.
#[allow(clippy::expect_used)]
pub fn json_reply(
    status: u16,
    headers: &[(String, String)],
    body: Vec<u8>,
) -> http::Response<Vec<u8>> {
    let mut reply = http::Response::builder().status(status);
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        reply = reply.header("content-type", "application/json");
    }
    for (name, value) in headers {
        reply = reply.header(name, value);
    }
    reply.body(body).expect("a fake's reply is valid HTTP")
}

impl Default for World {
    fn default() -> World {
        World::new()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{World, live_state_reachable, refuse_live_process_home};

    #[test]
    fn a_home_holding_a_live_state_dir_is_refused_naming_its_variable() {
        let home = tempfile::tempdir().expect("temp dir");
        let h = home.path().to_str();
        assert_eq!(live_state_reachable(h, None, None), None);
        std::fs::create_dir_all(home.path().join(".local/state/overlord")).expect("mkdir");
        let (name, dir) = live_state_reachable(h, None, None).expect("refused");
        assert_eq!(name, "HOME");
        assert!(dir.ends_with(".local/state/overlord"));

        let xdg = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(xdg.path().join("overlord")).expect("mkdir");
        let (name, _) = live_state_reachable(None, None, xdg.path().to_str()).expect("refused");
        assert_eq!(name, "XDG_DATA_HOME");
    }

    /// Fails in any test binary of this workspace run with a real home: the runner's isolation is the thing under test.
    #[test]
    fn this_test_process_runs_in_a_throwaway_home() {
        refuse_live_process_home();
    }

    #[test]
    fn a_world_points_everything_into_its_temp_dir() {
        let world = World::new();
        let root = world.root().to_string_lossy().into_owned();
        for name in [
            "HOME",
            "OVERLORD_STATE_DIR",
            "OVERLORD_INSTALL_DIR",
            "OVERLORD_DAEMON_CONFIG",
        ] {
            assert!(
                world.env.get(name).is_some_and(|v| v.starts_with(&root)),
                "{name}"
            );
        }
        assert_eq!(world.env.get("OVERLORD_UNDER_TEST"), Some("1"));
        assert!(world.env.http_routes().is_sealed());
        assert!(!world.state_dir().exists());
    }
}
