//! overlordd for the tests of the `overlord` client: the client is overlordd's client, so a test serves the verb
//! route (`POST /api/verb`, the API as overlordd serves it) in process over its world's state dir, and turns each
//! command into that server's client ([`VerbServer::client`]).
//!
//! What a test sets on a command is the server's to read, never sent by the client: the command's environment
//! (`OVERLORD_NOW`, `FAKE_*`, …) becomes the environment the next verb runs in on the server, and the caller a test
//! names with `OVERLORD_SESSION` (in `OVERLORD_KEY`'s workspace, else the one that holds that session) becomes the session
//! token the client proves itself with; no `OVERLORD_SESSION` is the user's token, and a session no workspace holds has none.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use crate::api::{ApiDeps, ChildVerbs, Ran, Verbs, serve_app};
use crate::caller::profile_in;
use crate::cli::{Inputs, Invocation};
use crate::rpc::Backend;
use crate::rpc::fake::FakeHost;
use crate::store::tokens::{mint_session_token, mint_user_token};
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;
use crate::tests::in_process::InProcessServer;
use overlord_core::exec::Exec;
use overlord_core::state::StateDir;
use overlord_core::{Env, Error, RealExec, clock_from_env};
use overlord_db::Db;
use overlord_testkit::World;
use serde_json::Value;

/// The session hosts the tests serve, by state dir: what a verb run over that world acts on.
static HOSTS: LazyLock<Mutex<BTreeMap<PathBuf, Arc<dyn Backend>>>> = LazyLock::new(Mutex::default);

/// `rpc` as the session host of the world whose state dir is `state`, until the guard is dropped.
pub fn host(state: &Path, rpc: Arc<dyn Backend>) -> Hosted {
    HOSTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(state.to_path_buf(), rpc);
    Hosted(state.to_path_buf())
}

/// A served session host; dropping it takes it down.
#[derive(Debug)]
pub struct Hosted(PathBuf);

impl Drop for Hosted {
    fn drop(&mut self) {
        HOSTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
    }
}

/// The session host served for `env`'s world; one nobody serves does not answer.
fn host_of(env: &Env) -> Arc<dyn Backend> {
    let state = StateDir::resolve(env).unwrap().path().to_path_buf();
    HOSTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&state)
        .cloned()
        .unwrap_or_else(|| Arc::new(FakeHost::down()))
}

/// The programs the tests serve, by state dir: what the verbs run over that world start.
static EXECS: LazyLock<Mutex<BTreeMap<PathBuf, Arc<dyn Exec>>>> = LazyLock::new(Mutex::default);

/// `exec` as the runner of every program the verbs of the world whose state dir is `state` start (`gh`, `git`),
/// until the guard is dropped; without one they start the real programs.
pub fn programs(state: &Path, exec: Arc<dyn Exec>) -> Programs {
    EXECS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(state.to_path_buf(), exec);
    Programs(state.to_path_buf())
}

/// A served program runner; dropping it takes it down.
#[derive(Debug)]
pub struct Programs(PathBuf);

impl Drop for Programs {
    fn drop(&mut self) {
        EXECS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
    }
}

/// The program runner served for `env`'s world, else the real one.
fn exec_of(env: &Env) -> Arc<dyn Exec> {
    let state = StateDir::resolve(env).unwrap().path().to_path_buf();
    EXECS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&state)
        .cloned()
        .unwrap_or_else(|| Arc::new(RealExec::new(env.clone())))
}

/// The verbs, run in the environment the last command set, on the world's session host.
#[derive(Debug)]
struct EnvVerbs {
    env: Arc<Mutex<Env>>,
    exec: Arc<dyn Exec>,
    rpc: Arc<dyn Backend>,
}

impl EnvVerbs {
    fn child(&self) -> ChildVerbs {
        ChildVerbs::with_exec(
            &self.env.lock().unwrap(),
            Arc::clone(&self.exec),
            Arc::clone(&self.rpc),
        )
    }
}

impl Verbs for EnvVerbs {
    fn run(&self, argv: &[String]) -> Result<Value, Error> {
        self.child().run(argv)
    }

    fn run_from_token(&self, argv: &[String]) -> Result<Value, Error> {
        self.child().run_from_token(argv)
    }

    fn run_for(&self, argv: &[String], invocation: Invocation) -> Result<Ran, Error> {
        self.child().run_for(argv, invocation)
    }
}

/// One `overlord` invocation run in this process, the way a spawned binary would: a server over the world's state dir is
/// its overlordd, the environment set on it the server's environment for the verb, `OVERLORD_SESSION` its caller.
#[derive(Debug)]
pub struct Cli {
    vars: BTreeMap<String, Option<String>>,
    base: Env,
    args: Vec<String>,
    stdin: Vec<u8>,
    local_stdin: bool,
    /// The user approves in the panel what a run waits for ([`crate::approvals`]), and the run is made again.
    approved: bool,
}

