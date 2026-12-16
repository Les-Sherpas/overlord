//! What runs lavish-axi on this host: the node `doctor --host` finds (the runtime's `bin/`, else `PATH`),
//! lavish's own `cli.mjs` from the install under `<root>/tools` (`scripts/lavish-install.ts`), and the environment every lavish process gets. The
//! supervisor (`runtime`), the wrapper command and the archive all start from here.

use std::path::{Path, PathBuf};
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::state::StateDir;
use overlord_core::version::overlord_root;
use overlord_core::{Env, Error};

use super::adapter;
use crate::doctor::host::{at_least, find_program, version_in};
use crate::tool_pins::{self, Kind};

/// The oldest node lavish-axi runs on (`engines.node` of its package).
pub const NODE_FLOOR: &str = "22.0.0";
/// How long `node --version` may take.
const NODE_VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// A node, lavish's cli and the state dir a lavish process of this host uses.
#[derive(Debug, Clone)]
pub struct Tools {
    pub node: PathBuf,
    pub cli: PathBuf,
    state: PathBuf,
    home: String,
    path: String,
}

impl Tools {
    /// The tools with lavish's state under `<state>/lavish`.
    pub fn of(env: &Env, exec: &dyn Exec) -> Result<Tools, Error> {
        let state = StateDir::resolve(env)?.path().join("lavish");
        Tools::build(env, exec, state, None)
    }

    /// [`Tools::of`] for lavish-axi `version`: what `Lavish::ensure` starts, the pin's or the one a test's runtime names
    /// (`Lavish::at_version`). The row still names the program inside the install.
    pub fn of_at(env: &Env, exec: &dyn Exec, version: &str) -> Result<Tools, Error> {
        let state = StateDir::resolve(env)?.path().join("lavish");
        Tools::build(env, exec, state, Some(version))
    }

    /// The tools with lavish's state in `state`.
    pub fn of_in(env: &Env, exec: &dyn Exec, state: PathBuf) -> Result<Tools, Error> {
        Tools::build(env, exec, state, None)
    }

    fn build(
        env: &Env,
        exec: &dyn Exec,
        state: PathBuf,
        version: Option<&str>,
    ) -> Result<Tools, Error> {
        let fix = "install it (the server image ships node; `bun scripts/lavish-install.ts` installs lavish-axi)";
        let node = find_program(env, "node").ok_or_else(|| {
            Error::refused(format!(
                "node is in neither the runtime's bin/ nor on PATH: {fix}"
            ))
        })?;
        let said = exec.run(
            &Call::new([node.to_string_lossy().as_ref(), "--version"])
                .timeout(NODE_VERSION_TIMEOUT),
        );
        let node_version = version_in(&format!("{}\n{}", said.out, said.err)).ok_or_else(|| {
            Error::refused(format!("{} printed no version: {fix}", node.display()))
        })?;
        if !at_least(&node_version, NODE_FLOOR) {
            return Err(Error::refused(format!(
                "node {node_version} is older than {NODE_FLOOR}, which lavish-axi needs: {fix}"
            )));
        }
        let pin = tool_pins::get(Kind::Npm, "lavish-axi")
            .ok_or_else(|| Error::internal("pins.lock has no lavish-axi row"))?;
        let version = version.unwrap_or(&pin.version);
        let root = overlord_root(env);
        let bin = pin.bin().unwrap_or_default();
        let cli = root
            .join("tools")
            .join(format!("{}-{version}", pin.name))
            .join(bin);
        if !cli.is_file() {
            return Err(Error::refused(format!(
                "lavish-axi {version} is not installed: {fix}"
            )));
        }
        let node_dir = node.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        let root_bin = root.join("bin");
        let mut parts = vec![node_dir.to_string_lossy().into_owned()];
        for entry in std::iter::once(root_bin.to_string_lossy().into_owned()).chain(
            env.get("PATH")
                .unwrap_or_default()
                .split(':')
                .map(str::to_owned),
        ) {
            if !entry.is_empty() && !parts.contains(&entry) {
                parts.push(entry);
            }
        }
        Ok(Tools {
            node,
            cli,
            state,
            home: env.get("HOME").unwrap_or_default().to_owned(),
            path: parts.join(":"),
        })
    }

    pub fn state_dir(&self) -> &Path {
        &self.state
    }

    /// `node cli.mjs <args>`, as an argv.
    pub fn argv(&self, args: &[String]) -> Vec<String> {
        let mut line = vec![
            self.node.to_string_lossy().into_owned(),
            self.cli.to_string_lossy().into_owned(),
        ];
        line.extend(args.iter().cloned());
        line
    }

    /// What follows `node` to run the server on `port`.
    pub fn server_args(&self, port: u16) -> Vec<String> {
        adapter::server_args(&self.cli, port)
    }

    /// The environment of any lavish command.
    pub fn env(&self) -> Vec<(String, String)> {
        adapter::child_env(&self.state, &self.home, &self.path)
    }

