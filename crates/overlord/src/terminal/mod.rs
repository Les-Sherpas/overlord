//! The user's own shells in the web panel: one PTY per terminal tab of the dock, its login shell started in the
//! directory of what the tab was opened from (a ticket's worktree, a session's working directory, the workspace's
//! home for the main session), read and written by one WebSocket at a time (`api::routes::terminals`). A terminal is
//! not a session: no agent reads it or types into it, and only the user's web session opens, attaches or closes one.
//!
//! A shell ends when its tab closes it ([`Terminals::close`]), when it exits, when no socket held it for
//! [`DETACHED_GRACE`] (the tab's browser went away), or when overlordd stops ([`Terminals::close_all`]); each end
//! hangs the shell up (SIGHUP to its process group, as a terminal window closing does), kills it after
//! [`HANGUP_GRACE`], reaps it and drops it from the registry. A socket that drops keeps the shell: the tab attaches
//! again and gets the last [`SCROLLBACK_MAX`] bytes of output first.

pub mod orphans;
pub mod pty;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use overlord_core::clock::Clock;
use overlord_core::{Env, Error};
use overlord_db::Db;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::{Notify, broadcast, watch};

use crate::audit::{AuditEntry, audit};
use crate::locks::lock;
use crate::omp;

/// The output a socket that attaches gets first: what the shell printed last, so a reload or a reconnect shows the screen.
pub const SCROLLBACK_MAX: usize = 256 * 1024;
/// How long a shell outlives its last socket: a reload, a network change or a laptop's short sleep attaches again.
pub const DETACHED_GRACE: Duration = Duration::from_secs(120);
/// How long a hung-up shell has to exit before it is killed.
pub const HANGUP_GRACE: Duration = Duration::from_secs(2);
/// The most shells open at once: a runaway tab opener stops here, not at the host's process limit.
pub const MAX_OPEN: usize = 16;
/// The most columns or rows a window has, at open and at every resize.
pub const MAX_CELLS: u16 = 1000;

/// Refuses a window outside 1 to [`MAX_CELLS`] cells either way.
pub fn check_window(cols: u16, rows: u16) -> Result<(), Error> {
    if (1..=MAX_CELLS).contains(&cols) && (1..=MAX_CELLS).contains(&rows) {
        return Ok(());
    }
    Err(Error::refused(format!(
        "cols and rows are 1 to {MAX_CELLS} cells, not {cols}x{rows}"
    )))
}
/// Output chunks a socket may lag behind before it is dropped (it attaches again and replays the scrollback).
const LAG_CHUNKS: usize = 1024;

/// What a shell is started as: the program, its arguments, its directory, its whole environment and its window.
#[derive(Clone, PartialEq, Eq)]
pub struct ShellSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
}

impl std::fmt::Debug for ShellSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellSpec")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("cwd", &self.cwd)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .finish_non_exhaustive()
    }
}

/// Where a terminal opens and what it says about it: the tab's title and the context variables its shell gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub cwd: String,
    pub title: String,
    pub workspace: String,
    pub session: Option<String>,
    pub ticket: Option<String>,
    pub branch: Option<String>,
}

/// The variables a login shell is given from overlordd's environment; anything else (tokens, the daemon's own
/// settings) stays out, and the shell's profile builds the rest.
const PASSED: &[&str] = &[
    "HOME", "USER", "LOGNAME", "PATH", "SHELL", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR", "TZ",
];

/// The user's login shell: `$SHELL`, else `/bin/sh`.
fn login_shell(env: &Env) -> String {
    env.get("SHELL")
        .filter(|s| !s.is_empty())
        .map_or_else(|| "/bin/sh".to_owned(), str::to_owned)
}

/// What a terminal runs first in its login shell, the shell staying open after it: a closed list, each argv built here,
/// never text a client wrote. omp owns the flows; the terminal only starts them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OmpCommand {
    /// `omp login [provider]`: omp's own login, its provider picker when none is named.
    Login { provider: Option<ProviderId> },
    /// `omp`: an interactive omp, where the user types `/logout` (omp has no logout command line).
    Interactive,
    /// `omp -r <session file>`: the session's conversation, resumed in omp's own terminal UI.
    Resume { session_file: String },
}

/// An OAuth provider's id as omp names one (`anthropic`, `openai-codex`): lowercase letters, digits, `.`, `_`, `-`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderId(String);

