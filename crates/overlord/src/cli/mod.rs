//! The CLI's verbs as a registry over
//! `overlord_core::cli`'s tree (parsed by `clap`), and the command tree itself (`tree.rs`).
//!
//! The registry starts as the whole tree with every handler a stub; each verb's module replaces its stub in
//! [`registry`]. Internal verbs (`daemon`, `omp`, …) are hidden: runnable, absent from help and from the
//! subcommand list.
//!
//! A handler is sync or async. [`Registry::run`] parses argv and runs a sync handler before any tokio runtime
//! exists (layer 09's `guard check` runs on every tool call), and builds one only for an async handler.

pub mod access;
mod api;
mod artifact;
mod ask;
mod backup;
mod block;
mod config;
pub mod credential;
mod cron;
mod doctor;
pub mod enroll;
pub mod github;
pub(crate) mod guard;
mod host_exec;
mod jobs;
pub mod lavish;
mod lens;
mod lifecycle;
mod mcp_auth;
mod memory;
mod merge;
mod node;
pub(crate) mod omp;
mod plugin;
mod project;
mod prompt;
mod question;
mod restore_sync;
mod review;
mod role;
mod rule;
mod schedule;
pub mod secret;
mod subject;
mod supervisor;
pub mod tools;
mod tree;
mod upgrade;
mod verbs;
mod vigie;

use std::io::Write;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

use overlord_core::cli::argv::{ArgValue, Opt, Opts, ParsedArgs};
use overlord_core::cli::{
    Command, Entry, Group, Leaf, Resolved, help_width, leaf_usage_error, resolve, terminal_columns,
};
use overlord_core::json::dumps;
use overlord_core::state::{LogSink, StateDir, log_sink, set_log_sink};
use overlord_core::{Clock, Env, Error, Exec, RealExec, clock_from_env};
use overlord_db::Db;
use serde_json::{Map, Value};
use tokio::runtime::Handle;

use crate::caller::{Caller, Principal};
use crate::locks::lock;
use crate::rpc::backend::Backend;

/// How a leaf runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafKind {
    /// `bareVerb` and the raw leaves: opens no db (`version`, `upgrade`, `daemon`).
    Bare,
    /// `verb`: opens the db, resolves no workspace.
    Db,
    /// `keyedVerb`: opens the db, takes `--project` and resolves the workspace key before the handler.
    Keyed,
}

/// What a handler prints.
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    /// Printed as `json::dumps` and a newline.
    Json(Value),
    /// Printed as is with a newline; nothing when empty.
    Text(String),
    /// The handler printed its own output (`omp`'s child, `daemon`); its exit code.
    Exit(i32),
    /// A raw leaf's stdout and stderr, each written as is, and its exit code (`secret get|env`: a value with no
    /// trailing newline, a refusal on stderr).
    Raw { out: String, err: String, code: i32 },
    /// A usage error the handler found (`todo add`'s `--from`): printed as a parse error of its leaf, `error:
    /// <message>` and the leaf's usage, on stderr, exit 2.
    Usage(String),
}

/// What a handler is given.
#[derive(Debug)]
pub struct Ctx {
    /// Its parsed options; a keyed verb's carry `key` as well.
    pub args: ParsedArgs,
    /// The words the verb was typed with, after `overlord`: what a verb Vigie runs is handed on as it came.
    pub argv: Vec<String>,
    pub env: Env,
    /// How the leaf runs: what the dispatcher opened for it.
    pub kind: LeafKind,
    /// The db, for `Db` and `Keyed` leaves; read it through [`Ctx::db`] or [`Ctx::take_db`].
    pub db: Option<Db>,
    /// The resolved workspace key, for `Keyed` leaves; read it through [`Ctx::key`].
    pub key: Option<String>,
    /// The clock every handler reads time from, never the system clock directly: frozen at `$OVERLORD_NOW` under
    /// test (`clock_from_env`), the system's otherwise.
    pub clock: Arc<dyn Clock>,
    /// Epoch seconds at the start of the verb, read from `clock`.
    pub now: f64,
    /// Runs the programs a verb starts (`sops`, a child `overlord`): a `RealExec` over the verb's `Env` in the
    /// binary, a `FakeExec` in tests.
    pub exec: Arc<dyn Exec>,
    /// Who overlordd runs this verb for ([`Registry::run_as`]); none for a verb run in-process from a shell.
    pub principal: Option<Principal>,
    /// What the client read for the verb on its side: stdin, the files its options name, its checkout.
    pub inputs: Inputs,
    /// The session host the verb acts through: overlordd's own, handed over with the run ([`Invocation::rpc`]); none
    /// for a verb run in a process that hosts no session.
    pub rpc: Option<Arc<dyn Backend>>,
    /// The daemon's runtime for work that must outlive the verb, not the async handler's own runtime.
    daemon_runtime: Option<Handle>,
}

/// What a client sends with a verb it asks overlordd to run, read on its own side: overlordd never reads its stdin,
/// its files or its working directory. A verb run in-process from a shell (`remote` false) reads its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inputs {
    /// The verb runs for a client: every input below is the client's, and a missing one is empty or refused.
    pub remote: bool,
    /// Stdin's bytes, whole (none: empty).
    pub stdin: Option<Vec<u8>>,
    /// A file option's contents, by the path as the option gives it.
    pub files: std::collections::BTreeMap<String, Vec<u8>>,
    /// The client's working directory, absolute.
    pub cwd: Option<String>,
    /// The `origin` remote URL of the client's checkout, when it has one.
    pub origin: Option<String>,
}

