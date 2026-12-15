//! `overlord __spawner`: the one process allowed to run something as another Unix user. overlordd starts it at its
//! boot, before it drops every capability of its own (`caps::boot`); the spawner keeps `CAP_SETUID`, `CAP_SETGID`
//! and `CAP_KILL` in its ambient set, so the only program it ever executes, util-linux `setpriv`, may switch to the
//! requested user, clear its own capabilities (ambient and inheritable) and `exec` the session's program with none.
//!
//! It listens on `<state>/spawner.sock` (mode 0600; a peer whose uid is not the spawner's own is dropped), accepts only
//! the users its configuration names (never uid 0, never its own), signals only the children it started, and ends
//! them all and exits when its stdin (a pipe overlordd holds) closes. One thread per connection; nothing else runs.

use std::collections::BTreeMap;
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process, kill_process_group};

use super::users::{UnixUser, UserDb};
use super::wire::{Reply, Request, SPAWN_FDS, recv_request, write_reply};
use crate::locks::lock;

/// How long the spawner's children get after SIGTERM, once overlordd is gone, before SIGKILL.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// Who the spawner may run as, resolved once at its start.
#[derive(Debug, Clone)]
pub struct Allowed {
    /// The users a spawn may name, with their supplementary groups.
    pub users: BTreeMap<String, (UnixUser, Vec<u32>)>,
    /// The users a reap may name: the session pool, whose processes die with their lease.
    pub reapable: Vec<String>,
}

impl Allowed {
    /// `names` resolved in `db`; refused when one is missing, is root, or is `own_uid` (overlordd's).
    pub fn resolve(
        db: &UserDb,
        names: &[String],
        reapable: &[String],
        own_uid: u32,
    ) -> Result<Allowed, String> {
        let mut users = BTreeMap::new();
        for name in names {
            let user = db
                .user(name)
                .ok_or_else(|| format!("user {name} does not exist on this host"))?;
            if user.uid == 0 || user.uid == own_uid {
                return Err(format!(
                    "user {name} (uid {}) may not run sessions: it is root or overlordd's own",
                    user.uid
                ));
            }
            users.insert(name.clone(), (user.clone(), db.groups_of(user)));
        }
        Ok(Allowed {
            users,
            reapable: reapable.to_vec(),
        })
    }
}

#[derive(Debug)]
struct Live {
    /// The children running, by pid, with their user's uid.
    children: Mutex<BTreeMap<u32, u32>>,
}

/// The argv that runs `argv` as `user` in `groups` with no capability: `setpriv`'s own.
pub fn setpriv_argv(
    setpriv: &Path,
    user: &UnixUser,
    groups: &[u32],
    argv: &[String],
) -> Vec<String> {
    let groups = groups
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mut out = vec![
        setpriv.to_string_lossy().into_owned(),
        format!("--reuid={}", user.uid),
        format!("--regid={}", user.gid),
        format!("--groups={groups}"),
        "--inh-caps=-all".to_owned(),
        "--ambient-caps=-all".to_owned(),
        "--no-new-privs".to_owned(),
        "--".to_owned(),
    ];
    out.extend(argv.iter().cloned());
    out
}

/// Serve until stdin closes. Returns only on a setup error (the socket, a missing capability): the caller exits 1.
pub fn serve(socket: &Path, setpriv: PathBuf, allowed: Allowed) -> io::Result<()> {
    super::caps::require_spawner_caps()?;
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o007));
    match std::fs::remove_file(socket) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
    let own_uid = rustix::process::geteuid().as_raw();
    let live = Arc::new(Live {
        children: Mutex::new(BTreeMap::new()),
    });
    {
        let live = Arc::clone(&live);
        let socket = socket.to_path_buf();
        std::thread::spawn(move || {
            // overlordd holds the other end of stdin: its end, closed or crashed, ends every session it started.
            let _ = io::copy(&mut io::stdin(), &mut io::sink());
            stop_all(&live);
            let _ = std::fs::remove_file(&socket);
            std::process::exit(0);
        });
    }
    let mut out = io::stdout();
    writeln!(out, "ready")?;
    out.flush()?;
    let allowed = Arc::new(allowed);
    let setpriv = Arc::new(setpriv);
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        match rustix::net::sockopt::socket_peercred(&conn) {
            Ok(cred) if cred.uid.as_raw() == own_uid => {}
            _ => continue,
        }
        let (live, allowed, setpriv) = (
            Arc::clone(&live),
            Arc::clone(&allowed),
            Arc::clone(&setpriv),
        );
        std::thread::spawn(move || handle(conn, &live, &allowed, &setpriv));
    }
    Ok(())
}