impl ProviderId {
    /// Refuses anything but 1 to 64 of `[a-z0-9._-]`, starting with a letter or digit.
    pub fn parse(text: &str) -> Result<ProviderId, Error> {
        let fits = (1..=64).contains(&text.len())
            && text.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && text.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
            });
        if fits {
            Ok(ProviderId(text.to_owned()))
        } else {
            Err(Error::refused(format!(
                "provider {text:?} is not an omp provider id: 1 to 64 of a-z, 0-9, '.', '_', '-'"
            )))
        }
    }
}

impl OmpCommand {
    fn append_args(self, argv: &mut Vec<String>) {
        match self {
            OmpCommand::Login { provider } => {
                argv.push("login".to_owned());
                if let Some(ProviderId(id)) = provider {
                    argv.push(id);
                }
            }
            OmpCommand::Interactive => {}
            OmpCommand::Resume { session_file } => {
                argv.push("-r".to_owned());
                argv.push(session_file);
            }
        }
    }

    /// The tab's title for it at `place`.
    pub fn title(&self, place: &Place) -> String {
        match self {
            OmpCommand::Login { .. } => format!("{} · omp login", place.title),
            OmpCommand::Interactive => format!("{} · omp", place.title),
            OmpCommand::Resume { .. } => format!("{} · omp resume", place.title),
        }
    }
}

impl ShellSpec {
    /// Run OMP in the daemon's contained provider environment, without Overlord's control credentials.
    /// Then open the ordinary login shell without the OMP-only environment.
    pub(crate) fn with_omp(mut self, env: &Env, command: OmpCommand) -> Result<Self, Error> {
        let launch = omp::ensure(env, &omp::overlord_exe(env), false)
            .map_err(|e| Error::refused(format!("the terminal's omp setup failed: {e}")))?;
        let [program, config, overlay]: [String; 3] = launch
            .argv
            .try_into()
            .map_err(|_| Error::internal("expected omp and its config overlay"))?;
        let program = terminal_omp_program(env, &self.cwd, &program)
            .ok_or_else(|| Error::refused(omp::omp_not_found(&program)))?;

        // `self.env` comes from shell_spec: its fixed, non-secret names are all the eventual shell gets before
        // reading its own login profile. The OMP command and provider credentials travel separately, as argv and env.
        let mut script = String::from("\"$@\"\nexec /usr/bin/env -i");
        for (name, _) in &self.env {
            script.push_str(" \"");
            script.push_str(name);
            script.push_str("=$");
            script.push_str(name);
            script.push('"');
        }
        script.push_str(" \"$SHELL\" -l");
        "/bin/sh".clone_into(&mut self.program);
        self.args = vec!["-c".to_owned(), script, "overlord-terminal".to_owned()];
        let mut child_env: BTreeMap<String, String> = env
            .vars()
            .filter(|(name, _)| !name.starts_with("OVERLORD_") && !name.starts_with("NTFY_"))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        child_env.extend(std::mem::take(&mut self.env));
        child_env.extend(launch.env);
        for name in launch.unset {
            child_env.remove(&name);
        }

        let inherited_overlays = env.get("PI_CONFIG_FILES");
        let login = matches!(command, OmpCommand::Login { .. });
        if login {
            // `omp login` is a subcommand and does not accept the interactive launcher's `--config` option.
            // PI_CONFIG_FILES loads the same overlays in order, followed by Overlord's.
            let files = std::env::join_paths(
                std::env::split_paths(inherited_overlays.unwrap_or_default())
                    .filter(|file| !file.as_os_str().is_empty())
                    .chain(std::iter::once(PathBuf::from(&overlay))),
            )
            .map_err(|e| {
                Error::refused(format!("the terminal's omp config overlay {overlay}: {e}"))
            })?;
            child_env.insert(
                "PI_CONFIG_FILES".to_owned(),
                files.to_string_lossy().into_owned(),
            );
        }
        self.env = child_env.into_iter().collect();
        self.args.push(program);
        if !login {
            self.args.extend([config, overlay]);
        }
        command.append_args(&mut self.args);
        Ok(self)
    }
}

/// Resolve against overlordd's PATH, not the login shell's potentially different `omp`.
fn terminal_omp_program(env: &Env, cwd: &Path, program: &str) -> Option<String> {
    let cwd = std::path::absolute(cwd).ok()?;
    let executable = |path: PathBuf| crate::doctor::host::find_program(env, path.to_str()?);
    let path = if program.contains('/') {
        executable(cwd.join(program))
    } else {
        std::env::split_paths(env.get("PATH").unwrap_or("/usr/bin:/bin"))
            .find_map(|dir| executable(cwd.join(dir).join(program)))
    }?;
    Some(path.into_os_string().to_string_lossy().into_owned())
}