/// What a [`Cli`] run printed and exited with.
#[derive(Debug)]
pub struct CliOut {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Cli {
    /// `world`'s environment, no arguments, an empty stdin.
    pub fn new(world: &World) -> Cli {
        Cli {
            vars: BTreeMap::new(),
            base: world.env.clone(),
            args: Vec::new(),
            stdin: Vec::new(),
            local_stdin: false,
            approved: false,
        }
    }

    /// `env` as the environment, no arguments, an empty stdin: for a test that holds an environment, not a world.
    pub fn over(env: &Env) -> Cli {
        Cli {
            vars: BTreeMap::new(),
            base: env.clone(),
            args: Vec::new(),
            stdin: Vec::new(),
            local_stdin: false,
            approved: false,
        }
    }

    pub fn args<I, S>(&mut self, args: I) -> &mut Cli
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.args
            .extend(args.into_iter().map(|a| a.as_ref().to_owned()));
        self
    }

    /// Hands `stdin` to the verb server-side as the client's own stdin, for a verb the client reads no stdin for.
    pub fn local_stdin(&mut self, stdin: impl AsRef<[u8]>) -> &mut Cli {
        self.stdin = stdin.as_ref().to_vec();
        self.local_stdin = true;
        self
    }

    /// A verb acting for the user that this run's token sends waits for the user's approval: approve it in the panel's
    /// stead and make the same call again, as the caller would once told.
    pub fn approved(&mut self) -> &mut Cli {
        self.approved = true;
        self
    }

    pub fn env(&mut self, key: &str, value: impl AsRef<str>) -> &mut Cli {
        self.vars
            .insert(key.to_owned(), Some(value.as_ref().to_owned()));
        self
    }

    pub fn env_remove(&mut self, key: &str) -> &mut Cli {
        self.vars.insert(key.to_owned(), None);
        self
    }

    pub fn stdin(&mut self, bytes: impl AsRef<[u8]>) -> &mut Cli {
        self.stdin = bytes.as_ref().to_vec();
        self
    }

    /// Runs the verb in this process with no verb server, as `overlord` runs a verb that needs no overlordd (`api get`,
    /// `doctor`, `job enqueue`): the environment is exactly the world's plus what was set on this `Cli`, and stdin is the
    /// bytes given (empty when none), never this process's own.
    pub fn run_local(&mut self) -> CliOut {
        let mut env = self.base.clone();
        for (key, value) in &self.vars {
            env = match value {
                Some(value) => env.with(key, value),
                None => env.without(key),
            };
        }
        let registry = crate::cli::registry(&env).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let invocation = Invocation {
            inputs: Inputs {
                stdin: Some(self.stdin.clone()),
                ..Inputs::default()
            },
            ..Invocation::default()
        };
        let code = registry.run_as(
            &self.args,
            &env,
            exec_of(&env),
            invocation,
            &mut out,
            &mut err,
        );
        CliOut {
            code,
            stdout: String::from_utf8(out).unwrap(),
            stderr: String::from_utf8(err).unwrap(),
        }
    }

    /// The environment one run reads: the base, every `vars` entry applied over it.
    fn resolved_env(&self) -> Env {
        let mut env = self.base.clone();
        for (key, value) in &self.vars {
            env = match value {
                Some(value) => env.with(key, value),
                None => env.without(key),
            };
        }
        env
    }

    /// Runs the verb and answers its exit code, stdout and stderr.
    pub fn run(&mut self) -> CliOut {
        let server = VerbServer::start(&self.resolved_env());
        self.run_over(&server)
    }

    /// [`run`](Self::run) against a server the caller already holds, so a test that drives many verbs starts the world
    /// once instead of once per command: a run's writes land on the server's own db handle, and the run still sets the
    /// server's environment, so a long sweep of verbs behaves exactly as one server per command would.
    pub fn run_over(&mut self, server: &VerbServer) -> CliOut {
        let first = self.run_once(server);
        if !self.approved {
            return first;
        }
        let waiting = serde_json::from_str::<Value>(first.stdout.trim())
            .ok()
            .and_then(|v| v.get("approval").and_then(Value::as_i64));
        let Some(id) = waiting else {
            return first;
        };
        let db = server.db();
        crate::approvals::decide(
            &db,
            id,
            true,
            clock_from_env(&self.resolved_env()).unwrap().now(),
        )
        .unwrap();
        drop(db);
        self.run_once(server)
    }