fn handle(mut conn: UnixStream, live: &Live, allowed: &Allowed, setpriv: &Path) {
    let reply = match recv_request(&conn) {
        Err(e) => Reply::Refused {
            error: format!("spawner: {e}"),
        },
        Ok((
            Request::Spawn {
                user,
                argv,
                env,
                cwd,
                group,
            },
            fds,
        )) => {
            let request = SpawnRequest {
                user,
                argv,
                env,
                cwd,
                group,
                fds,
            };
            return spawn(conn, live, allowed, setpriv, request);
        }
        Ok((Request::Signal { pid, signal, group }, _)) => Reply::Done {
            ok: signal_child(live, pid, signal, group),
        },
        Ok((Request::Reap { user }, _)) => {
            match allowed
                .users
                .get(&user)
                .filter(|_| allowed.reapable.contains(&user))
            {
                Some((u, _)) => Reply::Done {
                    ok: reap_uid(u.uid),
                },
                None => Reply::Refused {
                    error: format!("spawner: {user} is no pool user"),
                },
            }
        }
    };
    let _ = write_reply(&mut conn, &reply);
}

/// One `Request::Spawn` with the descriptors it carried.
struct SpawnRequest {
    user: String,
    argv: Vec<String>,
    env: BTreeMap<String, String>,
    cwd: String,
    group: bool,
    fds: Vec<OwnedFd>,
}

fn spawn(
    mut conn: UnixStream,
    live: &Live,
    allowed: &Allowed,
    setpriv: &Path,
    request: SpawnRequest,
) {
    let SpawnRequest {
        user,
        argv,
        env,
        cwd,
        group,
        fds,
    } = request;
    let user = user.as_str();
    let refuse = |conn: &mut UnixStream, error: String| {
        let _ = write_reply(conn, &Reply::Refused { error });
    };
    let Some((unix, groups)) = allowed.users.get(user) else {
        return refuse(&mut conn, format!("spawner: {user} is not a session user"));
    };
    if argv.is_empty() {
        return refuse(&mut conn, "spawner: an empty argv".to_owned());
    }
    let Ok::<[OwnedFd; SPAWN_FDS], _>([stdin, stdout, stderr]) = fds.try_into() else {
        return refuse(
            &mut conn,
            "spawner: a spawn carries three descriptors".to_owned(),
        );
    };
    let full = setpriv_argv(setpriv, unix, groups, &argv);
    let Some((program, rest)) = full.split_first() else {
        return;
    };
    let mut command = Command::new(program);
    command
        .args(rest)
        .env_clear()
        .envs(env)
        .current_dir(cwd)
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    if group {
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return refuse(&mut conn, format!("spawner: {program}: {e}")),
    };
    let pid = child.id();
    lock(&live.children).insert(pid, unix.uid);
    // The command's copies of the descriptors close with it: the child holds the only ones now.
    drop(command);
    let _ = write_reply(&mut conn, &Reply::Started { pid });
    let status = child
        .wait()
        .map_or(-1, std::os::unix::process::ExitStatusExt::into_raw);
    lock(&live.children).remove(&pid);
    let _ = write_reply(&mut conn, &Reply::Exited { status });
}