/// The shell a terminal at `place` runs: the user's login shell (`-l`) in `place.cwd`, with the [`PASSED`] variables,
/// an xterm's `TERM`, and `OVERLORD_WORKSPACE`, `OVERLORD_SESSION`, `OVERLORD_TICKET` and `OVERLORD_BRANCH` for what
/// it was opened from.
pub fn shell_spec(env: &Env, place: &Place, cols: u16, rows: u16) -> ShellSpec {
    let program = login_shell(env);
    let mut vars: Vec<(String, String)> = PASSED
        .iter()
        .filter_map(|name| env.get(name).map(|v| ((*name).to_owned(), v.to_owned())))
        .filter(|(name, _)| name != "SHELL")
        .collect();
    vars.push(("SHELL".to_owned(), program.clone()));
    vars.push(("TERM".to_owned(), "xterm-256color".to_owned()));
    vars.push(("COLORTERM".to_owned(), "truecolor".to_owned()));
    vars.push(("TERM_PROGRAM".to_owned(), "overlord".to_owned()));
    vars.push(("OVERLORD_WORKSPACE".to_owned(), place.workspace.clone()));
    for (name, value) in [
        ("OVERLORD_SESSION", &place.session),
        ("OVERLORD_TICKET", &place.ticket),
        ("OVERLORD_BRANCH", &place.branch),
    ] {
        if let Some(value) = value {
            vars.push((name.to_owned(), value.clone()));
        }
    }
    ShellSpec {
        program,
        args: vec!["-l".to_owned()],
        cwd: PathBuf::from(&place.cwd),
        env: vars,
        cols,
        rows,
    }
}

/// The shell's input: its bytes, and its window's size.
pub trait PtyInput: AsyncWrite + Send + Unpin {
    fn resize(&self, cols: u16, rows: u16) -> std::io::Result<()>;
}

/// The shell's process.
pub trait PtyChild: Send {
    /// The shell's pid, while it has one.
    fn pid(&self) -> Option<u32>;
    /// SIGHUP to the shell's process group, as a terminal window closing sends it.
    fn hangup(&mut self);
    fn kill(&mut self);
    /// Resolves once the shell exited, reaped.
    fn wait(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// A started shell: what it prints, what it reads, and the process.
pub struct Spawned {
    pub output: Box<dyn AsyncRead + Send + Unpin>,
    pub input: Box<dyn PtyInput>,
    pub child: Box<dyn PtyChild>,
}

impl std::fmt::Debug for Spawned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spawned").finish_non_exhaustive()
    }
}

/// Starts a shell on a PTY: [`pty::RealPty`] in overlordd, a scripted one in the tests.
pub trait Spawn: Send + Sync + std::fmt::Debug {
    fn spawn(&self, spec: &ShellSpec) -> Result<Spawned, Error>;
}

/// Why a terminal ended: what the tab is told, and what the audit row says when the user's close did not end it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The tab closed it (`DELETE`, audited by the route).
    Closed,
    Exited,
    Detached,
    Stopped,
}

impl End {
    /// The words the socket's close frame and the audit row carry.
    pub fn reason(self) -> &'static str {
        match self {
            End::Closed => "closed",
            End::Exited => "the shell exited",
            End::Detached => "no tab held it for two minutes",
            End::Stopped => "overlord stopped",
        }
    }
}

/// The socket close codes the web app reads (`@overlord/core/terminal/socket`): the shell ended, another socket took
/// the terminal, or this one fell behind its output (attach again).
pub const CLOSE_ENDED: u16 = 4000;
pub const CLOSE_TAKEN: u16 = 4001;
pub const CLOSE_BEHIND: u16 = 4002;
/// The close's words when another socket took the terminal.
const TAKEN: &str = "another tab opened this terminal";

/// The last output, at most [`SCROLLBACK_MAX`] bytes, and the live feed; one lock, so an attach misses nothing and
/// repeats nothing.
struct Screen {
    scrollback: VecDeque<u8>,
    feed: broadcast::Sender<Bytes>,
}

/// Which socket holds the terminal: each attach takes a new generation; `held` is false once that socket dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Holder {
    generation: u64,
    held: bool,
}

