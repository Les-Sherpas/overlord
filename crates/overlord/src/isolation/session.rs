//! overlordd's side of isolation: the spawner started at boot, and each session's user and area.
//!
//! A session's area is `<sessions root>/<session>/`, owner overlordd's user, group the session user's own, mode
//! `2770`: `home/` (`HOME`), `tmp/` (`TMPDIR`) and, for a non-main session, `agent/` (`PI_CODING_AGENT_DIR`: its
//! transcripts, `models.yml`, `mcp.json`, omp's credential key). A pool user is leased to the session whose area has
//! its group at `2770`; the lease ends with the session ([`Isolation::release`]): every process of that user is killed
//! first, then the area goes to `0700` of overlordd's user and group, which keeps the transcripts for overlordd and out
//! of the slot's next tenant's reach. A lease whose session is no longer live (an end no path released, a crash) goes
//! back through [`Isolation::release_ended`]: at overlordd's start, and before a start is refused for want of a free
//! user.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead as _, BufReader};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

use overlord_core::state::StateDir;
use overlord_core::version::agent_dir;
use overlord_core::{Env, Error};

use super::client::{SOCKET_NAME, SpawnerClient};
use super::spawner::{Allowed, serve};
use super::users::{UnixUser, UserDb};
use super::{IsolationConfig, encoded};
use crate::locks::lock;

/// The spawner overlordd started at its boot: its stdin, held open for overlordd's life, and how its start went.
static SPAWNER: OnceLock<Result<Mutex<Child>, String>> = OnceLock::new();

/// See [`super::boot`].
pub fn boot(args: &[String]) -> Option<i32> {
    match args.first().map(String::as_str) {
        Some("__spawner") => return Some(run_spawner()),
        Some("__code-git") => {
            if let Err(e) = super::caps::drop_all() {
                eprintln!("overlord: dropping capabilities: {e}");
                return Some(1);
            }
            return Some(super::code_git::main(args.get(1..).unwrap_or_default()));
        }
        Some("daemon") => {
            let env = Env::process();
            if let Some(config) = IsolationConfig::from_env(&env) {
                let _ = SPAWNER.set(start_spawner(&env, &config).map(Mutex::new));
            }
        }
        _ => {}
    }
    if super::caps::holds_any()
        && let Err(e) = super::caps::drop_all()
    {
        eprintln!("overlord: dropping capabilities: {e}");
        return Some(1);
    }
    None
}

fn spawner_socket(env: &Env) -> Result<PathBuf, Error> {
    Ok(StateDir::resolve(env)?.path().join(SOCKET_NAME))
}

/// `overlord __spawner`: serve until overlordd's end of stdin closes.
fn run_spawner() -> i32 {
    let env = Env::process();
    let started = (|| -> Result<(), String> {
        let config = IsolationConfig::from_env(&env)
            .ok_or("the spawner runs only with OVERLORD_SESSION_USERS set")?;
        let socket = spawner_socket(&env).map_err(|e| e.message().to_owned())?;
        let db = UserDb::system().map_err(|e| e.message().to_owned())?;
        let own = rustix::process::geteuid().as_raw();
        let allowed = Allowed::resolve(&db, &config.spawnable(), &config.pool, own)?;
        serve(&socket, config.setpriv.clone(), allowed).map_err(|e| e.to_string())
    })();
    match started {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("overlord spawner: {e}");
            1
        }
    }
}

/// Start `overlord __spawner` with this process's capabilities and wait for its `ready` line.
fn start_spawner(env: &Env, config: &IsolationConfig) -> Result<Child, String> {
    let exe = std::env::current_exe().map_err(|e| format!("overlord's own executable: {e}"))?;
    let mut child = Command::new(exe)
        .arg("__spawner")
        .env_clear()
        .envs(env.vars())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("the spawner did not start: {e}"))?;
    let mut line = String::new();
    let read = child
        .stdout
        .take()
        .map(|out| BufReader::new(out).read_line(&mut line));
    if line.trim() == "ready" {
        return Ok(child);
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(format!(
        "the spawner is not ready ({}; pool {}): see overlordd's log for its own words",
        match read {
            Some(Err(e)) => e.to_string(),
            _ => "it exited".to_owned(),
        },
        config.pool.join(",")
    ))
}

/// Why sessions cannot start isolated: the spawner's failed start, or none was started.
fn spawner_ready() -> Result<(), String> {
    match SPAWNER.get() {
        Some(Ok(_)) => Ok(()),
        Some(Err(e)) => Err(e.clone()),
        None => Err("no spawner was started at overlordd's boot".to_owned()),
    }
}

fn refused(why: impl std::fmt::Display) -> Error {
    Error::refused(format!("session isolation: {why}"))
}

/// Write `contents` to `path` for the area's group: `0640`, overlordd's, group `gid`.
fn shared_file(path: &Path, contents: &[u8], gid: u32) -> Result<(), Error> {
    shared_file_mode(path, contents, gid, 0o640)
}

/// [`shared_file`] at `mode`.
fn shared_file_mode(path: &Path, contents: &[u8], gid: u32, mode: u32) -> Result<(), Error> {
    crate::atomic_file::write_if_changed(path, contents, Some(mode))?;
    rustix::fs::chown(path, None, Some(rustix::fs::Gid::from_raw(gid)))
        .map_err(|e| Error::io(path, &e.into()))
}

/// A fresh agent mesh token: 32 random bytes as hex, as omp makes it (64 hex characters).
fn daemon_token() -> Result<String, Error> {
    use std::fmt::Write as _;
    use std::io::Read as _;
    let source = Path::new("/dev/urandom");
    let mut bytes = [0u8; 32];
    std::fs::File::open(source)
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| Error::io(source, &e))?;
    Ok(bytes.iter().fold(String::with_capacity(64), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    }))
}

/// `sh` single-quoted `text`.
fn sh_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// What a session's launch becomes under isolation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub user: String,
    pub area: PathBuf,
}

/// overlordd's isolation: its configuration, the host's users, the spawner.
#[derive(Debug)]
pub struct Isolation {
    pub config: IsolationConfig,
    db: UserDb,
    client: SpawnerClient,
    ready: Result<(), String>,
    own_uid: u32,
    own_gid: u32,
    /// overlordd's `HOME`, the shared agent dir and its own Mimic key file.
    home: PathBuf,
    shared_agent: PathBuf,
    own_mimic_key: PathBuf,
    state: PathBuf,
    /// omp's daemon dir (`OMP_DAEMON_DIR`): the agent mesh every session joins with the token in it.
    daemon_dir: PathBuf,
    overlord_exe: String,
    leases: Mutex<()>,
    /// Held while the agent mesh's token is made or taken back ([`Isolation::share_daemon_token`]).
    mesh: Mutex<()>,
}