    fn run_once(&mut self, server: &VerbServer) -> CliOut {
        let env = self.resolved_env();
        let session = self
            .vars
            .get("OVERLORD_SESSION")
            .cloned()
            .flatten()
            .map(|a| a.trim().to_owned())
            .filter(|a| !a.is_empty());
        let key = self.vars.get("OVERLORD_KEY").cloned().flatten();
        let token = server.token(session.as_deref(), key.as_deref());
        *server.env.lock().unwrap() = env.clone();
        let client_env = env
            .with("OVERLORD_URL", &server.url)
            .with("OVERLORD_TOKEN", token);
        let registry = crate::cli::registry(&client_env).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = if self.local_stdin {
            let inputs = crate::cli::Inputs {
                remote: true,
                stdin: Some(self.stdin.clone()),
                ..crate::cli::Inputs::default()
            };
            let exec = exec_of(&client_env);
            let invocation = Invocation {
                inputs,
                ..Invocation::default()
            };
            registry.run_as(
                &self.args,
                &client_env,
                exec,
                invocation,
                &mut out,
                &mut err,
            )
        } else {
            crate::client::run(
                &registry,
                &self.args,
                &client_env,
                &mut self.stdin.as_slice(),
                &mut out,
                &mut err,
                false,
            )
        };
        CliOut {
            code,
            stdout: String::from_utf8(out).unwrap(),
            stderr: String::from_utf8(err).unwrap(),
        }
    }
}

/// The verb route of one world, answered in process on an origin of its own (no socket) until dropped.
pub struct VerbServer {
    pub url: String,
    base: Env,
    env: Arc<Mutex<Env>>,
    _served: InProcessServer,
}

impl VerbServer {
    /// Serves the world `env` names (its state dir, its session host socket) on `env`'s network, under the subscriber
    /// overlordd's `main` installs: a verb's log lines reach its client's stderr through it.
    pub fn start(env: &Env) -> VerbServer {
        crate::telemetry::subscriber::init();
        let shared = Arc::new(Mutex::new(env.clone()));
        let url = overlord_testkit::fake_origin();
        let db = Db::open(
            &overlord_db::path_in(StateDir::resolve(env).unwrap().path()),
            env,
        )
        .unwrap();
        let rpc = host_of(env);
        let swarm = Swarm::of(db, env, clock_from_env(env).unwrap(), Arc::clone(&rpc)).unwrap();
        let nodes = crate::node::link::Links::on_testdb(Arc::clone(&swarm.clock));
        let mut deps = ApiDeps::new(swarm, Arc::clone(&rpc), "test-bearer-unused", nodes);
        deps.verbs = Arc::new(EnvVerbs {
            env: Arc::clone(&shared),
            exec: exec_of(env),
            rpc,
        });
        let served = InProcessServer::serve(env, &url, serve_app(deps, None));
        VerbServer {
            url,
            base: env.clone(),
            env: shared,
            _served: served,
        }
    }

    /// `agent`'s token, in `key` when it is one of its workspaces, else in the first one that holds it; the user's without
    /// a session. overlordd mints a token only for a session a workspace holds, so any other session sends one that proves
    /// nobody.
    pub fn token(&self, session: Option<&str>, key: Option<&str>) -> String {
        let db = self.db();
        let now = 1.0;
        let Some(session) = session else {
            return mint_user_token(&db, "test", now).unwrap();
        };
        let member = |key: &str| profile_in(&db, key, session).ok().flatten().is_some();
        let held = key
            .filter(|key| member(key))
            .map(str::to_owned)
            .or_else(|| {
                list_workspaces(&db)
                    .unwrap()
                    .into_iter()
                    .map(|w| w.key)
                    .find(|key| member(key))
            });
        match held {
            Some(key) => mint_session_token(&db, &key, session, now).unwrap(),
            None => format!("ovl_a_no-token-minted-for-{session}"),
        }
    }

    fn db(&self) -> Db {
        Db::open(
            &overlord_db::path_in(StateDir::resolve(&self.base).unwrap().path()),
            &self.base,
        )
        .unwrap()
    }
}

/// `overlord <args>` in `env` with no overlordd behind it: the local leaves, help and usage, and the commands that
/// reach overlordd by `OVERLORD_URL` and `OVERLORD_TOKEN` alone.
pub fn run_client(env: &Env, args: &[&str]) -> CliOut {
    run_client_with_stdin(env, args, b"")
}

/// [`run_client`] with `stdin` as what the command reads.
pub fn run_client_with_stdin(env: &Env, args: &[&str], stdin: &[u8]) -> CliOut {
    let words: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let registry = crate::cli::registry(env).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::client::run(
        &registry,
        &words,
        env,
        &mut &*stdin,
        &mut out,
        &mut err,
        false,
    );
    CliOut {
        code,
        stdout: String::from_utf8(out).unwrap(),
        stderr: String::from_utf8(err).unwrap(),
    }
}