/// One open shell.
pub struct Terminal {
    pub id: String,
    pub title: String,
    pub cwd: String,
    input: tokio::sync::Mutex<Box<dyn PtyInput>>,
    screen: Mutex<Screen>,
    holder: watch::Sender<Holder>,
    asked: Mutex<Option<End>>,
    close_asked: Notify,
    ended: watch::Sender<Option<End>>,
}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

/// What a socket that attached starts from: its generation, the scrollback to send first and the live feed after it.
#[derive(Debug)]
pub struct Attached {
    pub generation: u64,
    pub backlog: Bytes,
    pub feed: broadcast::Receiver<Bytes>,
}

impl Terminal {
    fn emit(&self, chunk: &[u8]) {
        let mut screen = lock(&self.screen);
        screen.scrollback.extend(chunk);
        let over = screen.scrollback.len().saturating_sub(SCROLLBACK_MAX);
        screen.scrollback.drain(..over);
        // No receiver (no socket holds it) is not a failure: the scrollback keeps it.
        let _ = screen.feed.send(Bytes::copy_from_slice(chunk));
    }

    /// A new socket holds the terminal: the one before it is told it was taken ([`Terminal::taken`]).
    pub fn attach(&self) -> Attached {
        let mut generation = 0;
        self.holder.send_modify(|h| {
            h.generation += 1;
            h.held = true;
            generation = h.generation;
        });
        let screen = lock(&self.screen);
        let (front, back) = screen.scrollback.as_slices();
        Attached {
            generation,
            backlog: Bytes::from([front, back].concat()),
            feed: screen.feed.subscribe(),
        }
    }

    /// Resolves once a later socket took the terminal from `generation`'s.
    pub async fn taken(&self, generation: u64) {
        let mut holder = self.holder.subscribe();
        let _ = holder.wait_for(|h| h.generation != generation).await;
    }

    /// Resolves with why the terminal ended, once it did.
    pub async fn ended(&self) -> End {
        let mut ended = self.ended.subscribe();
        match ended.wait_for(Option::is_some).await {
            Ok(end) => end.unwrap_or(End::Stopped),
            // The sender lives in `self`: it cannot drop while this borrows it.
            Err(_) => End::Stopped,
        }
    }

    /// `generation`'s socket dropped; true when it still held the terminal, which now waits [`DETACHED_GRACE`].
    fn detach(&self, generation: u64) -> bool {
        self.holder.send_if_modified(|h| {
            let mine = h.generation == generation && h.held;
            if mine {
                h.held = false;
            }
            mine
        })
    }

    pub async fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        let mut input = self.input.lock().await;
        input.write_all(bytes).await?;
        input.flush().await
    }

    pub async fn resize(&self, cols: u16, rows: u16) -> Result<(), Error> {
        check_window(cols, rows)?;
        self.input
            .lock()
            .await
            .resize(cols, rows)
            .map_err(|e| Error::refused(format!("the window size was not set: {e}")))
    }

    /// Ends the shell for `end`; a second ask keeps the first reason.
    fn ask_end(&self, end: End) {
        let mut asked = lock(&self.asked);
        if asked.is_none() {
            *asked = Some(end);
        }
        self.close_asked.notify_one();
    }

    fn asked_end(&self) -> End {
        lock(&self.asked).unwrap_or(End::Closed)
    }
}

/// Every open terminal of this overlordd.
pub struct Terminals {
    spawner: Arc<dyn Spawn>,
    db: Arc<Mutex<Db>>,
    clock: Arc<dyn Clock>,
    ledger: orphans::Ledger,
    open: Mutex<HashMap<String, Arc<Terminal>>>,
}

impl std::fmt::Debug for Terminals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminals")
            .field("spawner", &self.spawner)
            .field("open", &self.ids())
            .finish_non_exhaustive()
    }
}

impl Terminals {
    pub fn new(
        spawner: Arc<dyn Spawn>,
        db: Arc<Mutex<Db>>,
        clock: Arc<dyn Clock>,
        ledger: orphans::Ledger,
    ) -> Terminals {
        Terminals {
            spawner,
            db,
            clock,
            ledger,
            open: Mutex::new(HashMap::new()),
        }
    }

    fn table(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Terminal>>> {
        lock(&self.open)
    }

    /// The open terminals' ids, sorted.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.table().keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn get(&self, id: &str) -> Option<Arc<Terminal>> {
        self.table().get(id).cloned()
    }