impl Isolation {
    /// overlordd's, when isolation is on. A spawner that did not start, or a user the host lacks, leaves isolation on
    /// and every session start refused with the reason: never a session as overlordd's user by accident.
    pub fn for_daemon(env: &Env, overlord_exe: &str) -> Option<Arc<Isolation>> {
        let config = IsolationConfig::from_env(env)?;
        let (db, db_error) = match UserDb::system() {
            Ok(db) => (db, None),
            Err(e) => (UserDb::default(), Some(e.message().to_owned())),
        };
        let resolved = StateDir::resolve(env).map(|s| s.path().to_path_buf());
        let ready = spawner_ready().and(db_error.map_or(Ok(()), Err));
        let (socket, own_mimic_key, state) = match &resolved {
            Ok(dir) => (dir.join(SOCKET_NAME), dir.join("mimic-key"), dir.clone()),
            Err(_) => (PathBuf::new(), PathBuf::new(), PathBuf::new()),
        };
        Some(Arc::new(Isolation {
            ready: ready.and(resolved.map(|_| ()).map_err(|e| e.message().to_owned())),
            config,
            db,
            client: SpawnerClient::at(socket),
            own_uid: rustix::process::geteuid().as_raw(),
            own_gid: rustix::process::getegid().as_raw(),
            home: env.home(),
            shared_agent: agent_dir(env),
            own_mimic_key,
            state,
            daemon_dir: crate::omp::daemon_dir(env),
            overlord_exe: overlord_exe.to_owned(),
            leases: Mutex::new(()),
            mesh: Mutex::new(()),
        }))
    }

    /// A test's: these users, this spawner, this overlordd home and agent dir; ready.
    #[cfg(test)]
    pub fn for_test(config: IsolationConfig, db: UserDb, home: &Path, state: &Path) -> Isolation {
        Isolation {
            config,
            db,
            client: SpawnerClient::at(state.join(SOCKET_NAME)),
            ready: Ok(()),
            own_uid: rustix::process::geteuid().as_raw(),
            own_gid: rustix::process::getegid().as_raw(),
            home: home.to_path_buf(),
            shared_agent: home.join(".local/share/overlord/agent"),
            own_mimic_key: state.join("mimic-key"),
            state: state.to_path_buf(),
            daemon_dir: home.join(".local/share/overlord/omp/root/run/daemon"),
            overlord_exe: "/opt/overlord/bin/overlord".to_owned(),
            leases: Mutex::new(()),
            mesh: Mutex::new(()),
        }
    }

    pub fn client(&self) -> &SpawnerClient {
        &self.client
    }

    fn user(&self, name: &str) -> Result<&UnixUser, Error> {
        self.db
            .user(name)
            .ok_or_else(|| refused(format!("user {name} does not exist on this host")))
    }

    /// [`super::AGENTS_GROUP`]'s gid.
    fn agents_gid(&self) -> Result<u32, Error> {
        self.db
            .group(super::AGENTS_GROUP)
            .map(|g| g.gid)
            .ok_or_else(|| {
                refused(format!(
                    "group {} does not exist on this host",
                    super::AGENTS_GROUP
                ))
            })
    }

    fn area_of(&self, session: &str) -> PathBuf {
        self.config.sessions_root.join(encoded(session))
    }

    /// The pool user whose group `area` is shared with, while its lease holds (mode `2770`, owner overlordd's user).
    fn leased_by(&self, area: &Path) -> Option<&UnixUser> {
        let meta = std::fs::symlink_metadata(area).ok()?;
        if !meta.is_dir() || meta.uid() != self.own_uid || meta.mode() & 0o070 == 0 {
            return None;
        }
        self.config
            .pool
            .iter()
            .filter_map(|name| self.db.user(name))
            .find(|u| u.gid == meta.gid())
    }

    /// The user a session runs as now, if it holds one: its lease, or the main user for a main session's area.
    pub fn user_of(&self, session: &str) -> Option<String> {
        let area = self.area_of(session);
        if let Some(user) = self.leased_by(&area) {
            return Some(user.name.clone());
        }
        let meta = std::fs::symlink_metadata(&area).ok()?;
        let main = self.db.user(&self.config.main_user)?;
        (meta.uid() == self.own_uid && meta.mode() & 0o070 != 0 && meta.gid() == main.gid)
            .then(|| main.name.clone())
    }

    /// Who a `with_credentials` command `session` asked runs as: its user and its area's home and tmp.
    pub fn run_as(&self, session: &str) -> Option<crate::vault::run::RunAs> {
        let user = self.user_of(session)?;
        let area = self.area_of(session);
        Some(crate::vault::run::RunAs {
            user,
            home: area.join("home"),
            tmp: area.join("tmp"),
        })
    }

    /// The session's user: the main user for a main session, else its lease, or the first free pool user. With none
    /// free, the leases of the areas whose session is not in `live` go back first ([`Self::release_ended`]); only then
    /// is the start refused.
    fn take_user(
        &self,
        session: &str,
        main: bool,
        live: &BTreeSet<String>,
    ) -> Result<UnixUser, Error> {
        if main {
            return self.user(&self.config.main_user).cloned();
        }
        let _alone = lock(&self.leases);
        if let Some(user) = self.leased_by(&self.area_of(session)) {
            return Ok(user.clone());
        }
        if let Some(user) = self.free_user()? {
            return Ok(user);
        }
        if !self.release_ended_locked(live).is_empty()
            && let Some(user) = self.free_user()?
        {
            return Ok(user);
        }
        Err(refused(format!(
            "every session user is leased ({} in OVERLORD_SESSION_USERS): close a session or grow the pool",
            self.config.pool.len()
        )))
    }