impl Inputs {
    /// The stdin and files an approval binds ([`crate::approvals::digest`]): the ones given, never this process's own.
    pub fn bytes(&self) -> crate::approvals::CallBytes<'_> {
        crate::approvals::CallBytes {
            stdin: self.stdin.as_deref(),
            files: &self.files,
        }
    }

    /// Stdin's bytes: the ones given, else none for a client's verb, else this process's own.
    pub fn stdin(&self) -> Result<Vec<u8>, Error> {
        if let Some(bytes) = &self.stdin {
            return Ok(bytes.clone());
        }
        if self.remote {
            return Ok(Vec::new());
        }
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes)?;
        Ok(bytes)
    }

    /// Stdin's text, `readFileSync(…, "utf8")`-decoded: invalid UTF-8 becomes U+FFFD.
    pub fn stdin_text(&self) -> Result<String, Error> {
        Ok(String::from_utf8_lossy(&self.stdin()?).into_owned())
    }

    /// Whether stdin is a terminal a value can be prompted on: never for a client's verb, whose client prompts.
    pub fn stdin_is_tty(&self) -> bool {
        !self.remote && rustix::termios::isatty(std::io::stdin())
    }

    /// A file option's bytes: `-` is stdin; else the client's copy of `path`, or this process reads it.
    pub fn file(&self, path: &str) -> Result<Vec<u8>, Error> {
        if path == "-" {
            return self.stdin();
        }
        if self.remote {
            return self
                .files
                .get(path)
                .cloned()
                .ok_or_else(|| Error::internal(format!("{path}: the client sent no copy of it")));
        }
        std::fs::read(path).map_err(|e| Error::internal(format!("{path}: {e}")))
    }

    /// A file option's text, `readFileSync(…, "utf8")`-decoded: invalid UTF-8 becomes U+FFFD.
    pub fn text(&self, path: &str) -> Result<String, Error> {
        Ok(String::from_utf8_lossy(&self.file(path)?).into_owned())
    }

    /// The client's working directory, else this process's.
    pub fn cwd(&self) -> Result<std::path::PathBuf, Error> {
        if self.remote {
            return self
                .cwd
                .as_ref()
                .map(Into::into)
                .ok_or_else(|| Error::refused("the client sent no working directory"));
        }
        Ok(std::env::current_dir()?)
    }

    /// A path option as the client meant it: a relative path joined to the client's working directory, so overlordd
    /// reads what the client named, not something under its own directory.
    pub fn client_path(&self, given: &str) -> Result<String, Error> {
        if Path::new(given).is_absolute() || given == "~" || given.starts_with("~/") {
            return Ok(given.to_owned());
        }
        Ok(self.cwd()?.join(given).to_string_lossy().into_owned())
    }

    /// `--repo` as the client meant it: a relative path naming a directory under the client's working directory
    /// becomes absolute; `owner/name` or a clone's name is left as given, as is every relative value from a client that
    /// sent no working directory (an MCP call): it has no directory to resolve against, so the value names a clone.
    pub fn repo_arg(&self, given: Option<&str>) -> Result<Option<String>, Error> {
        let Some(given) = given else {
            return Ok(None);
        };
        if self.remote && self.cwd.is_none() {
            return Ok(Some(given.to_owned()));
        }
        let path = self.client_path(given)?;
        Ok(Some(if Path::new(&path).is_dir() && path != given {
            path
        } else {
            given.to_owned()
        }))
    }
}

impl Ctx {
    /// Who runs this verb: overlordd's principal for it, else this process's own environment.
    pub fn caller(&self) -> Caller {
        Caller::new(self.env.clone()).with_principal(self.principal.clone())
    }

    /// The session host the verb acts through, or `Unavailable` where none was handed over: only overlordd runs the
    /// verbs that act on sessions.
    pub fn rpc(&self) -> Result<Arc<dyn Backend>, Error> {
        self.rpc.clone().ok_or_else(|| {
            Error::Unavailable(
                "no session host in this process: the verb runs on overlordd, through POST /api/verb".to_owned(),
            )
        })
    }

    /// The db the dispatcher opened for a `Db` or `Keyed` leaf.
    pub fn db(&self) -> Result<&Db, Error> {
        self.db.as_ref().ok_or_else(|| self.missing("db"))
    }

    /// The db, taken out of the context for a handler that holds it on its own (behind a lock, in a task).
    pub fn take_db(&mut self) -> Result<Db, Error> {
        self.db.take().ok_or_else(|| self.missing("db"))
    }

    /// The workspace key the dispatcher resolved for a `Keyed` leaf.
    pub fn key(&self) -> Result<&str, Error> {
        self.key.as_deref().ok_or_else(|| self.missing("key"))
    }

    /// A required option the parser has already checked.
    pub fn required(&self, name: &str) -> Result<&str, Error> {
        self.args
            .str(name)
            .ok_or_else(|| Error::internal(format!("--{name} is required")))
    }

    /// A required integer option the parser has already checked.
    pub fn required_int(&self, name: &str) -> Result<i64, Error> {
        self.args
            .int(name)
            .ok_or_else(|| Error::internal(format!("--{name} is required")))
    }

    /// The dispatcher gave this leaf no `what`: a broken invariant, not a user error.
    fn missing(&self, what: &str) -> Error {
        let kind = if self.kind == LeafKind::Keyed {
            "keyed"
        } else {
            "db"
        };
        Error::internal(format!("a {kind} verb runs without its {what}"))
    }
}

/// A 2xx HTTP status: the request did what it asked.
pub(crate) fn is_success(status: u16) -> bool {
    (200..300).contains(&status)
}

/// A handler's serializable answer, printed as JSON.
pub(crate) fn json(value: impl serde::Serialize) -> Result<Output, Error> {
    Ok(Output::Json(serde_json::to_value(value)?))
}

/// A keyed verb's parts, moved out of its `Ctx` for an async handler: the db behind the lock the gates take, the
/// workspace key and the caller.
pub(crate) struct Keyed {
    pub(crate) db: Arc<Mutex<Db>>,
    pub(crate) key: String,
    pub(crate) caller: Caller,
}