    /// Ends the shells a previous overlordd left running (it was killed or crashed); call once at start, before any open.
    pub fn reap_orphans(&self) -> Vec<orphans::Reaped> {
        self.ledger.reap()
    }

    /// Starts `spec`'s shell as a new terminal titled `title`; refused past [`MAX_OPEN`] or when it cannot start.
    pub fn open(self: &Arc<Self>, title: &str, spec: &ShellSpec) -> Result<Arc<Terminal>, Error> {
        // One lock from the count to the insert: concurrent opens cannot all pass the limit. The spawn is a fork and
        // exec, short enough to hold it.
        let mut table = self.table();
        if table.len() >= MAX_OPEN {
            return Err(Error::refused(format!(
                "{MAX_OPEN} terminals are open already: close one first"
            )));
        }
        let id = crate::digest::hex(&crate::digest::random_bytes(16)?);
        let Spawned {
            output,
            input,
            child,
        } = self.spawner.spawn(spec)?;
        if let Some(pid) = child.pid() {
            self.ledger.record(&id, pid);
        }
        let (feed, _) = broadcast::channel(LAG_CHUNKS);
        let terminal = Arc::new(Terminal {
            id: id.clone(),
            title: title.to_owned(),
            cwd: spec.cwd.display().to_string(),
            input: tokio::sync::Mutex::new(input),
            screen: Mutex::new(Screen {
                scrollback: VecDeque::new(),
                feed,
            }),
            holder: watch::Sender::new(Holder {
                generation: 0,
                held: false,
            }),
            asked: Mutex::new(None),
            close_asked: Notify::new(),
            ended: watch::Sender::new(None),
        });
        table.insert(id, Arc::clone(&terminal));
        drop(table);
        // Never attached is detached: a tab that never connects does not keep a shell.
        reap_if_unheld(&terminal, 0);
        tokio::spawn(Arc::clone(self).run(Arc::clone(&terminal), output, child));
        Ok(terminal)
    }

    /// Ends `id`'s shell as the tab asked; false when no such terminal is open.
    pub fn close(&self, id: &str) -> bool {
        self.get(id).is_some_and(|t| {
            t.ask_end(End::Closed);
            true
        })
    }

    /// Ends every shell (overlordd stops) and waits for them, at most [`HANGUP_GRACE`] and a second.
    pub async fn close_all(&self) {
        let all: Vec<Arc<Terminal>> = self.table().values().cloned().collect();
        for terminal in &all {
            terminal.ask_end(End::Stopped);
        }
        let ended = futures_util::future::join_all(all.iter().map(|t| t.ended()));
        if tokio::time::timeout(HANGUP_GRACE + Duration::from_secs(1), ended)
            .await
            .is_err()
        {
            tracing::info!("terminals: a shell did not end within the grace");
        }
    }

    /// The shell's life: its output into the screen until it exits or an end is asked; then hang up, kill after the
    /// grace, reap, drop it, audit an end the user's close did not cause, and tell the sockets.
    async fn run(
        self: Arc<Self>,
        terminal: Arc<Terminal>,
        mut output: Box<dyn AsyncRead + Send + Unpin>,
        mut child: Box<dyn PtyChild>,
    ) {
        let mut chunk = vec![0_u8; 16 * 1024];
        let (end, exited) = loop {
            tokio::select! {
                biased;
                () = terminal.close_asked.notified() => break (terminal.asked_end(), false),
                // Before the exit: what the shell printed last is drained before it is reaped.
                read = output.read(&mut chunk) => match read {
                    // EOF, or EIO once the shell's side of the PTY is closed.
                    Ok(0) | Err(_) => break (End::Exited, false),
                    Ok(n) => terminal.emit(chunk.get(..n).unwrap_or_default()),
                },
                () = child.wait() => break (End::Exited, true),
            }
        };
        if !exited {
            child.hangup();
            if tokio::time::timeout(HANGUP_GRACE, child.wait())
                .await
                .is_err()
            {
                child.kill();
                child.wait().await;
            }
        }
        self.table().remove(&terminal.id);
        self.ledger.forget(&terminal.id);
        if end != End::Closed {
            let entry = AuditEntry {
                subject: Some("overlord".to_owned()),
                verb: "terminal.close".to_owned(),
                target: Some(terminal.id.clone()),
                ip: None,
                outcome: "ok",
                detail: Some(end.reason().to_owned()),
            };
            audit(&lock(&self.db), &entry, self.clock.now());
        }
        terminal.ended.send_replace(Some(end));
    }
}

