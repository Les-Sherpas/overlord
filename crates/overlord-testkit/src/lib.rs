//! What overlord's unit tests share: a throwaway world (state dir and environment) and the in-process fakes of its peers
//! (Anthropic, Vigie).
//!
//! [`World`] is the TS test preload as a value: a temp dir holding the state dir, a home and an install
//! dir, and the `Env` a test passes to the code under test, with `OVERLORD_UNDER_TEST` set
//! so the live state dir refuses. Nothing here reads or changes the process's own environment but `PATH`.

pub mod fake_anthropic;
pub mod fake_vigie;

use std::path::{Path, PathBuf};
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
mod tests {
    use super::World;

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