impl Keyed {
    pub(crate) fn of(ctx: &mut Ctx) -> Result<Keyed, Error> {
        let db = ctx.take_db()?;
        let key = ctx.key()?.to_owned();
        Ok(Keyed {
            db: Arc::new(Mutex::new(db)),
            key,
            caller: ctx.caller(),
        })
    }

    pub(crate) fn db(&self) -> MutexGuard<'_, Db> {
        lock(&self.db)
    }
}

pub type SyncHandler = Box<dyn Fn(Ctx) -> Result<Output, Error> + Send + Sync>;
pub type HandlerFuture = Pin<Box<dyn Future<Output = Result<Output, Error>> + Send>>;
pub type AsyncHandler = Box<dyn Fn(Ctx) -> HandlerFuture + Send + Sync>;

/// One verb's code.
pub enum Handler {
    /// The baseline's placeholder until a layer sets the leaf's code; [`registry`] refuses to build with one left.
    Stub,
    Sync(SyncHandler),
    Async(AsyncHandler),
}

impl Handler {
    pub fn sync(f: impl Fn(Ctx) -> Result<Output, Error> + Send + Sync + 'static) -> Handler {
        Handler::Sync(Box::new(f))
    }

    pub fn async_fn<F, Fut>(f: F) -> Handler
    where
        F: Fn(Ctx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Output, Error>> + Send + 'static,
    {
        Handler::Async(Box::new(move |ctx| Box::pin(f(ctx))))
    }
}

impl std::fmt::Debug for Handler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Handler::Stub => "Stub",
            Handler::Sync(_) => "Sync",
            Handler::Async(_) => "Async",
        })
    }
}

/// A leaf's payload in the tree: how it runs and its code.
#[derive(Debug)]
pub struct Verb {
    pub kind: LeafKind,
    pub handler: Handler,
}

const PROJECT_HELP: &str =
    "workspace key (/…) or name; default: $OVERLORD_KEY, the workspace this session was started in";

fn leaf(kind: LeafKind, help: &str, opts: Opts) -> Command<Verb> {
    let opts = if kind == LeafKind::Keyed {
        std::iter::once(Opt::string("project").help(PROJECT_HELP))
            .chain(opts)
            .collect()
    } else {
        opts
    };
    Command::Leaf(Leaf {
        help: help.to_owned(),
        opts,
        data: Verb {
            kind,
            handler: Handler::Stub,
        },
    })
}

/// `bareVerb`: no db.
pub(crate) fn bare_verb(help: &str, opts: Opts) -> Command<Verb> {
    leaf(LeafKind::Bare, help, opts)
}

/// `verb`: opens the db.
pub(crate) fn db_verb(help: &str, opts: Opts) -> Command<Verb> {
    leaf(LeafKind::Db, help, opts)
}

/// `keyedVerb`: opens the db, prepends `--project`, resolves the workspace.
pub(crate) fn keyed_verb(help: &str, opts: Opts) -> Command<Verb> {
    leaf(LeafKind::Keyed, help, opts)
}

pub(crate) fn group_of(
    help: impl Into<String>,
    commands: Vec<(&str, Command<Verb>)>,
) -> Group<Verb> {
    Group {
        help: help.into(),
        commands: commands
            .into_iter()
            .map(|(name, command)| Entry {
                name: name.to_owned(),
                hidden: false,
                command,
            })
            .collect(),
        quiet_argv: false,
    }
}

pub(crate) fn group(
    help: impl Into<String>,
    commands: Vec<(&str, Command<Verb>)>,
) -> Command<Verb> {
    Command::Group(group_of(help, commands))
}

/// A group whose usage errors never repeat their argv (`secret`: a value typed into argv stays out of logs).
pub(crate) fn quiet_group(
    help: impl Into<String>,
    commands: Vec<(&str, Command<Verb>)>,
) -> Command<Verb> {
    Command::Group(Group {
        quiet_argv: true,
        ..group_of(help, commands)
    })
}

/// The `overlord` command tree and each verb's code.
#[derive(Debug)]
pub struct Registry {
    root: Group<Verb>,
}

fn words(path: &str) -> Vec<&str> {
    path.split_whitespace().collect()
}

fn unknown(path: &str) -> Error {
    Error::internal(format!("no verb `{path}` in the registry"))
}

fn find_leaf_mut<'a>(group: &'a mut Group<Verb>, path: &[&str]) -> Option<&'a mut Leaf<Verb>> {
    let (head, rest) = path.split_first()?;
    match &mut group.find_mut(head)?.command {
        Command::Leaf(leaf) if rest.is_empty() => Some(leaf),
        Command::Group(inner) => find_leaf_mut(inner, rest),
        Command::Leaf(_) => None,
    }
}

fn find<'a>(group: &'a Group<Verb>, path: &[&str]) -> Option<&'a Command<Verb>> {
    let (head, rest) = path.split_first()?;
    let command = &group.find(head)?.command;
    match command {
        _ if rest.is_empty() => Some(command),
        Command::Group(inner) => find(inner, rest),
        Command::Leaf(_) => None,
    }
}

#[cfg(test)]
fn collect_paths(group: &Group<Verb>, prefix: &[String], out: &mut Vec<Vec<String>>) {
    for entry in group.visible() {
        let mut path = prefix.to_vec();
        path.push(entry.name.clone());
        out.push(path.clone());
        if let Command::Group(inner) = &entry.command {
            collect_paths(inner, &path, out);
        }
    }
}

impl Registry {
    /// The verb tree, every handler a stub.
    pub fn baseline(env: &Env) -> Registry {
        Registry {
            root: tree::baseline(env),
        }
    }

    /// Replace the handler of the leaf at `path` (`"subject add"`); an unknown path is a wiring bug.
    pub fn set(&mut self, path: &str, handler: Handler) -> Result<(), Error> {
        let leaf = find_leaf_mut(&mut self.root, &words(path)).ok_or_else(|| unknown(path))?;
        leaf.data.handler = handler;
        Ok(())
    }