    /// The environment of the server.
    pub fn server_env(&self) -> Vec<(String, String)> {
        adapter::server_env(&self.state, &self.home, &self.path)
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use overlord_core::Env;
    use overlord_core::exec::{FakeExec, Ran};

    use super::*;

    fn exe(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A root with the pinned lavish install; node is wherever `node_dir` says (None: nowhere).
    fn world(node_dir: Option<&Path>, cli: bool) -> (tempfile::TempDir, Env) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        if let Some(node_dir) = node_dir {
            exe(&node_dir.join("node"));
        }
        if cli {
            let pin = crate::tool_pins::get(crate::tool_pins::Kind::Npm, "lavish-axi").unwrap();
            let file = root
                .join("tools")
                .join(format!("{}-{}", pin.name, pin.version))
                .join(pin.bin().unwrap());
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        let path = node_dir.map_or("/usr/bin".to_owned(), |d| {
            format!("{}:/usr/bin", d.display())
        });
        let env = Env::empty()
            .with("OVERLORD_ROOT", root.to_string_lossy())
            .with(
                "OVERLORD_STATE_DIR",
                dir.path().join("state").to_string_lossy(),
            )
            .with("HOME", dir.path().join("home").to_string_lossy())
            .with("PATH", path);
        (dir, env)
    }

    fn node_says(version: &str) -> FakeExec {
        FakeExec::new().on("--version", Ran::ok(format!("{version}\n")))
    }

    #[test]
    fn node_on_path_outside_the_runtime_is_the_one_used_and_leads_the_childs_path() {
        let homebrew = tempfile::tempdir().unwrap();
        let (dir, env) = world(Some(homebrew.path()), true);
        let tools = Tools::of(&env, &node_says("v26.13.1")).unwrap();
        assert_eq!(tools.node, homebrew.path().join("node"));
        assert!(
            tools
                .cli
                .ends_with("tools/lavish-axi-0.1.100/node_modules/lavish-axi/dist/cli.mjs")
        );
        assert_eq!(tools.state_dir(), dir.path().join("state/lavish"));
        let value = |env: &[(String, String)], name: &str| {
            env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
        };
        let path = value(&tools.env(), "PATH").unwrap();
        let root_bin = dir.path().join("root/bin");
        assert_eq!(
            path,
            format!(
                "{}:{}:/usr/bin",
                homebrew.path().display(),
                root_bin.display()
            )
        );
        assert_eq!(
            value(&tools.server_env(), "LAVISH_AXI_HOST").as_deref(),
            Some("127.0.0.1")
        );
        assert_eq!(value(&tools.env(), "LAVISH_AXI_HOST"), None);
        assert_eq!(
            tools.argv(&["design".to_owned()]),
            [
                tools.node.to_string_lossy().into_owned(),
                tools.cli.to_string_lossy().into_owned(),
                "design".to_owned()
            ]
        );
        assert_eq!(tools.server_args(4410)[1..], ["server", "--port", "4410"]);
    }

    #[test]
    fn a_missing_node_a_node_below_the_floor_and_a_missing_install_are_refused_with_the_fix() {
        let (_dir, env) = world(None, true);
        let refused = Tools::of(&env, &node_says("v26.13.1"))
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("node") && refused.contains("scripts/lavish-install.ts"),
            "{refused}"
        );
        let homebrew = tempfile::tempdir().unwrap();
        let (_dir, env) = world(Some(homebrew.path()), true);
        let old = Tools::of(&env, &node_says("v20.11.0"))
            .unwrap_err()
            .to_string();
        assert!(old.contains("20.11.0") && old.contains(NODE_FLOOR), "{old}");
        let (_dir, env) = world(Some(homebrew.path()), false);
        let bare = Tools::of(&env, &node_says("v26.13.1"))
            .unwrap_err()
            .to_string();
        assert!(
            bare.contains("lavish-axi 0.1.100 is not installed")
                && bare.contains("scripts/lavish-install.ts"),
            "{bare}"
        );
    }

    #[test]
    fn a_named_version_is_looked_for_under_its_own_folder() {
        let homebrew = tempfile::tempdir().unwrap();
        let (dir, env) = world(Some(homebrew.path()), true);
        let missing = Tools::of_at(&env, &node_says("v26.13.1"), "9.9.9")
            .unwrap_err()
            .to_string();
        assert!(
            missing.contains("lavish-axi 9.9.9 is not installed")
                && missing.contains("scripts/lavish-install.ts"),
            "{missing}"
        );
        let file = dir
            .path()
            .join("root/tools/lavish-axi-9.9.9/node_modules/lavish-axi/dist/cli.mjs");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        let tools = Tools::of_at(&env, &node_says("v26.13.1"), "9.9.9").unwrap();
        assert_eq!(tools.cli, file);
        assert_eq!(tools.state_dir(), dir.path().join("state/lavish"));
    }
}