    /// The first pool user no area leases. Under `leases`.
    fn free_user(&self) -> Result<Option<UnixUser>, Error> {
        let mut taken = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&self.config.sessions_root) {
            for entry in entries.flatten() {
                if let Some(user) = self.leased_by(&entry.path()) {
                    taken.push(user.gid);
                }
            }
        }
        for name in &self.config.pool {
            let user = self.user(name)?;
            if !taken.contains(&user.gid) {
                return Ok(Some(user.clone()));
            }
        }
        Ok(None)
    }

    /// `dir` made (or kept) as overlordd's, group `gid`, mode `mode`.
    fn shared_dir(&self, dir: &Path, gid: u32, mode: u32) -> Result<(), Error> {
        match std::fs::symlink_metadata(dir) {
            Ok(meta) if meta.is_dir() && meta.uid() == self.own_uid => {}
            Ok(_) => {
                return Err(refused(format!(
                    "{} is not a directory of overlordd's user: remove it",
                    dir.display()
                )));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                std::fs::create_dir(dir).map_err(|e| Error::io(dir, &e))?;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                    .map_err(|e| Error::io(dir, &e))?;
            }
            Err(e) => return Err(Error::io(dir, &e)),
        }
        rustix::fs::chown(dir, None, Some(rustix::fs::Gid::from_raw(gid)))
            .map_err(|e| Error::io(dir, &e.into()))?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode))
            .map_err(|e| Error::io(dir, &e))
    }

    /// The session's user and area, ready: `env` (the child's whole environment) gets the area's `HOME` and `TMPDIR`,
    /// and, for a non-main session, its own agent dir; `argv`'s `--resume` of a transcript in the shared agent dir is
    /// copied into the area first. `live`: every session the host holds, whose lease no shortage of users may take.
    pub fn prepare(
        &self,
        session: &str,
        main: bool,
        live: &BTreeSet<String>,
        env: &mut BTreeMap<String, String>,
        argv: &mut [String],
        cwd: &str,
    ) -> Result<Prepared, Error> {
        self.ready.clone().map_err(refused)?;
        let user = self.take_user(session, main, live)?;
        let area = self.area_of(session);
        // Sticky: the session cannot rename away what overlordd keeps there (its read-only `omp/`).
        self.shared_dir(&area, user.gid, AREA_MODE)?;
        self.publish_launch_files(argv, &area.join("omp"), user.gid)?;
        let home = area.join("home");
        let tmp = area.join("tmp");
        for dir in [&home, &tmp] {
            self.shared_dir(dir, user.gid, 0o2770)?;
        }
        self.seed_home(&home, user.gid)?;
        for name in [
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
            "GH_CONFIG_DIR",
            "PI_CONFIG_DIR",
            super::SESSION_USERS_VAR,
            super::CODE_USER_VAR,
            overlord_core::exec::CODE_GIT_VAR,
        ] {
            env.remove(name);
        }
        let text = |p: &Path| p.to_string_lossy().into_owned();
        env.insert("HOME".to_owned(), text(&home));
        env.insert("USER".to_owned(), user.name.clone());
        env.insert("LOGNAME".to_owned(), user.name.clone());
        for name in ["TMPDIR", "TMP", "TEMP"] {
            env.insert(name.to_owned(), text(&tmp));
        }
        let shims = text(&home.join(SHIM_DIR));
        let path = match env.get("PATH").map(String::as_str) {
            Some(path) if path.split(':').next() == Some(shims.as_str()) => path.to_owned(),
            Some(path) if !path.is_empty() => format!("{shims}:{path}"),
            _ => format!("{shims}:/usr/local/bin:/usr/bin:/bin"),
        };
        env.insert("PATH".to_owned(), path);
        if !main {
            let agent = area.join("agent");
            self.shared_dir(&agent, user.gid, 0o2770)?;
            self.seed_agent(&agent, user.gid)?;
            self.adopt_resume(argv, &agent, user.gid)?;
            env.insert("PI_CODING_AGENT_DIR".to_owned(), text(&agent));
            env.insert(
                "OMP_CREDENTIAL_KEY_FILE".to_owned(),
                text(&agent.join("credential.key")),
            );
        }
        self.share_cwd(Path::new(cwd))?;
        self.share_daemon_token()?;
        Ok(Prepared {
            user: user.name,
            area,
        })
    }

    /// The files `argv` hands omp (its `--config` overlays, `-e` extensions with the directory they import from,
    /// `--append-system-prompt` files) copied under `omp` (`2750`, overlordd's, the session's group; files `0640`) and
    /// `argv` pointed at the copies: overlordd writes the originals for itself alone (its umask is `0007`), and a session
    /// reads its copies without being able to change them.
    fn publish_launch_files(&self, argv: &mut [String], omp: &Path, gid: u32) -> Result<(), Error> {
        let _ = std::fs::remove_dir_all(omp);
        self.shared_dir(omp, gid, 0o2750)?;
        let mut extensions: Option<(PathBuf, PathBuf)> = None;
        let mut i = 1;
        let mut n = 0;
        while i < argv.len() {
            let flag = argv.get(i - 1).cloned().unwrap_or_default();
            let Some(original) = argv.get(i).map(PathBuf::from) else {
                break;
            };
            let published = match flag.as_str() {
                "--config" | "--append-system-prompt" => {
                    n += 1;
                    let dir = omp.join(n.to_string());
                    self.shared_dir(&dir, gid, 0o2750)?;
                    let name = original.file_name().unwrap_or_default();
                    let copy = dir.join(name);
                    let bytes = std::fs::read(&original).map_err(|e| Error::io(&original, &e))?;
                    shared_file(&copy, &bytes, gid)?;
                    Some(copy)
                }
                "-e" => {
                    let Some(source) = original.parent().map(Path::to_path_buf) else {
                        return Ok(());
                    };
                    let target = omp.join("extensions");
                    if extensions.as_ref().is_none_or(|(from, _)| *from != source) {
                        self.copy_tree(&source, &target, gid)?;
                        extensions = Some((source.clone(), target.clone()));
                    }
                    original
                        .strip_prefix(&source)
                        .ok()
                        .map(|rel| target.join(rel))
                }
                _ => None,
            };
            if let (Some(copy), Some(slot)) = (published, argv.get_mut(i)) {
                *slot = copy.to_string_lossy().into_owned();
                i += 2;
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    /// `from`'s regular files and directories copied under `to`, read-only to `gid`.
    fn copy_tree(&self, from: &Path, to: &Path, gid: u32) -> Result<(), Error> {
        self.shared_dir(to, gid, 0o2750)?;
        for entry in std::fs::read_dir(from).map_err(|e| Error::io(from, &e))? {
            let entry = entry.map_err(|e| Error::io(from, &e))?;
            let path = entry.path();
            let kind = entry.file_type().map_err(|e| Error::io(&path, &e))?;
            let dest = to.join(entry.file_name());
            if kind.is_dir() {
                self.copy_tree(&path, &dest, gid)?;
            } else if kind.is_file() {
                let bytes = std::fs::read(&path).map_err(|e| Error::io(&path, &e))?;
                shared_file(&dest, &bytes, gid)?;
            }
        }
        Ok(())
    }

    /// The area's home: `.gitconfig` (a copy of overlordd's own first, then GitHub credentials through `overlord git-credential`,
    /// every repository trusted and shared with the group), `~/.local/bin/gh` (`overlord gh-shim`, first on the
    /// session's `PATH`), and links to overlordd's toolchains and omp's shared parts.
    fn seed_home(&self, home: &Path, gid: u32) -> Result<(), Error> {
        // A copy, not an include: overlordd's home is closed to sessions. Its credential helpers come first and are
        // reset by the empty `helper =` below.
        let own = std::fs::read_to_string(self.home.join(".gitconfig")).unwrap_or_default();
        let gitconfig = format!(
            "{own}\n[credential \"https://github.com\"]\n\thelper =\n\thelper = !{exe} git-credential\n\tuseHttpPath = true\n[safe]\n\tdirectory = *\n[core]\n\tsharedRepository = group\n",
            exe = self.overlord_exe,
        );
        shared_file(&home.join(".gitconfig"), gitconfig.as_bytes(), gid)?;
        self.shared_dir(&home.join(".local"), gid, 0o2770)?;
        let shims = home.join(SHIM_DIR);
        self.shared_dir(&shims, gid, 0o2770)?;
        let gh = format!(
            "#!/bin/sh\nexec {} gh-shim -- \"$@\"\n",
            sh_quoted(&self.overlord_exe)
        );
        shared_file_mode(&shims.join("gh"), gh.as_bytes(), gid, 0o750)?;
        let omp = home.join(".omp");
        self.shared_dir(&omp, gid, 0o2770)?;
        for tail in HOME_LINKS {
            let target = self.home.join(tail);
            let link = home.join(tail);
            if !target.exists() || std::fs::symlink_metadata(&link).is_ok() {
                continue;
            }
            std::os::unix::fs::symlink(&target, &link).map_err(|e| Error::io(&link, &e))?;
        }
        Ok(())
    }

    /// The area's agent dir: `models.yml` (refused while it still reads overlordd's own Mimic key) and `mcp.json`,
    /// copied from the shared agent dir as overlordd wrote them.
    fn seed_agent(&self, agent: &Path, gid: u32) -> Result<(), Error> {
        let models = self.shared_agent.join("models.yml");
        match std::fs::read_to_string(&models) {
            Ok(text) => {
                let own = self.own_mimic_key.to_string_lossy();
                if !own.is_empty() && text.contains(own.as_ref()) {
                    return Err(refused(format!(
                        "{} still reads overlordd's own Mimic key; it must read the sessions' gateway key {} (refresh models: `overlord mimic sync`)",
                        models.display(),
                        self.config.gateway_key_file().display()
                    )));
                }
                shared_file(&agent.join("models.yml"), text.as_bytes(), gid)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(&models, &e)),
        }
        let mcp = self.shared_agent.join("mcp.json");
        match std::fs::read(&mcp) {
            Ok(bytes) => shared_file(&agent.join("mcp.json"), &bytes, gid)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(&mcp, &e)),
        }
        Ok(())
    }

    /// A `--resume <file>` under the shared agent dir (a session started before isolation) becomes a copy under the
    /// area's agent dir, at the same relative path.
    fn adopt_resume(&self, argv: &mut [String], agent: &Path, gid: u32) -> Result<(), Error> {
        let Some(at) = argv.iter().position(|a| a == "--resume") else {
            return Ok(());
        };
        let Some(path) = argv.get(at + 1).map(PathBuf::from) else {
            return Ok(());
        };
        let Ok(rel) = path.strip_prefix(&self.shared_agent) else {
            return Ok(());
        };
        let copy = agent.join(rel);
        if !copy.exists() {
            let mut dir = agent.to_path_buf();
            for part in rel.parent().map(Path::components).into_iter().flatten() {
                dir.push(part);
                self.shared_dir(&dir, gid, 0o2770)?;
            }
            let bytes = std::fs::read(&path).map_err(|e| Error::io(&path, &e))?;
            crate::atomic_file::write_if_changed(&copy, &bytes, Some(0o660))?;
            rustix::fs::chown(&copy, None, Some(rustix::fs::Gid::from_raw(gid)))
                .map_err(|e| Error::io(&copy, &e.into()))?;
        }
        if let Some(slot) = argv.get_mut(at + 1) {
            *slot = copy.to_string_lossy().into_owned();
        }
        Ok(())
    }

    /// A session whose directory is overlordd's own under its state dir (`sessions/<name>`, `workspaces/<key>`) gets
    /// it shared with the agents' group, setgid, never with the session user's own: a workspace's directory is where
    /// its main session and its special roles all start, each as its own user, and a session's own directory outlives
    /// its lease (resumed, it may run as another pool user, who must reach what the first one made there). What
    /// overlordd or an earlier user left inside is the host's to share (`docker/server/setup`, overlord-ansible), as
    /// root: overlordd cannot change another user's file. A worktree's group is the code tree's, set by the host.
    fn share_cwd(&self, cwd: &Path) -> Result<(), Error> {
        let under_state = ["sessions", "workspaces"]
            .iter()
            .any(|tail| cwd.parent() == Some(self.state.join(tail).as_path()));
        if !under_state {
            return Ok(());
        }
        self.shared_dir(cwd, self.agents_gid()?, 0o2770)
    }

    /// The agent mesh's token (`<daemon dir>/token`), which every session's omp reads to join the mesh, made readable
    /// to them all: overlordd's, `0640`, the agents' group (the mesh is shared, a known limit of the spec). omp makes
    /// it `0600` of whoever makes it first, so overlordd makes it before any session runs, takes back the one its own
    /// omp made, and replaces one another user made, which only that user reads. The daemon dir is `2770` of the
    /// agents' group, the directories on the way `0711`.
    fn share_daemon_token(&self) -> Result<(), Error> {
        // Sessions start concurrently: one at a time here, for the directories on the way and the temp file's name.
        let _alone = lock(&self.mesh);
        let agents = self.agents_gid()?;
        let dir = &self.daemon_dir;
        let missing: Vec<&Path> = dir
            .ancestors()
            .skip(1)
            .take_while(|d| !d.exists())
            .collect();
        for on_the_way in missing.into_iter().rev() {
            std::fs::create_dir(on_the_way).map_err(|e| Error::io(on_the_way, &e))?;
            std::fs::set_permissions(on_the_way, std::fs::Permissions::from_mode(0o711))
                .map_err(|e| Error::io(on_the_way, &e))?;
        }
        self.shared_dir(dir, agents, 0o2770)?;
        let token = dir.join("token");
        // Bounded: a token another omp keeps making under overlordd fails the start rather than looping.
        for _ in 0..3 {
            match std::fs::symlink_metadata(&token) {
                Ok(meta) if meta.is_file() && meta.uid() == self.own_uid => {
                    if meta.gid() != agents {
                        rustix::fs::chown(&token, None, Some(rustix::fs::Gid::from_raw(agents)))
                            .map_err(|e| Error::io(&token, &e.into()))?;
                    }
                    if meta.gid() != agents || meta.mode() & 0o7777 != 0o640 {
                        std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o640))
                            .map_err(|e| Error::io(&token, &e))?;
                    }
                    return Ok(());
                }
                Ok(_) => match std::fs::remove_file(&token) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(Error::io(&token, &e)),
                },
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    // Published with a link, as omp does: an omp making it at the same moment keeps its own, which
                    // the next turn of the loop takes back if it is overlordd's.
                    let temp = dir.join(format!(".token.overlord.{}", std::process::id()));
                    shared_file(&temp, daemon_token()?.as_bytes(), agents)?;
                    let linked = std::fs::hard_link(&temp, &token);
                    let _ = std::fs::remove_file(&temp);
                    match linked {
                        Ok(()) => return Ok(()),
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(e) => return Err(Error::io(&token, &e)),
                    }
                }
                Err(e) => return Err(Error::io(&token, &e)),
            }
        }
        Err(refused(format!(
            "{} keeps being made by another user: it must be overlordd's, readable by {}",
            token.display(),
            super::AGENTS_GROUP
        )))
    }

    /// The session ended: its pool user's every process is killed, then its area becomes overlordd's alone (`0700`,
    /// overlordd's group) and its `tmp/` goes. A reap that fails leaves the lease held, so the user goes to no other session while its
    /// processes may run: the next [`Self::release_ended`] tries again.
    pub fn release(&self, session: &str) {
        let _alone = lock(&self.leases);
        let area = self.area_of(session);
        let leased = self.leased_by(&area).map(|u| u.name.clone());
        self.end_lease(&area, leased.as_deref());
    }

    /// Release the lease of every area whose session is not in `live` (a session that ended on a path that released
    /// nothing: an agent killed from outside then closed, a row dropped while overlordd was down, a crash); each pool
    /// user's processes are reaped first, unless a live area leases the same user. Returns the areas released, by
    /// directory name. Main-user areas are no lease and are left alone.
    pub fn release_ended(&self, live: &BTreeSet<String>) -> Vec<String> {
        let _alone = lock(&self.leases);
        self.release_ended_locked(live)
    }

    /// [`Self::release_ended`] under `leases`.
    fn release_ended_locked(&self, live: &BTreeSet<String>) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.config.sessions_root) else {
            return Vec::new();
        };
        let live_areas: BTreeSet<String> = live.iter().map(|s| encoded(s)).collect();
        let mut live_gids = BTreeSet::new();
        let mut ended = Vec::new();
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let area = entry.path();
            let Some(user) = self.leased_by(&area) else {
                continue;
            };
            if live_areas.contains(&name) {
                live_gids.insert(user.gid);
            } else {
                ended.push((name, area, user.name.clone(), user.gid));
            }
        }
        let mut released = Vec::new();
        for (name, area, user, gid) in ended {
            let reap = (!live_gids.contains(&gid)).then_some(user.as_str());
            if self.end_lease(&area, reap) {
                released.push(name);
            }
        }
        released
    }

    /// `reap`'s every process killed, then `area` locked to `0700` of overlordd's group and its `tmp/` removed; true
    /// once it is. Nothing for an area that is not overlordd's directory, nor while `reap`'s reap fails (the lease
    /// stays).
    fn end_lease(&self, area: &Path, reap: Option<&str>) -> bool {
        let Ok(meta) = std::fs::symlink_metadata(area) else {
            return false;
        };
        if !meta.is_dir() || meta.uid() != self.own_uid {
            return false;
        }
        if let Some(user) = reap {
            match self.client.reap(user) {
                Ok(true) => {}
                Ok(false) => {
                    tracing::warn!(
                        "session isolation: {user}'s processes not reaped: {} keeps its lease",
                        area.display()
                    );
                    return false;
                }
                Err(e) => {
                    tracing::warn!(
                        "session isolation: reaping {user}'s processes: {e}: {} keeps its lease",
                        area.display()
                    );
                    return false;
                }
            }
        }
        let _ = std::fs::set_permissions(area, std::fs::Permissions::from_mode(0o700));
        let _ = rustix::fs::chown(area, None, Some(rustix::fs::Gid::from_raw(self.own_gid)));
        let _ = std::fs::remove_dir_all(area.join("tmp"));
        true
    }
}