    /// Add a Rust-only verb at `path`, hidden from help and from the invalid-choice list; its parent groups must
    /// exist (a hidden group is added with its first leaf when missing).
    pub fn add_hidden(
        &mut self,
        path: &str,
        kind: LeafKind,
        help: &str,
        opts: Opts,
        handler: Handler,
    ) -> Result<(), Error> {
        let names = words(path);
        let Some((name, parents)) = names.split_last() else {
            return Err(unknown(path));
        };
        let mut group = &mut self.root;
        for parent in parents {
            if group.find(parent).is_none() {
                group.commands.push(Entry {
                    name: (*parent).to_owned(),
                    hidden: true,
                    command: Command::Group(Group {
                        help: String::new(),
                        commands: Vec::new(),
                        quiet_argv: false,
                    }),
                });
            }
            group = match group.find_mut(parent).map(|entry| &mut entry.command) {
                Some(Command::Group(inner)) => inner,
                _ => {
                    return Err(Error::internal(format!(
                        "`{parent}` is a leaf, not a group, in `{path}`"
                    )));
                }
            };
        }
        if group.find(name).is_some() {
            return Err(Error::internal(format!(
                "`{path}` is already in the registry"
            )));
        }
        let mut command = leaf(kind, help, opts);
        if let Command::Leaf(leaf) = &mut command {
            leaf.data.handler = handler;
        }
        group.commands.push(Entry {
            name: (*name).to_owned(),
            hidden: true,
            command,
        });
        Ok(())
    }

    /// Every visible group and leaf, `["overlord"]` first, in the tree's order.
    #[cfg(test)]
    pub fn paths(&self) -> Vec<Vec<String>> {
        let root = vec!["overlord".to_owned()];
        let mut out = vec![root.clone()];
        collect_paths(&self.root, &root, &mut out);
        out
    }

    /// The leaf at `path` (`"lens set"`), hidden ones included; none for a group or an unknown path.
    pub fn leaf(&self, path: &str) -> Option<&Leaf<Verb>> {
        match find(&self.root, &words(path))? {
            Command::Leaf(leaf) => Some(leaf),
            Command::Group(_) => None,
        }
    }

    pub fn root(&self) -> &Group<Verb> {
        &self.root
    }

    /// `overlord <argv>`: help on `out` (0), a usage error on `err` (2), else the leaf's result; its exit code. Verbs
    /// run programs through a [`RealExec`] over `env`.
    pub fn run(&self, argv: &[String], env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
        self.run_with(argv, env, Arc::new(RealExec::new(env.clone())), out, err)
    }