fn signal_child(live: &Live, pid: u32, signal: i32, group: bool) -> bool {
    if !lock(&live.children).contains_key(&pid) {
        return false;
    }
    let (Some(pid), Some(signal)) = (
        i32::try_from(pid).ok().and_then(Pid::from_raw),
        Signal::from_named_raw(signal),
    ) else {
        return false;
    };
    if group {
        kill_process_group(pid, signal).is_ok()
    } else {
        kill_process(pid, signal).is_ok()
    }
}

/// SIGKILL every process whose real uid is `uid`, read off `/proc`.
fn reap_uid(uid: u32) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<i32>().ok())
            .and_then(Pid::from_raw)
        else {
            continue;
        };
        if real_uid(&entry.path()) == Some(uid) {
            let _ = kill_process(pid, Signal::KILL);
        }
    }
    true
}

/// The real uid on `/proc/<pid>/status`' `Uid:` line.
pub fn real_uid(proc_dir: &Path) -> Option<u32> {
    let file = std::fs::File::open(proc_dir.join("status")).ok()?;
    BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .find_map(|line| {
            line.strip_prefix("Uid:")?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
}

/// SIGTERM every child's group and the child, then SIGKILL whatever still runs past [`STOP_GRACE`].
fn stop_all(live: &Live) {
    let pids: Vec<u32> = lock(&live.children).keys().copied().collect();
    let send = |signal| {
        for pid in &pids {
            if let Some(pid) = i32::try_from(*pid).ok().and_then(Pid::from_raw) {
                let _ = kill_process_group(pid, signal);
                let _ = kill_process(pid, signal);
            }
        }
    };
    send(Signal::TERM);
    let until = std::time::Instant::now() + STOP_GRACE;
    while std::time::Instant::now() < until && !lock(&live.children).is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    send(Signal::KILL);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn db() -> UserDb {
        UserDb::parse(
            "root:x:0:0::/root:/bin/sh\noverlord:x:1000:1000::/h:/bin/sh\noverlord-s01:x:1101:1101::/s:/bin/sh\n",
            "overlord-agents:x:1100:overlord-s01\n",
        )
    }

    #[test]
    fn only_existing_users_that_are_neither_root_nor_overlordds_own_are_allowed() {
        let ok = Allowed::resolve(&db(), &["overlord-s01".to_owned()], &[], 1000).unwrap();
        assert_eq!(ok.users["overlord-s01"].1, vec![1101, 1100]);
        let root = Allowed::resolve(&db(), &["root".to_owned()], &[], 1000).unwrap_err();
        assert!(root.contains("root or overlordd's own"), "{root}");
        let own = Allowed::resolve(&db(), &["overlord".to_owned()], &[], 1000).unwrap_err();
        assert!(own.contains("uid 1000"), "{own}");
        let missing = Allowed::resolve(&db(), &["nobody-here".to_owned()], &[], 1000).unwrap_err();
        assert!(missing.contains("does not exist"), "{missing}");
    }

    #[test]
    fn setpriv_switches_every_id_drops_every_capability_and_runs_the_argv_after_dashes() {
        let db = db();
        let user = db.user("overlord-s01").unwrap();
        let argv = setpriv_argv(
            Path::new("/usr/bin/setpriv"),
            user,
            &[1101, 1100],
            &["omp".to_owned(), "--mode".to_owned()],
        );
        assert_eq!(
            argv,
            [
                "/usr/bin/setpriv",
                "--reuid=1101",
                "--regid=1101",
                "--groups=1101,1100",
                "--inh-caps=-all",
                "--ambient-caps=-all",
                "--no-new-privs",
                "--",
                "omp",
                "--mode"
            ]
        );
    }

    #[test]
    fn a_processs_real_uid_is_read_off_proc() {
        let own = rustix::process::getuid().as_raw();
        assert_eq!(real_uid(Path::new("/proc/self")), Some(own));
    }
}