/// Ends `terminal` after [`DETACHED_GRACE`] unless a socket took it since `generation`'s let it go.
fn reap_if_unheld(terminal: &Arc<Terminal>, generation: u64) {
    let terminal = Arc::clone(terminal);
    tokio::spawn(async move {
        tokio::time::sleep(DETACHED_GRACE).await;
        let holder = *terminal.holder.borrow();
        if holder.generation == generation && !holder.held {
            terminal.ask_end(End::Detached);
        }
    });
}

/// What a socket sends a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inbound {
    Input(Bytes),
    Resize { cols: u16, rows: u16 },
}

/// What a terminal sends its socket: output, or the close it ends with (a code above, and its words).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outbound {
    Output(Bytes),
    Close { code: u16, reason: String },
}

/// The socket a terminal is served over: the API's WebSocket, a channel pair in the tests.
pub trait Socket: Send {
    /// The next message; `None` once the socket closed. Cancel-safe.
    fn recv(&mut self) -> impl Future<Output = Option<Inbound>> + Send;
    /// False once the socket is gone.
    fn send(&mut self, out: Outbound) -> impl Future<Output = bool> + Send;
}

/// Serves `terminal` over `socket` until either ends: the scrollback, then live output; input and resizes into the
/// shell. A later socket taking the terminal, the shell ending, or the socket falling behind closes this one with
/// its code; a socket that just drops leaves the shell to [`DETACHED_GRACE`].
pub async fn serve(terminal: &Arc<Terminal>, mut socket: impl Socket) {
    let Attached {
        generation,
        backlog,
        mut feed,
    } = terminal.attach();
    let close = |code: u16, reason: &str| Outbound::Close {
        code,
        reason: reason.to_owned(),
    };
    let mut open = backlog.is_empty() || socket.send(Outbound::Output(backlog)).await;
    while open {
        let out = tokio::select! {
            inbound = socket.recv() => {
                // A shell that stops reading blocks the write once the PTY's buffer is full: the take and the end
                // still close this socket, and dropping the write frees the input for the next one.
                let Some(inbound) = inbound else {
                    break;
                };
                let applied = async {
                    match inbound {
                        Inbound::Input(bytes) => {
                            if terminal.write(&bytes).await.is_err() {
                                tracing::info!("terminals: {}: input not written", terminal.id);
                            }
                        }
                        Inbound::Resize { cols, rows } => {
                            if let Err(e) = terminal.resize(cols, rows).await {
                                tracing::info!("terminals: {}: resize refused: {}", terminal.id, e.message());
                            }
                        }
                    }
                };
                tokio::select! {
                    () = applied => continue,
                    () = terminal.taken(generation) => close(CLOSE_TAKEN, TAKEN),
                    end = terminal.ended() => close(CLOSE_ENDED, end.reason()),
                }
            },
            chunk = feed.recv() => match chunk {
                Ok(bytes) => Outbound::Output(bytes),
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    close(CLOSE_BEHIND, "this tab fell behind the output: attach again")
                }
                // The terminal holds the sender: it cannot close while `terminal` lives.
                Err(broadcast::error::RecvError::Closed) => close(CLOSE_ENDED, End::Stopped.reason()),
            },
            () = terminal.taken(generation) => close(CLOSE_TAKEN, TAKEN),
            end = terminal.ended() => close(CLOSE_ENDED, end.reason()),
        };
        let closing = matches!(out, Outbound::Close { .. });
        open = socket.send(out).await && !closing;
    }
    // The shell ends after the grace unless a socket attaches meanwhile.
    if terminal.detach(generation) {
        reap_if_unheld(terminal, generation);
    }
}

/// A text frame from the tab: `{"type":"resize","cols":…,"rows":…}`; anything else is ignored.
pub fn inbound_text(text: &str) -> Option<Inbound> {
    #[derive(serde::Deserialize)]
    #[serde(tag = "type", rename_all = "lowercase")]
    enum Control {
        Resize { cols: u16, rows: u16 },
    }
    match serde_json::from_str::<Control>(text).ok()? {
        Control::Resize { cols, rows } if cols > 0 && rows > 0 => {
            Some(Inbound::Resize { cols, rows })
        }
        Control::Resize { .. } => None,
    }
}