    /// [`Registry::run`] with the verbs' programs run through `exec` (a `FakeExec` in tests).
    pub fn run_with(
        &self,
        argv: &[String],
        env: &Env,
        exec: Arc<dyn Exec>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> i32 {
        self.run_as(argv, env, exec, Invocation::default(), out, err)
    }

    /// [`Registry::run_with`] for `invocation`'s principal, with its client's inputs: overlordd's one way to run a
    /// verb for a client. Before the verb's own gates, the leaf's [`Access`](access::Access) class refuses a
    /// principal it does not admit; help and usage errors are laid out at $COLUMNS, else 80 columns, overlordd having
    /// no terminal of the client's.
    pub fn run_as(
        &self,
        argv: &[String],
        env: &Env,
        exec: Arc<dyn Exec>,
        invocation: Invocation,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> i32 {
        let columns = if invocation.principal.is_some() {
            None
        } else {
            terminal_columns()
        };
        let width = help_width(env, columns);
        match resolve(&self.root, "overlord", argv, width) {
            Resolved::Help(text) => write_out(out, &text, 0),
            Resolved::Usage(text) => write_out(err, &text, 2),
            Resolved::Run { path, leaf, args } => {
                let call = LeafCall {
                    path: &path,
                    typed: argv,
                    env,
                    exec,
                    invocation,
                };
                run_leaf(&self.root, leaf, args, call, width, out, err)
            }
        }
    }
}

/// Who a verb runs for and what its client read: the default is a shell's own run, in-process.
#[derive(Debug, Clone, Default)]
pub struct Invocation {
    /// The principal overlordd proved for the client; none in-process.
    pub principal: Option<Principal>,
    pub inputs: Inputs,
    /// overlordd's session host, for the verbs that act on sessions; none in-process.
    pub rpc: Option<Arc<dyn Backend>>,
    /// Filled by overlordd's verb runner before it starts a separate thread for the verb.
    pub daemon_runtime: Option<Handle>,
    /// Whose hand sent it: a verb that acts for the user runs at once only for the user's panel
    /// ([`crate::approvals`]).
    pub hand: crate::approvals::Hand,
}

/// Write `text` and answer `code`; a closed pipe answers 1: the output was not delivered.
fn write_out(to: &mut dyn Write, text: &str, code: i32) -> i32 {
    match to.write_all(text.as_bytes()).and_then(|()| to.flush()) {
        Ok(()) => code,
        Err(_) => 1,
    }
}

/// The verb path as messages name it: without the leading `overlord`.
fn shown(path: &[String]) -> String {
    path.iter().skip(1).cloned().collect::<Vec<_>>().join(" ")
}

/// Sends this thread's log lines back to stderr when dropped.
struct Unsink;

impl Drop for Unsink {
    fn drop(&mut self) {
        set_log_sink(None);
    }
}

/// A resolved leaf's run: its path (`overlord` first), the words typed, and who runs it with what.
struct LeafCall<'a> {
    path: &'a [String],
    typed: &'a [String],
    env: &'a Env,
    exec: Arc<dyn Exec>,
    invocation: Invocation,
}

fn verb_runtime(sink: Option<LogSink>) -> tokio::runtime::Builder {
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder
        .enable_all()
        .on_thread_start(move || set_log_sink(sink.clone()));
    builder
}

fn run_leaf(
    root: &Group<Verb>,
    leaf: &Leaf<Verb>,
    args: ParsedArgs,
    call: LeafCall<'_>,
    width: usize,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let verb = &leaf.data;
    let path = call.path;
    // A client's verb: what it logs is the client's stderr, from this thread and every one of its runtime's.
    let sink = call.invocation.principal.is_some().then(LogSink::default);
    set_log_sink(sink.clone());
    // Cleared however the verb ends, a panic included: overlordd's blocking threads are reused.
    let unsink = Unsink;
    let in_runtime = |run: HandlerFuture| {
        let runtime = verb_runtime(sink.clone()).build()?;
        runtime.block_on(run)
    };
    let result = prepare(call, verb.kind, args).and_then(|ctx| {
        let shown = shown(path);
        match &verb.handler {
            Handler::Stub => Err(Error::internal(format!("`{shown}` has no code"))),
            Handler::Sync(f) => f(ctx),
            Handler::Async(f) => in_runtime(f(ctx)),
        }
    });
    drop(unsink);
    if let Some(sink) = sink {
        let logged = std::mem::take(&mut *lock(&sink));
        if write_out(err, &logged, 0) != 0 {
            return 1;
        }
    }
    match result {
        Ok(Output::Usage(message)) => {
            let (prog, names) = path
                .split_first()
                .map_or(("overlord", &[][..]), |(p, n)| (p.as_str(), n));
            write_out(
                err,
                &leaf_usage_error(root, prog, names, &message, width),
                2,
            )
        }
        Ok(output) => emit(output, out, err),
        Err(e) if e.is_refusal() => refused(&e, out),
        Err(e) => write_out(
            err,
            &format!("overlord: {}: {}\n", shown(path), e.message()),
            1,
        ),
    }
}

/// `runVerb`'s first half: the db for `Db` and `Keyed` leaves, the workspace key for `Keyed` ones (`--project`, else
/// the principal's own workspace, else the session's); then, for a principal, the leaf's access class.
fn prepare(call: LeafCall<'_>, kind: LeafKind, mut args: ParsedArgs) -> Result<Ctx, Error> {
    let LeafCall {
        path,
        typed,
        env,
        exec,
        invocation,
    } = call;
    let clock = clock_from_env(env)?;
    let db = match kind {
        LeafKind::Bare => None,
        LeafKind::Db | LeafKind::Keyed => Some(open_db(env)?),
    };
    let key = match (&db, kind) {
        (Some(db), LeafKind::Keyed) => Some(workspace_key(
            db,
            &mut args,
            invocation.principal.as_ref(),
            env,
        )?),
        _ => None,
    };
    if let Some(principal) = &invocation.principal {
        let shown = shown(path);
        check_access(&shown, principal, db.as_ref(), key.as_deref(), env)?;
        let setting = matches!(shown.as_str(), "config set" | "config unset")
            .then(|| args.str("id"))
            .flatten();
        let call = crate::approvals::Call {
            path: &shown,
            setting,
            typed,
            inputs: invocation.inputs.bytes(),
            principal,
            hand: invocation.hand,
            key: key.as_deref(),
            now: clock.now(),
        };
        gate_approval(&call, db.as_ref(), env)?;
    }
    let shown = shown(path);
    if crate::vigie::verbs::takes_todo_id(&shown)
        && let Some(id) = args.str("id").filter(|id| id.starts_with("todo:"))
    {
        let id = crate::vigie::verbs::bare_todo(id).to_owned();
        args.insert("id", ArgValue::Str(id));
    }
    let now = clock.now();
    Ok(Ctx {
        args,
        argv: typed.to_vec(),
        env: env.clone(),
        kind,
        db,
        key,
        clock,
        now,
        exec,
        principal: invocation.principal,
        inputs: invocation.inputs,
        rpc: invocation.rpc,
        daemon_runtime: invocation.daemon_runtime,
    })
}

/// overlordd's db, opened for one verb.
fn open_db(env: &Env) -> Result<Db, Error> {
    let dir = StateDir::resolve(env)?;
    Db::open(&overlord_db::path_in(dir.path()), env)
}

/// A keyed leaf's workspace: `--project`, else the principal's own workspace, else the session's; recorded in `args`
/// as `key`.
fn workspace_key(
    db: &Db,
    args: &mut ParsedArgs,
    principal: Option<&Principal>,
    env: &Env,
) -> Result<String, Error> {
    let own = match principal {
        Some(Principal::Session { workspace, .. }) => Some(workspace.as_str()),
        _ => None,
    };
    let project = args.str("project").filter(|p| !p.is_empty()).or(own);
    let key = crate::resolve::workspace_of(db, project, env)?;
    args.insert("key", ArgValue::Str(key.clone()));
    Ok(key)
}

/// The leaf's access class admits `principal`; a `Main` class reads the db, opened here for a leaf that opens none.
fn check_access(
    shown: &str,
    principal: &Principal,
    db: Option<&Db>,
    key: Option<&str>,
    env: &Env,
) -> Result<(), Error> {
    let class = access::access_of(shown).unwrap_or(access::Access::Local);
    let opened;
    let db = match db {
        Some(db) => Some(db),
        None if class == access::Access::Main => {
            opened = open_db(env)?;
            Some(&opened)
        }
        None => None,
    };
    access::check_access(shown, class, principal, db, key)
}

/// A verb that acts for the user, sent with a token rather than by the user's panel, waits for the user's yes
/// ([`crate::approvals::gate`]); the db is opened here for a leaf that opens none.
fn gate_approval(
    call: &crate::approvals::Call<'_>,
    db: Option<&Db>,
    env: &Env,
) -> Result<(), Error> {
    if call.hand != crate::approvals::Hand::Token
        || crate::approvals::needs_approval(call.path, call.setting).is_none()
    {
        return Ok(());
    }
    let opened;
    let db = if let Some(db) = db {
        db
    } else {
        opened = open_db(env)?;
        &opened
    };
    // Only the main session among sessions may run these at all: any other is refused by the verb's own gate, and a
    // card for a call that cannot run would only put a worker's words in front of the user.
    let main_or_not_a_session = match call.principal {
        Principal::Session { name, workspace } => {
            crate::caller::profile_in(db, workspace, name)?.is_some_and(|(_, main)| main)
        }
        Principal::User | Principal::System => true,
    };
    if !main_or_not_a_session {
        return Ok(());
    }
    crate::approvals::gate(db, call)
}

/// `emit`: JSON pretty-printed, text as is, nothing for an empty text; a raw leaf's own stdout and stderr as written.
fn emit(output: Output, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    match output {
        Output::Json(value) => write_out(out, &format!("{}\n", dumps(&value)), 0),
        Output::Text(text) if text.is_empty() => 0,
        Output::Text(text) => write_out(out, &format!("{text}\n"), 0),
        Output::Exit(code) => code,
        // `run_leaf` answers a usage error with its leaf's usage line first; without the leaf, the message alone.
        Output::Usage(message) => write_out(err, &format!("{message}\n"), 2),
        Output::Raw {
            out: text,
            err: said,
            code,
        } => {
            let code = write_out(err, &said, code);
            write_out(out, &text, code)
        }
    }
}

/// `refused`: `{"error": …}`, or `{"needs": …, …detail}`, and the refusal's exit code.
fn refused(e: &Error, out: &mut dyn Write) -> i32 {
    let mut body = Map::new();
    if let Error::NeedsHuman { message, detail } = e {
        body.insert("needs".to_owned(), Value::from(message.as_str()));
        body.extend(detail.iter().map(|(k, v)| (k.clone(), v.clone())));
    } else {
        body.insert("error".to_owned(), Value::from(e.message()));
    }
    write_out(
        out,
        &format!("{}\n", dumps(&Value::Object(body))),
        e.exit_code(),
    )
}

/// The gates a forwarded verb passes on Overlord's side, before anything is sent: the main-session gates of `todo` and
/// `scout`, whose refusals name the session. They take the context's db: its caller is read first.
pub(crate) fn gate_forwarded(ctx: &mut Ctx, path: &str) -> Result<(), Error> {
    vigie::gate_forwarded(ctx, path)
}

/// The registry `overlord` runs: the baseline with every ported verb's code and every Rust-only verb.
pub fn registry(env: &Env) -> Result<Registry, Error> {
    let mut registry = Registry::baseline(env);
    registry.add_hidden(
        "daemon",
        LeafKind::Bare,
        "run overlordd: the API and the daemon's loops; with --node, a node of that central instead",
        vec![
            Opt::string("node").help(
                "run as a node of the central at this URL (the one `overlord node join` enrolled this machine with): no API, no board, an uplink to the central",
            ),
            Opt::flag("vault-only").help(
                "with --node: a vault node, which runs no session and answers only the vault's unlock windows (Touch ID through the Mac's helper, or an SSH login with --vault-unlock-socket)",
            ),
            Opt::string("vault-unlock-socket").help(
                "with --vault-only: open windows only from an SSH login, whose forced command writes to this Unix socket (made 0600)",
            ),
        ],
        Handler::sync(|ctx: Ctx| {
            let vault_only = ctx.args.flag("vault-only");
            let socket = ctx.args.str("vault-unlock-socket").map(std::path::PathBuf::from);
            let mut builder = verb_runtime(log_sink());
            match (ctx.args.str("node"), vault_only) {
                (Some(central), true) => builder
                    .build()?
                    .block_on(crate::node::vault_only::main(ctx.env, central, socket)),
                (Some(central), false) if socket.is_none() => builder
                    .build()?
                    .block_on(crate::node::run::main(ctx.env, central)),
                (None, false) if socket.is_none() => crate::daemon::main(ctx.env, builder),
                _ => Err(Error::refused(
                    "--vault-only needs --node <central>, and --vault-unlock-socket needs --vault-only",
                )),
            }
            .map(|()| Output::Exit(0))
        }),
    )?;
    registry.add_hidden(
        "omp",
        LeafKind::Bare,
        "run the omp Overlord's sessions run on, contained in Overlord's directories: its terminal UI, for /login and /mcp logins",
        Vec::new(),
        Handler::sync(|ctx: Ctx| crate::cli::omp::run(&ctx)),
    )?;
    verbs::register(&mut registry)?;
    artifact::register(&mut registry)?;
    api::register(&mut registry)?;
    secret::register(&mut registry)?;
    subject::register(&mut registry)?;
    block::register(&mut registry)?;
    jobs::register(&mut registry)?;
    cron::register(&mut registry)?;
    lens::register(&mut registry)?;
    question::register(&mut registry)?;
    schedule::register(&mut registry)?;
    memory::register(&mut registry)?;
    backup::register(&mut registry)?;
    config::register(&mut registry)?;
    doctor::register(&mut registry)?;
    enroll::register(&mut registry)?;
    node::register(&mut registry)?;
    host_exec::register(&mut registry)?;
    credential::register(&mut registry)?;
    guard::register(&mut registry)?;
    ask::register(&mut registry)?;
    merge::register(&mut registry)?;
    review::register(&mut registry)?;
    restore_sync::register(&mut registry)?;
    upgrade::register(&mut registry)?;
    plugin::register(&mut registry)?;
    prompt::register(&mut registry)?;
    rule::register(&mut registry)?;
    role::register(&mut registry)?;
    project::register(&mut registry)?;
    supervisor::register(&mut registry)?;
    lifecycle::register(&mut registry)?;
    mcp_auth::register(&mut registry)?;
    vigie::register(&mut registry)?;
    let leaves = leaf_paths(registry.root(), "");
    let stubs: Vec<&str> = leaves
        .iter()
        .filter(|(_, leaf)| matches!(leaf.data.handler, Handler::Stub))
        .map(|(path, _)| path.as_str())
        .collect();
    if !stubs.is_empty() {
        return Err(Error::internal(format!(
            "verbs with no code: {}",
            stubs.join(", ")
        )));
    }
    let unclassed: Vec<&str> = leaves
        .iter()
        .map(|(path, _)| path.as_str())
        .filter(|path| access::access_of(path).is_none())
        .collect();
    if !unclassed.is_empty() {
        return Err(Error::internal(format!(
            "verbs with no access class (cli/access.rs): {}",
            unclassed.join(", ")
        )));
    }
    Ok(registry)
}

/// Every leaf under `group`, hidden ones included, by path (`subject add`).
fn leaf_paths<'a>(group: &'a Group<Verb>, prefix: &str) -> Vec<(String, &'a Leaf<Verb>)> {
    let mut out = Vec::new();
    for entry in &group.commands {
        let path = if prefix.is_empty() {
            entry.name.clone()
        } else {
            format!("{prefix} {}", entry.name)
        };
        match &entry.command {
            Command::Group(inner) => out.extend(leaf_paths(inner, &path)),
            Command::Leaf(leaf) => out.push((path, leaf)),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::Inputs;

    #[test]
    fn a_client_s_relative_paths_are_its_own_directory_s() {
        let cwd = tempfile::tempdir().unwrap();
        std::fs::create_dir(cwd.path().join("repo")).unwrap();
        let here = cwd.path().to_string_lossy().into_owned();
        let inputs = Inputs {
            remote: true,
            cwd: Some(here.clone()),
            ..Inputs::default()
        };
        assert_eq!(
            (
                inputs.client_path("a.sops.yaml").unwrap(),
                inputs.client_path("/abs/a.yaml").unwrap(),
                inputs.client_path("~/a.yaml").unwrap(),
            ),
            (
                format!("{here}/a.sops.yaml"),
                "/abs/a.yaml".to_owned(),
                "~/a.yaml".to_owned()
            )
        );
        // A directory under the client's cwd is a path; owner/name and a clone's name stay as given.
        assert_eq!(
            (
                inputs.repo_arg(Some("repo")).unwrap(),
                inputs.repo_arg(Some("acme/app")).unwrap(),
                inputs.repo_arg(Some("overlord")).unwrap(),
                inputs.repo_arg(None).unwrap(),
            ),
            (
                Some(format!("{here}/repo")),
                Some("acme/app".to_owned()),
                Some("overlord".to_owned()),
                None
            )
        );
        let unsent = Inputs {
            remote: true,
            ..Inputs::default()
        };
        assert!(unsent.client_path("a").unwrap_err().is_refusal());
        // No working directory to resolve against: `--repo` stays as given instead of refusing the verb.
        assert_eq!(
            (
                unsent.repo_arg(Some("acme/app")).unwrap(),
                unsent.repo_arg(Some("/abs/repo")).unwrap(),
                unsent.repo_arg(None).unwrap(),
            ),
            (
                Some("acme/app".to_owned()),
                Some("/abs/repo".to_owned()),
                None
            )
        );
    }

    use std::io::Write as _;
    use std::sync::Arc;

    use overlord_core::{Env, RealExec};

    use super::{Ctx, Handler, Invocation, LeafKind, Output, Registry, emit};

    fn env() -> Env {
        Env::empty().with("PATH", "/usr/bin:/bin")
    }

    /// `argv` run in `registry`: exit code, stdout, stderr.
    fn run(registry: &Registry, argv: &[&str]) -> (i32, String, String) {
        let argv: Vec<String> = argv.iter().map(|a| (*a).to_owned()).collect();
        let env = env();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = registry.run_as(
            &argv,
            &env,
            Arc::new(RealExec::new(env.clone())),
            Invocation::default(),
            &mut out,
            &mut err,
        );
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    /// A baseline registry with one hidden bare verb, `probe`, running `handler`.
    fn probing(handler: Handler) -> Registry {
        let mut registry = Registry::baseline(&env());
        registry
            .add_hidden("probe", LeafKind::Bare, "a probe", Vec::new(), handler)
            .unwrap();
        registry
    }

    #[test]
    fn a_verb_wired_to_a_path_the_registry_lacks_is_a_wiring_error_naming_it() {
        let mut registry = Registry::baseline(&env());
        let wiring = |r: Result<(), overlord_core::Error>| r.unwrap_err().message().to_owned();
        for path in ["no such verb", "lens", "lens set extra"] {
            assert_eq!(
                wiring(registry.set(path, Handler::Stub)),
                format!("no verb `{path}` in the registry"),
                "{path}"
            );
        }
        let hidden = |registry: &mut Registry, path: &str| {
            wiring(registry.add_hidden(path, LeafKind::Bare, "h", Vec::new(), Handler::Stub))
        };
        assert_eq!(hidden(&mut registry, ""), "no verb `` in the registry");
        assert_eq!(
            hidden(&mut registry, "lens set"),
            "`lens set` is already in the registry"
        );
        assert_eq!(
            hidden(&mut registry, "lens set deeper"),
            "`set` is a leaf, not a group, in `lens set deeper`"
        );
    }

    #[test]
    fn a_hidden_verb_is_found_by_path_but_never_listed_and_a_group_is_no_leaf() {
        let mut registry = Registry::baseline(&env());
        registry
            .add_hidden(
                "probe group leaf",
                LeafKind::Bare,
                "h",
                Vec::new(),
                Handler::Stub,
            )
            .unwrap();
        assert!(registry.leaf("probe group leaf").is_some());
        assert!(registry.leaf("probe group").is_none(), "a group is no leaf");
        assert!(registry.leaf("probe nothing").is_none());
        assert!(registry.leaf("lens").is_none());
        assert!(registry.leaf("lens set").is_some());
        let listed = registry.paths();
        assert_eq!(listed[0], ["overlord"]);
        assert!(listed.iter().any(|p| p == &["overlord", "lens", "set"]));
        assert!(listed.iter().all(|p| p.get(1).is_none_or(|w| w != "probe")));
    }

    #[test]
    fn a_verb_with_no_code_says_so_and_a_handler_is_shown_by_its_kind() {
        let (code, out, err) = run(&probing(Handler::Stub), &["probe"]);
        assert_eq!(
            (code, out.as_str(), err.as_str()),
            (1, "", "overlord: probe: `probe` has no code\n")
        );
        assert_eq!(format!("{:?}", Handler::Stub), "Stub");
        assert_eq!(
            format!("{:?}", Handler::sync(|_| Ok(Output::Exit(0)))),
            "Sync"
        );
        assert_eq!(
            format!("{:?}", Handler::async_fn(|_| async { Ok(Output::Exit(0)) })),
            "Async"
        );
    }

    #[test]
    fn what_a_handler_prints_is_written_as_each_output_says() {
        let prints = |output: Output| {
            let registry = probing(Handler::sync(move |_| Ok(output.clone())));
            run(&registry, &["probe"])
        };
        assert_eq!(
            prints(Output::Text(String::new())),
            (0, String::new(), String::new())
        );
        assert_eq!(
            prints(Output::Text("hello".to_owned())),
            (0, "hello\n".to_owned(), String::new())
        );
        assert_eq!(prints(Output::Exit(7)), (7, String::new(), String::new()));
        assert_eq!(
            prints(Output::Json(serde_json::json!({"a": 1}))),
            (0, "{\n  \"a\": 1\n}\n".to_owned(), String::new())
        );
        let raw = Output::Raw {
            out: "value".to_owned(),
            err: "warning\n".to_owned(),
            code: 3,
        };
        assert_eq!(prints(raw), (3, "value".to_owned(), "warning\n".to_owned()));
        let (code, out, err) = prints(Output::Usage("pass --x".to_owned()));
        assert_eq!((code, out.as_str()), (2, ""));
        assert!(err.contains("pass --x"), "{err}");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            emit(Output::Usage("alone".to_owned()), &mut out, &mut err),
            2
        );
        assert_eq!(String::from_utf8(err).unwrap(), "alone\n");
    }

    /// A pipe nobody reads: every write fails.
    struct Closed;

    impl std::io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_closed_pipe_fails_the_verb_instead_of_crashing_it() {
        assert_eq!(
            emit(Output::Text("x".to_owned()), &mut Closed, &mut Vec::new()),
            1
        );
        assert_eq!(
            emit(
                Output::Json(serde_json::json!(1)),
                &mut Closed,
                &mut Vec::new()
            ),
            1
        );
        let mut sink = Closed;
        assert!(sink.write_all(b"x").is_err());
    }

    #[test]
    fn a_handler_asking_for_what_its_leaf_was_not_given_is_told_which() {
        let asks = |ask: fn(&mut Ctx) -> Result<(), overlord_core::Error>| {
            let registry = probing(Handler::sync(move |mut ctx| {
                ask(&mut ctx).map(|()| Output::Exit(0))
            }));
            let (code, out, err) = run(&registry, &["probe"]);
            assert_eq!(code, 1, "{out}{err}");
            format!("{out}{err}")
        };
        assert!(asks(|ctx| ctx.rpc().map(drop)).contains(
            "no session host in this process: the verb runs on overlordd, through POST /api/verb"
        ));
        assert!(asks(|ctx| ctx.db().map(drop)).contains("a db verb runs without its db"));
        assert!(asks(|ctx| ctx.take_db().map(drop)).contains("a db verb runs without its db"));
        assert!(asks(|ctx| ctx.key().map(drop)).contains("a db verb runs without its key"));
        assert!(asks(|ctx| ctx.required("nope").map(drop)).contains("--nope is required"));
        assert!(asks(|ctx| ctx.required_int("nope").map(drop)).contains("--nope is required"));
    }

    #[test]
    fn a_verbs_inputs_are_the_clients_when_it_runs_for_one_and_this_process_s_otherwise() {
        let given = Inputs {
            stdin: Some(b"typed".to_vec()),
            ..Inputs::default()
        };
        assert_eq!(given.stdin().unwrap(), b"typed");
        assert_eq!(given.file("-").unwrap(), b"typed");
        assert_eq!(given.stdin_text().unwrap(), "typed");
        let remote = Inputs {
            remote: true,
            files: std::collections::BTreeMap::from([("a.txt".to_owned(), vec![0x68, 0xff])]),
            ..Inputs::default()
        };
        assert_eq!(remote.stdin().unwrap(), b"");
        assert!(!remote.stdin_is_tty());
        assert_eq!(remote.file("a.txt").unwrap(), [0x68, 0xff]);
        assert_eq!(remote.text("a.txt").unwrap(), "h\u{fffd}");
        assert_eq!(
            remote.file("b.txt").unwrap_err().message(),
            "b.txt: the client sent no copy of it"
        );
        assert_eq!(
            remote.cwd().unwrap_err().message(),
            "the client sent no working directory"
        );
        let here = Inputs::default();
        assert_eq!(here.cwd().unwrap(), std::env::current_dir().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f.txt");
        std::fs::write(&file, "on disk").unwrap();
        assert_eq!(here.text(&file.to_string_lossy()).unwrap(), "on disk");
        let missing = dir.path().join("none.txt").to_string_lossy().into_owned();
        let e = here.file(&missing).unwrap_err();
        assert!(
            e.message().starts_with(&format!("{missing}: ")),
            "{}",
            e.message()
        );
    }
}