impl super::SessionUsers for Isolation {
    fn prepare(
        &self,
        session: &str,
        main: bool,
        live: &BTreeSet<String>,
        env: &mut BTreeMap<String, String>,
        argv: &mut [String],
        cwd: &str,
    ) -> Result<String, Error> {
        Isolation::prepare(self, session, main, live, env, argv, cwd).map(|p| p.user)
    }

    fn release(&self, session: &str) {
        Isolation::release(self, session);
    }

    fn release_ended(&self, live: &BTreeSet<String>) -> Vec<String> {
        Isolation::release_ended(self, live)
    }

    fn user_of(&self, session: &str) -> Option<String> {
        Isolation::user_of(self, session)
    }
}

/// The session's own commands, under its home, first on its `PATH`: `gh` (`overlord gh-shim`).
const SHIM_DIR: &str = ".local/bin";

/// A session's area: overlordd's, the session's group, setgid (what is made inside is the group's) and sticky.
const AREA_MODE: u32 = 0o3770;

/// What a session's home links to in overlordd's: the toolchains (their caches group-writable, set by the host) and
/// omp's shared, read-only parts (its plugins, native addons, marketplaces; `~/.agents/skills`).
const HOME_LINKS: [&str; 7] = [
    ".cargo",
    ".rustup",
    ".bun",
    ".agents",
    ".omp/plugins",
    ".omp/natives",
    ".omp/marketplaces.json",
];

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Isolation, UnixUser) {
        let gid = rustix::process::getegid().as_raw();
        setup_with(&[("overlord-s01", gid)], gid)
    }

    /// `pool`'s users with their own groups, the agents' group `agents`.
    fn setup_with(pool: &[(&str, u32)], agents: u32) -> (tempfile::TempDir, Isolation, UnixUser) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("sessions-root");
        std::fs::create_dir_all(&root).unwrap();
        let home = dir.path().join("home");
        let state = dir.path().join("state");
        std::fs::create_dir_all(home.join(".local/share/overlord/agent")).unwrap();
        std::fs::create_dir_all(state.join("sessions")).unwrap();
        std::fs::create_dir_all(home.join(".cargo")).unwrap();
        let uid = rustix::process::geteuid().as_raw();
        let gid = rustix::process::getegid().as_raw();
        // The test runs as one user: its own groups stand in for the slots' and the agents', which is all `chown` lets
        // it give.
        let mut passwd = format!(
            "me:x:{uid}:{gid}::/h:/bin/sh\noverlord-main:x:{}:{gid}::/m:/bin/sh\n",
            uid + 1
        );
        for ((name, group), n) in pool.iter().zip(2..) {
            use std::fmt::Write as _;
            writeln!(passwd, "{name}:x:{}:{group}::/s:/bin/sh", uid + n).unwrap();
        }
        let db = UserDb::parse(&passwd, &format!("overlord-agents:x:{agents}:\n"));
        let config = IsolationConfig {
            pool: pool.iter().map(|(name, _)| (*name).to_owned()).collect(),
            main_user: "overlord-main".to_owned(),
            code_user: "overlord-code".to_owned(),
            sessions_root: root,
            setpriv: PathBuf::from("/usr/bin/setpriv"),
        };
        let user = db.user(pool[0].0).unwrap().clone();
        let mut iso = Isolation::for_test(config, db, &home, &state);
        iso.client = fake_spawner(dir.path());
        (dir, iso, user)
    }

    /// A spawner on a socket under `dir` that answers each reap `ok` and appends its user to `<dir>/reaped`, or answers
    /// `ok: false` while `<dir>/reap-fails` exists.
    fn fake_spawner(dir: &Path) -> SpawnerClient {
        use super::super::wire::{Reply, Request, recv_request, write_reply};
        use std::io::Write as _;
        let socket = dir.join("s.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let dir = dir.to_path_buf();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut conn) = conn else {
                    return;
                };
                let Ok((Request::Reap { user }, _)) = recv_request(&conn) else {
                    continue;
                };
                let ok = !dir.join("reap-fails").exists();
                if ok {
                    let mut log = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(dir.join("reaped"))
                        .unwrap();
                    writeln!(log, "{user}").unwrap();
                }
                let _ = write_reply(&mut conn, &Reply::Done { ok });
            }
        });
        SpawnerClient::at(socket)
    }

    /// The users the fake spawner reaped, in order.
    fn reaped(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("reaped"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn live(sessions: &[&str]) -> BTreeSet<String> {
        sessions.iter().map(|s| (*s).to_owned()).collect()
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().mode() & 0o7777
    }

    #[test]
    fn a_session_gets_an_area_its_home_tmp_and_agent_dir_and_a_resumed_transcript_moves_in() {
        let (dir, iso, user) = setup();
        let shared = dir.path().join("home/.local/share/overlord/agent");
        std::fs::write(shared.join("models.yml"), "apiKey: \"!cat '/gw'\"\n").unwrap();
        std::fs::write(shared.join("mcp.json"), "{}\n").unwrap();
        std::fs::create_dir_all(shared.join("sessions/-w")).unwrap();
        std::fs::write(shared.join("sessions/-w/s.jsonl"), "line\n").unwrap();
        let mut env = BTreeMap::from([
            ("XDG_CONFIG_HOME".to_owned(), "/x".to_owned()),
            ("OVERLORD_SESSION".to_owned(), "A".to_owned()),
        ]);
        let mut argv = vec![
            "omp".to_owned(),
            "--resume".to_owned(),
            shared
                .join("sessions/-w/s.jsonl")
                .to_string_lossy()
                .into_owned(),
        ];
        let cwd = dir.path().join("state/sessions/a");
        std::fs::create_dir_all(&cwd).unwrap();
        let prepared = iso
            .prepare(
                "A b",
                false,
                &BTreeSet::new(),
                &mut env,
                &mut argv,
                &cwd.to_string_lossy(),
            )
            .unwrap();
        assert_eq!(prepared.user, user.name);
        let area = iso.config.sessions_root.join("A%20b");
        assert_eq!(prepared.area, area);
        let mode = |p: &Path| std::fs::metadata(p).unwrap().mode() & 0o7777;
        assert_eq!(mode(&area), AREA_MODE);
        assert_eq!(mode(&cwd), 0o2770);
        assert_eq!(env["HOME"], area.join("home").to_string_lossy());
        assert_eq!(env["TMPDIR"], area.join("tmp").to_string_lossy());
        assert_eq!(
            env["PI_CODING_AGENT_DIR"],
            area.join("agent").to_string_lossy()
        );
        assert_eq!(env["OVERLORD_SESSION"], "A");
        assert!(!env.contains_key("XDG_CONFIG_HOME"));
        assert_eq!(
            argv[2],
            area.join("agent/sessions/-w/s.jsonl").to_string_lossy()
        );
        assert_eq!(std::fs::read_to_string(&argv[2]).unwrap(), "line\n");
        assert_eq!(
            std::fs::read_to_string(area.join("agent/mcp.json")).unwrap(),
            "{}\n"
        );
        let gitconfig = std::fs::read_to_string(area.join("home/.gitconfig")).unwrap();
        assert!(
            gitconfig.contains("helper = !/opt/overlord/bin/overlord git-credential"),
            "{gitconfig}"
        );
        let shim = area.join("home/.local/bin/gh");
        assert_eq!(
            std::fs::read_to_string(&shim).unwrap(),
            "#!/bin/sh\nexec '/opt/overlord/bin/overlord' gh-shim -- \"$@\"\n"
        );
        assert_eq!(mode(&shim), 0o750);
        let shims = area.join("home/.local/bin").to_string_lossy().into_owned();
        assert!(
            env["PATH"].starts_with(&format!("{shims}:")),
            "{}",
            env["PATH"]
        );
        assert!(
            std::fs::symlink_metadata(area.join("home/.cargo"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(iso.user_of("A b").as_deref(), Some("overlord-s01"));
    }

    #[test]
    fn the_pool_runs_out_and_a_release_frees_its_user_and_locks_the_area() {
        let (dir, iso, _user) = setup();
        let mut argv = vec!["omp".to_owned()];
        iso.prepare(
            "one",
            false,
            &BTreeSet::new(),
            &mut BTreeMap::new(),
            &mut argv,
            "/",
        )
        .unwrap();
        let again = iso
            .prepare(
                "one",
                false,
                &BTreeSet::new(),
                &mut BTreeMap::new(),
                &mut argv,
                "/",
            )
            .unwrap();
        assert_eq!(again.user, "overlord-s01");
        let full = iso
            .prepare(
                "two",
                false,
                &live(&["one", "two"]),
                &mut BTreeMap::new(),
                &mut argv,
                "/",
            )
            .unwrap_err();
        assert!(
            full.message().contains("every session user is leased"),
            "{full:?}"
        );
        iso.release("one");
        let area = iso.config.sessions_root.join("one");
        assert_eq!(std::fs::metadata(&area).unwrap().mode() & 0o7777, 0o700);
        assert_eq!(iso.user_of("one"), None);
        assert_eq!(reaped(dir.path()), ["overlord-s01"]);
        let next = iso
            .prepare(
                "two",
                false,
                &BTreeSet::new(),
                &mut BTreeMap::new(),
                &mut argv,
                "/",
            )
            .unwrap();
        assert_eq!(next.user, "overlord-s01");
    }

    /// The leak of 2026-12-16: a session ended where nothing released its lease (here an area leased, then its session
    /// gone without `release`), and every later start was refused while its area held the pool's one user. A start
    /// short of users releases the leases of the sessions the host does not hold, reaping their user first.
    #[test]
    fn a_start_short_of_users_takes_back_the_lease_of_an_ended_session_and_never_a_live_ones() {
        let (dir, iso, _user) = setup();
        let mut argv = vec!["omp".to_owned()];
        iso.prepare(
            "gone",
            false,
            &live(&["gone"]),
            &mut BTreeMap::new(),
            &mut argv,
            "/",
        )
        .unwrap();
        let gone = iso.config.sessions_root.join("gone");
        std::fs::write(gone.join("tmp/left"), "x").unwrap();
        let refused = iso
            .prepare(
                "next",
                false,
                &live(&["gone", "next"]),
                &mut BTreeMap::new(),
                &mut argv,
                "/",
            )
            .unwrap_err();
        assert!(
            refused.message().contains("every session user is leased"),
            "{refused:?}"
        );
        assert_eq!(mode(&gone), AREA_MODE, "a live session's lease stays");
        assert_eq!(reaped(dir.path()), Vec::<String>::new());

        let next = iso
            .prepare(
                "next",
                false,
                &live(&["next"]),
                &mut BTreeMap::new(),
                &mut argv,
                "/",
            )
            .unwrap();
        assert_eq!(next.user, "overlord-s01");
        assert_eq!(reaped(dir.path()), ["overlord-s01"]);
        assert_eq!(mode(&gone), 0o700);
        assert_eq!(
            std::fs::metadata(&gone).unwrap().gid(),
            rustix::process::getegid().as_raw()
        );
        assert!(!gone.join("tmp").exists());
        assert_eq!(iso.user_of("gone"), None);
        assert_eq!(iso.user_of("next").as_deref(), Some("overlord-s01"));
    }

    /// overlordd's start: every area whose session holds no entry goes back, its user's processes reaped first; a live
    /// session's lease stays as it is.
    #[test]
    fn release_ended_frees_only_the_areas_of_sessions_not_live() {
        let Some(other) = another_gid() else {
            eprintln!("skipped: this process holds one group only");
            return;
        };
        let own = rustix::process::getegid().as_raw();
        let (dir, iso, _user) = setup_with(&[("overlord-s01", own), ("overlord-s02", other)], own);
        let mut argv = vec!["omp".to_owned()];
        for (session, user) in [("Retired-1", "overlord-s01"), ("Running-2", "overlord-s02")] {
            let prepared = iso
                .prepare(
                    session,
                    false,
                    &BTreeSet::new(),
                    &mut BTreeMap::new(),
                    &mut argv,
                    "/",
                )
                .unwrap();
            assert_eq!(prepared.user, user);
        }

        assert_eq!(iso.release_ended(&live(&["Running-2"])), ["Retired-1"]);
        assert_eq!(reaped(dir.path()), ["overlord-s01"]);
        assert_eq!(mode(&iso.config.sessions_root.join("Retired-1")), 0o700);
        assert_eq!(iso.user_of("Retired-1"), None);
        assert_eq!(iso.user_of("Running-2").as_deref(), Some("overlord-s02"));
        assert_eq!(
            iso.release_ended(&live(&["Running-2"])),
            Vec::<String>::new()
        );
        assert_eq!(reaped(dir.path()), ["overlord-s01"], "nothing reaped twice");
    }

    /// A pool user whose processes could not be killed is never leased to another session: its area keeps the lease
    /// until a reap succeeds.
    #[test]
    fn an_end_whose_reap_fails_keeps_the_lease() {
        let (dir, iso, _user) = setup();
        let mut argv = vec!["omp".to_owned()];
        iso.prepare(
            "one",
            false,
            &BTreeSet::new(),
            &mut BTreeMap::new(),
            &mut argv,
            "/",
        )
        .unwrap();
        let area = iso.config.sessions_root.join("one");
        std::fs::write(dir.path().join("reap-fails"), "").unwrap();
        iso.release("one");
        assert_eq!(mode(&area), AREA_MODE);
        assert_eq!(iso.release_ended(&BTreeSet::new()), Vec::<String>::new());
        assert_eq!(iso.user_of("one").as_deref(), Some("overlord-s01"));
        std::fs::remove_file(dir.path().join("reap-fails")).unwrap();
        assert_eq!(iso.release_ended(&BTreeSet::new()), ["one"]);
        assert_eq!(mode(&area), 0o700);
    }

    #[test]
    fn a_main_session_keeps_the_shared_agent_dir_and_a_models_file_reading_overlordds_key_is_refused()
     {
        let (dir, iso, _user) = setup();
        // One test user's group stands in for every slot's here, so the worker is refused before the main area exists.
        let shared = dir.path().join("home/.local/share/overlord/agent");
        let own = dir.path().join("state/mimic-key");
        std::fs::write(
            shared.join("models.yml"),
            format!("apiKey: \"!cat '{}'\"\n", own.display()),
        )
        .unwrap();
        let refused = iso
            .prepare(
                "W",
                false,
                &BTreeSet::new(),
                &mut BTreeMap::new(),
                &mut ["omp".to_owned()],
                "/",
            )
            .unwrap_err();
        assert!(refused.message().contains("gateway key"), "{refused:?}");
        let mut env = BTreeMap::new();
        let main = iso
            .prepare(
                "M",
                true,
                &BTreeSet::new(),
                &mut env,
                &mut ["omp".to_owned()],
                "/",
            )
            .unwrap();
        assert_eq!(main.user, "overlord-main");
        assert!(!env.contains_key("PI_CODING_AGENT_DIR"));
    }

    #[test]
    fn the_files_omp_is_handed_are_published_read_only_in_the_area_and_the_argv_points_at_them() {
        let (dir, iso, _user) = setup();
        let ext = dir.path().join("ext");
        std::fs::create_dir_all(ext.join("lib")).unwrap();
        std::fs::write(ext.join("guard.ts"), "import './lib/o.ts'").unwrap();
        std::fs::write(ext.join("lib/o.ts"), "export {}").unwrap();
        let overlay = dir.path().join("config.yml");
        std::fs::write(&overlay, "a: 1\n").unwrap();
        let prompt = dir.path().join("brief.md");
        std::fs::write(&prompt, "be good\n").unwrap();
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let mut argv = vec![
            "omp".to_owned(),
            "--config".to_owned(),
            text(&overlay),
            "-e".to_owned(),
            text(&ext.join("guard.ts")),
            "--mode".to_owned(),
            "rpc-ui".to_owned(),
            "--append-system-prompt".to_owned(),
            text(&prompt),
        ];
        let prepared = iso
            .prepare(
                "P",
                false,
                &BTreeSet::new(),
                &mut BTreeMap::new(),
                &mut argv,
                "/",
            )
            .unwrap();
        let omp = prepared.area.join("omp");
        assert_eq!(argv[2], text(&omp.join("1/config.yml")));
        assert_eq!(argv[4], text(&omp.join("extensions/guard.ts")));
        assert_eq!(argv[5..7], ["--mode", "rpc-ui"]);
        assert_eq!(argv[8], text(&omp.join("2/brief.md")));
        assert_eq!(
            std::fs::read_to_string(omp.join("extensions/lib/o.ts")).unwrap(),
            "export {}"
        );
        let mode = |p: &Path| std::fs::metadata(p).unwrap().mode() & 0o7777;
        assert_eq!(mode(&omp), 0o2750);
        assert_eq!(mode(&omp.join("extensions/lib")), 0o2750);
        assert_eq!(mode(&omp.join("1/config.yml")), 0o640);
    }

    /// A group of this process's other than its own, which `chown` lets it give: one of its supplementary groups, any
    /// group for root. `None`: the host gives the test none, and the test cannot tell two groups apart.
    fn another_gid() -> Option<u32> {
        let own = rustix::process::getegid().as_raw();
        if rustix::process::geteuid().is_root() {
            return Some(own.wrapping_add(4242));
        }
        rustix::process::getgroups()
            .ok()?
            .into_iter()
            .map(rustix::fs::Gid::as_raw)
            .find(|g| *g != own)
    }

    #[test]
    fn sessions_of_two_pool_users_started_in_one_workspace_dir_both_keep_it_in_the_agents_group() {
        let Some(other) = another_gid() else {
            eprintln!("skipped: this process holds one group only");
            return;
        };
        let agents = rustix::process::getegid().as_raw();
        let (dir, iso, _user) =
            setup_with(&[("overlord-s01", agents), ("overlord-s02", other)], agents);
        let ws = dir.path().join("state/workspaces/perso-overlord");
        let own = dir.path().join("state/sessions/w2");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        let mut argv = vec!["omp".to_owned()];
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let first = iso
            .prepare(
                "orchestrator",
                false,
                &BTreeSet::new(),
                &mut BTreeMap::new(),
                &mut argv,
                &text(&ws),
            )
            .unwrap();
        let second = iso
            .prepare(
                "reviewer",
                false,
                &BTreeSet::new(),
                &mut BTreeMap::new(),
                &mut argv,
                &text(&ws),
            )
            .unwrap();
        assert_eq!(
            (first.user.as_str(), second.user.as_str()),
            ("overlord-s01", "overlord-s02")
        );
        let meta = std::fs::metadata(&ws).unwrap();
        assert_eq!(
            meta.gid(),
            agents,
            "the last session to start took the workspace dir's group"
        );
        assert_eq!(meta.mode() & 0o7777, 0o2770);
        // A session's own dir too: it outlives its lease, and the next user it runs as reaches what the last one made.
        iso.release("reviewer");
        let resumed = iso
            .prepare(
                "w2",
                false,
                &BTreeSet::new(),
                &mut BTreeMap::new(),
                &mut argv,
                &text(&own),
            )
            .unwrap();
        assert_eq!(resumed.user, "overlord-s02");
        let meta = std::fs::metadata(&own).unwrap();
        assert_eq!((meta.gid(), meta.mode() & 0o7777), (agents, 0o2770));
    }

    #[test]
    fn the_agent_mesh_token_omp_made_its_makers_alone_is_made_readable_to_the_agents_group() {
        let Some(other) = another_gid() else {
            eprintln!("skipped: this process holds one group only");
            return;
        };
        let own = rustix::process::getegid().as_raw();
        let (_dir, iso, _user) = setup_with(&[("overlord-s01", own)], other);
        let token = iso.daemon_dir.join("token");
        std::fs::create_dir_all(&iso.daemon_dir).unwrap();
        // As omp's daemon makes it: `0600`, its maker's.
        crate::atomic_file::write(&token, b"0123abcd", Some(0o600)).unwrap();
        iso.prepare(
            "S",
            false,
            &BTreeSet::new(),
            &mut BTreeMap::new(),
            &mut ["omp".to_owned()],
            "/",
        )
        .unwrap();
        let meta = std::fs::metadata(&token).unwrap();
        assert_eq!((meta.gid(), meta.mode() & 0o7777), (other, 0o640));
        assert_eq!(std::fs::read_to_string(&token).unwrap(), "0123abcd");
        let dir = std::fs::metadata(&iso.daemon_dir).unwrap();
        assert_eq!((dir.gid(), dir.mode() & 0o7777), (other, 0o2770));
    }

    #[test]
    fn a_missing_agent_mesh_token_is_made_before_any_session_and_the_way_to_it_is_traversable() {
        let (dir, iso, _user) = setup();
        let agents = rustix::process::getegid().as_raw();
        iso.prepare(
            "M",
            true,
            &BTreeSet::new(),
            &mut BTreeMap::new(),
            &mut ["omp".to_owned()],
            "/",
        )
        .unwrap();
        let token = std::fs::read_to_string(iso.daemon_dir.join("token")).unwrap();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()), "{token}");
        let meta = std::fs::metadata(iso.daemon_dir.join("token")).unwrap();
        assert_eq!((meta.gid(), meta.mode() & 0o7777), (agents, 0o640));
        let run = dir.path().join("home/.local/share/overlord/omp/root/run");
        assert_eq!(std::fs::metadata(&run).unwrap().mode() & 0o7777, 0o711);
        // A second start keeps it: sessions already on the mesh hold it.
        iso.prepare(
            "M",
            true,
            &BTreeSet::new(),
            &mut BTreeMap::new(),
            &mut ["omp".to_owned()],
            "/",
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(iso.daemon_dir.join("token")).unwrap(),
            token
        );
    }
}
