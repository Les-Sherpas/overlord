//! The user's terminals' lifecycle (`terminal`): a scripted PTY in place of a shell, a channel pair in place of the
//! WebSocket. Output reaches the socket, input and resizes reach the shell; every way a terminal ends (the tab's close,
//! the shell's exit, no tab for the grace, overlordd stopping) hangs the shell up, kills one that ignores it, reaps it,
//! drops it from the registry and tells the socket why.

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use overlord_core::{Env, FixedClock};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use tokio::sync::{mpsc, watch};

use crate::terminal::orphans::{Ledger, Processes, Reaped};
use crate::terminal::{
    CLOSE_ENDED, CLOSE_TAKEN, DETACHED_GRACE, End, HANGUP_GRACE, Inbound, MAX_OPEN, Outbound,
    Place, PtyChild, PtyInput, ShellSpec, Socket, Spawn, Spawned, Terminals, inbound_text, serve,
    shell_spec,
};

/// The shell's side of one scripted PTY: what it prints, what it was sent, the signals and resizes it got, and its exit.
pub(crate) struct FakeShell {
    pub spec: ShellSpec,
    pub prints: DuplexStream,
    pub reads: DuplexStream,
    pub signals: Arc<Mutex<Vec<&'static str>>>,
    pub resizes: Arc<Mutex<Vec<(u16, u16)>>>,
    pub exit: watch::Sender<bool>,
}

/// Starts scripted shells; `deaf` ones ignore the hangup and must be killed.
#[derive(Debug, Clone, Default)]
pub(crate) struct FakePty {
    pub deaf: bool,
    shells: Arc<Mutex<Vec<Option<FakeShell>>>>,
}

impl std::fmt::Debug for FakeShell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeShell")
            .field("spec", &self.spec)
            .finish_non_exhaustive()
    }
}

impl FakePty {
    /// The `n`th shell started, taken.
    pub fn shell(&self, n: usize) -> FakeShell {
        self.shells.lock().unwrap()[n].take().unwrap()
    }

    pub fn started(&self) -> usize {
        self.shells.lock().unwrap().len()
    }
}

struct FakeInput {
    stream: DuplexStream,
    resizes: Arc<Mutex<Vec<(u16, u16)>>>,
}

impl tokio::io::AsyncWrite for FakeInput {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

impl PtyInput for FakeInput {
    fn resize(&self, cols: u16, rows: u16) -> std::io::Result<()> {
        self.resizes.lock().unwrap().push((cols, rows));
        Ok(())
    }
}

struct FakeChild {
    pid: u32,
    deaf: bool,
    signals: Arc<Mutex<Vec<&'static str>>>,
    exit: watch::Sender<bool>,
}

impl PtyChild for FakeChild {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }
    fn hangup(&mut self) {
        self.signals.lock().unwrap().push("HUP");
        if !self.deaf {
            self.exit.send_replace(true);
        }
    }
    fn kill(&mut self) {
        self.signals.lock().unwrap().push("KILL");
        self.exit.send_replace(true);
    }
    fn wait(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let mut exit = self.exit.subscribe();
        Box::pin(async move {
            let _ = exit.wait_for(|e| *e).await;
        })
    }
}

impl Spawn for FakePty {
    fn spawn(&self, spec: &ShellSpec) -> Result<Spawned, overlord_core::Error> {
        let (prints, output) = tokio::io::duplex(1 << 20);
        let (input, reads) = tokio::io::duplex(1 << 20);
        let signals = Arc::new(Mutex::new(Vec::new()));
        let resizes = Arc::new(Mutex::new(Vec::new()));
        let exit = watch::Sender::new(false);
        self.shells.lock().unwrap().push(Some(FakeShell {
            spec: spec.clone(),
            prints,
            reads,
            signals: Arc::clone(&signals),
            resizes: Arc::clone(&resizes),
            exit: exit.clone(),
        }));
        Ok(Spawned {
            output: Box::new(output),
            input: Box::new(FakeInput {
                stream: input,
                resizes,
            }),
            child: Box::new(FakeChild {
                pid: 3999 + u32::try_from(self.started()).unwrap(),
                deaf: self.deaf,
                signals,
                exit,
            }),
        })
    }
}

/// The socket's far end: what the tab sends, and what it got.
struct Tab {
    send: Option<mpsc::UnboundedSender<Inbound>>,
    got: mpsc::UnboundedReceiver<Outbound>,
}

impl Tab {
    async fn next(&mut self) -> Outbound {
        tokio::time::timeout(std::time::Duration::from_secs(5), self.got.recv())
            .await
            .expect("the socket got nothing")
            .expect("the socket was dropped without a close")
    }

    /// Output until `want` was seen in it.
    async fn output_until(&mut self, want: &str) -> String {
        let mut seen = String::new();
        while !seen.contains(want) {
            match self.next().await {
                Outbound::Output(bytes) => seen.push_str(&String::from_utf8_lossy(&bytes)),
                other @ Outbound::Close { .. } => {
                    panic!("{other:?} before {want:?}, after {seen:?}")
                }
            }
        }
        seen
    }

    fn type_in(&self, text: &str) {
        self.send
            .as_ref()
            .unwrap()
            .send(Inbound::Input(Bytes::copy_from_slice(text.as_bytes())))
            .unwrap();
    }

    fn drop_socket(&mut self) {
        self.send = None;
    }
}

struct ChanSocket {
    inbound: mpsc::UnboundedReceiver<Inbound>,
    out: mpsc::UnboundedSender<Outbound>,
}

impl Socket for ChanSocket {
    async fn recv(&mut self) -> Option<Inbound> {
        self.inbound.recv().await
    }
    fn send(&mut self, out: Outbound) -> impl Future<Output = bool> + Send {
        std::future::ready(self.out.send(out).is_ok())
    }
}

/// The host's processes as a script: each running pid and its start time; the groups killed.
#[derive(Debug, Default, Clone)]
pub(crate) struct FakeProcesses {
    running: Arc<Mutex<std::collections::HashMap<u32, String>>>,
    killed: Arc<Mutex<Vec<u32>>>,
}

impl Processes for FakeProcesses {
    fn started(&self, pid: u32) -> Option<String> {
        self.running.lock().unwrap().get(&pid).cloned()
    }
    fn kill_group(&self, pid: u32) {
        self.killed.lock().unwrap().push(pid);
    }
}

pub(crate) fn ledger(dir: &std::path::Path, processes: &FakeProcesses) -> Ledger {
    Ledger::new(dir.to_path_buf(), Arc::new(processes.clone()))
}

struct World {
    pty: FakePty,
    terminals: Arc<Terminals>,
    db: Arc<Mutex<overlord_db::Db>>,
}

fn world(deaf: bool) -> World {
    let pty = FakePty {
        deaf,
        ..FakePty::default()
    };
    let db = Arc::new(Mutex::new(overlord_db::testdb()));
    let terminals = Arc::new(Terminals::new(
        Arc::new(pty.clone()),
        Arc::clone(&db),
        Arc::new(FixedClock::new(1.0)),
        ledger(
            &tempfile::tempdir().unwrap().keep(),
            &FakeProcesses::default(),
        ),
    ));
    World { pty, terminals, db }
}

fn spec() -> ShellSpec {
    ShellSpec {
        program: "/bin/zsh".into(),
        args: vec!["-l".into()],
        cwd: "/w/fix-login".into(),
        env: Vec::new(),
        cols: 80,
        rows: 24,
    }
}

impl World {
    /// A tab attached to terminal `id`, served until either side ends.
    fn attach(&self, id: &str) -> Tab {
        let (send, inbound) = mpsc::unbounded_channel();
        let (out, got) = mpsc::unbounded_channel();
        let terminal = self.terminals.get(id).unwrap();
        tokio::spawn(async move {
            serve(&terminal, ChanSocket { inbound, out }).await;
        });
        Tab {
            send: Some(send),
            got,
        }
    }

    /// The `terminal.close` rows overlordd wrote itself: `(target, detail)`.
    fn closes(&self) -> Vec<(String, String)> {
        let db = self.db.lock().unwrap();
        let mut stmt = db
            .conn()
            .prepare("SELECT target, detail FROM web_audit WHERE verb='terminal.close' ORDER BY id")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }
}

async fn ended(world: &World, id: &str) {
    for _ in 0..200 {
        if world.terminals.get(id).is_none() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("terminal {id} is still open");
}

#[tokio::test]
async fn output_reaches_the_tab_and_its_keys_and_window_reach_the_shell() {
    let w = world(false);
    let t = w.terminals.open("fix-login", &spec()).unwrap();
    let mut shell = w.pty.shell(0);
    let mut tab = w.attach(&t.id);
    shell.prints.write_all(b"$ ").await.unwrap();
    tab.output_until("$ ").await;
    tab.type_in("ls\r");
    let mut typed = [0_u8; 3];
    shell.reads.read_exact(&mut typed).await.unwrap();
    assert_eq!(&typed, b"ls\r");
    let resize = inbound_text(r#"{"type":"resize","cols":120,"rows":40}"#).unwrap();
    tab.send.as_ref().unwrap().send(resize).unwrap();
    for _ in 0..100 {
        if !shell.resizes.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(*shell.resizes.lock().unwrap(), [(120, 40)]);
}

#[tokio::test]
async fn closing_hangs_the_shell_up_reaps_it_and_tells_the_tab() {
    let w = world(false);
    let t = w.terminals.open("fix-login", &spec()).unwrap();
    let shell = w.pty.shell(0);
    let mut tab = w.attach(&t.id);
    assert!(w.terminals.close(&t.id));
    assert_eq!(
        tab.next().await,
        Outbound::Close {
            code: CLOSE_ENDED,
            reason: "closed".into()
        }
    );
    ended(&w, &t.id).await;
    assert_eq!(*shell.signals.lock().unwrap(), ["HUP"]);
    assert!(!w.terminals.close(&t.id), "a closed terminal closes once");
    // The route audits the user's own close; overlordd writes none of its own.
    assert_eq!(w.closes(), []);
}

#[tokio::test]
async fn a_shell_that_stops_reading_its_keys_still_closes_and_lets_another_tab_take_it() {
    let w = world(false);
    let t = w.terminals.open("fix-login", &spec()).unwrap();
    // The shell never reads: past the PTY's buffer the next write blocks.
    let _shell = w.pty.shell(0);
    let mut first = w.attach(&t.id);
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    first.type_in(&"x".repeat(3 << 20));
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let _second = w.attach(&t.id);
    assert_eq!(
        first.next().await,
        Outbound::Close {
            code: CLOSE_TAKEN,
            reason: "another tab opened this terminal".into()
        }
    );
    w.terminals.close_all().await;
    assert_eq!(w.terminals.ids(), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn a_shell_that_ignores_the_hangup_is_killed_after_the_grace() {
    let w = world(true);
    let t = w.terminals.open("fix-login", &spec()).unwrap();
    let shell = w.pty.shell(0);
    w.terminals.close(&t.id);
    tokio::time::sleep(HANGUP_GRACE / 2).await;
    assert!(w.terminals.get(&t.id).is_some(), "killed before the grace");
    tokio::time::sleep(HANGUP_GRACE).await;
    ended(&w, &t.id).await;
    assert_eq!(*shell.signals.lock().unwrap(), ["HUP", "KILL"]);
}

#[tokio::test]
async fn a_shell_that_exits_ends_its_terminal_and_audits_why() {
    let w = world(false);
    let t = w.terminals.open("fix-login", &spec()).unwrap();
    let mut shell = w.pty.shell(0);
    let mut tab = w.attach(&t.id);
    shell.prints.write_all(b"logout\r\n").await.unwrap();
    tab.output_until("logout").await;
    shell.exit.send_replace(true);
    assert_eq!(
        tab.next().await,
        Outbound::Close {
            code: CLOSE_ENDED,
            reason: End::Exited.reason().into()
        }
    );
    ended(&w, &t.id).await;
    assert_eq!(*shell.signals.lock().unwrap(), Vec::<&str>::new());
    assert_eq!(w.closes(), [(t.id.clone(), "the shell exited".to_owned())]);
}

#[tokio::test(start_paused = true)]
async fn a_dropped_socket_keeps_the_shell_and_a_new_one_gets_the_screen_back() {
    let w = world(false);
    let t = w.terminals.open("fix-login", &spec()).unwrap();
    let mut shell = w.pty.shell(0);
    let mut first = w.attach(&t.id);
    shell.prints.write_all(b"build ok\r\n").await.unwrap();
    first.output_until("build ok").await;
    first.drop_socket();
    tokio::time::sleep(DETACHED_GRACE / 2).await;
    let mut again = w.attach(&t.id);
    again.output_until("build ok").await;
    tokio::time::sleep(DETACHED_GRACE * 2).await;
    assert!(
        w.terminals.get(&t.id).is_some(),
        "the attached shell was reaped"
    );
    assert_eq!(*shell.signals.lock().unwrap(), Vec::<&str>::new());
}

#[tokio::test]
async fn a_second_tab_takes_the_terminal_and_the_first_is_told() {
    let w = world(false);
    let t = w.terminals.open("fix-login", &spec()).unwrap();
    let _shell = w.pty.shell(0);
    let mut first = w.attach(&t.id);
    // Let the first attach before the second takes it.
    tokio::task::yield_now().await;
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let _second = w.attach(&t.id);
    assert_eq!(
        first.next().await,
        Outbound::Close {
            code: CLOSE_TAKEN,
            reason: "another tab opened this terminal".into()
        }
    );
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert!(w.terminals.get(&t.id).is_some());
}

#[tokio::test(start_paused = true)]
async fn a_terminal_no_tab_holds_ends_after_the_grace_and_says_so() {
    let w = world(false);
    let never = w.terminals.open("never", &spec()).unwrap();
    let left = w.terminals.open("left", &spec()).unwrap();
    let mut tab = w.attach(&left.id);
    tokio::task::yield_now().await;
    tab.drop_socket();
    tokio::time::sleep(DETACHED_GRACE + HANGUP_GRACE).await;
    ended(&w, &never.id).await;
    ended(&w, &left.id).await;
    let mut closes = w.closes();
    closes.sort();
    let mut want = vec![
        (never.id.clone(), End::Detached.reason().to_owned()),
        (left.id.clone(), End::Detached.reason().to_owned()),
    ];
    want.sort();
    assert_eq!(closes, want);
}

#[tokio::test]
async fn stopping_overlord_ends_every_shell_and_tells_each_tab() {
    let w = world(false);
    let a = w.terminals.open("a", &spec()).unwrap();
    let b = w.terminals.open("b", &spec()).unwrap();
    let shells = [w.pty.shell(0), w.pty.shell(1)];
    let mut tab = w.attach(&a.id);
    w.terminals.close_all().await;
    assert_eq!(w.terminals.ids(), Vec::<String>::new());
    assert_eq!(
        tab.next().await,
        Outbound::Close {
            code: CLOSE_ENDED,
            reason: "overlord stopped".into()
        }
    );
    for shell in &shells {
        assert_eq!(*shell.signals.lock().unwrap(), ["HUP"]);
    }
    let mut closes: Vec<String> = w.closes().into_iter().map(|(id, _)| id).collect();
    closes.sort();
    let mut want = vec![a.id.clone(), b.id.clone()];
    want.sort();
    assert_eq!(closes, want);
}

#[tokio::test]
async fn opening_past_the_limit_is_refused_and_starts_nothing() {
    let w = world(false);
    for n in 0..MAX_OPEN {
        w.terminals.open(&n.to_string(), &spec()).unwrap();
    }
    let refused = w.terminals.open("one more", &spec()).unwrap_err();
    assert!(
        refused.message().contains("close one first"),
        "{}",
        refused.message()
    );
    assert_eq!(w.pty.started(), MAX_OPEN);
    w.terminals.close_all().await;
}

#[test]
fn the_shell_is_the_users_login_shell_with_its_context_and_without_overlords_secrets() {
    let env = Env::empty()
        .with("SHELL", "/opt/homebrew/bin/fish")
        .with("HOME", "/Users/u")
        .with("PATH", "/usr/bin")
        .with("OVERLORD_API_TOKEN", "secret")
        .with("GH_TOKEN", "secret");
    let place = Place {
        cwd: "/w/fix-login".into(),
        title: "fix-login".into(),
        workspace: "/perso/overlord".into(),
        session: Some("QuirkyFaraday".into()),
        ticket: Some("fix-login".into()),
        branch: Some("feat/fix-login".into()),
    };
    let spec = shell_spec(&env, &place, 100, 30);
    assert_eq!(
        (spec.program.as_str(), spec.args.as_slice()),
        ("/opt/homebrew/bin/fish", &["-l".to_owned()][..])
    );
    assert_eq!(spec.cwd, std::path::PathBuf::from("/w/fix-login"));
    assert_eq!((spec.cols, spec.rows), (100, 30));
    let var = |name: &str| {
        spec.env
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(var("OVERLORD_TICKET"), Some("fix-login"));
    assert_eq!(var("OVERLORD_BRANCH"), Some("feat/fix-login"));
    assert_eq!(var("OVERLORD_SESSION"), Some("QuirkyFaraday"));
    assert_eq!(var("OVERLORD_WORKSPACE"), Some("/perso/overlord"));
    assert_eq!(var("HOME"), Some("/Users/u"));
    assert_eq!(var("TERM"), Some("xterm-256color"));
    assert_eq!(var("OVERLORD_API_TOKEN"), None);
    assert_eq!(var("GH_TOKEN"), None);
    let main = Place {
        ticket: None,
        branch: None,
        ..place
    };
    let spec = shell_spec(&Env::empty(), &main, 80, 24);
    assert!(spec.program.starts_with("/bin/"), "{}", spec.program);
    assert!(
        !spec
            .env
            .iter()
            .any(|(k, _)| k == "OVERLORD_TICKET" || k == "OVERLORD_BRANCH")
    );
}

#[test]
fn a_text_frame_is_a_resize_or_nothing() {
    assert_eq!(
        inbound_text(r#"{"type":"resize","cols":90,"rows":20}"#),
        Some(Inbound::Resize { cols: 90, rows: 20 })
    );
    assert_eq!(
        inbound_text(r#"{"type":"resize","cols":0,"rows":20}"#),
        None
    );
    assert_eq!(inbound_text(r#"{"type":"exec","cmd":"rm"}"#), None);
    assert_eq!(inbound_text("ls"), None);
}

fn terminals_over(
    pty: &FakePty,
    dir: &std::path::Path,
    processes: &FakeProcesses,
) -> Arc<Terminals> {
    Arc::new(Terminals::new(
        Arc::new(pty.clone()),
        Arc::new(Mutex::new(overlord_db::testdb())),
        Arc::new(FixedClock::new(1.0)),
        ledger(dir, processes),
    ))
}

#[tokio::test]
async fn a_shell_left_by_a_killed_run_is_ended_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let processes = FakeProcesses::default();
    processes
        .running
        .lock()
        .unwrap()
        .insert(4000, "Wed Dec  9 10:00:00 2026".into());
    let first = terminals_over(&FakePty::default(), dir.path(), &processes);
    let orphan = first.open("a", &spec()).unwrap();
    // The run is killed: no close_all, nothing forgets the shell. A new overlordd starts over the same ledger.
    let second = terminals_over(&FakePty::default(), dir.path(), &processes);
    assert_eq!(
        second.reap_orphans(),
        [Reaped {
            id: orphan.id.clone(),
            pid: 4000
        }]
    );
    assert_eq!(*processes.killed.lock().unwrap(), [4000]);
    assert!(
        second.reap_orphans().is_empty(),
        "the ledger is empty once reaped"
    );
}

#[tokio::test]
async fn a_recycled_pid_with_another_start_time_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let processes = FakeProcesses::default();
    processes
        .running
        .lock()
        .unwrap()
        .insert(4000, "Wed Dec  9 10:00:00 2026".into());
    terminals_over(&FakePty::default(), dir.path(), &processes)
        .open("a", &spec())
        .unwrap();
    // The shell died with its overlordd and the system gave its pid to an unrelated process.
    processes
        .running
        .lock()
        .unwrap()
        .insert(4000, "Thu Dec 10 08:30:00 2026".into());
    let next = terminals_over(&FakePty::default(), dir.path(), &processes);
    assert_eq!(next.reap_orphans(), Vec::<Reaped>::new());
    assert!(processes.killed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_shell_that_ended_is_not_reaped_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let processes = FakeProcesses::default();
    processes
        .running
        .lock()
        .unwrap()
        .insert(4000, "Wed Dec  9 10:00:00 2026".into());
    let first = terminals_over(&FakePty::default(), dir.path(), &processes);
    let terminal = first.open("a", &spec()).unwrap();
    first.close(&terminal.id);
    terminal.ended().await;
    let next = terminals_over(&FakePty::default(), dir.path(), &processes);
    assert_eq!(next.reap_orphans(), Vec::<Reaped>::new());
    assert!(processes.killed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_resize_is_bounded_as_an_open_is() {
    let w = world(false);
    let terminal = w.terminals.open("a", &spec()).unwrap();
    let shell = w.pty.shell(0);
    terminal.resize(1000, 1000).await.unwrap();
    for (cols, rows) in [(1001, 24), (80, 1001), (u16::MAX, u16::MAX), (0, 24)] {
        let refused = terminal.resize(cols, rows).await.unwrap_err();
        assert_eq!(
            refused.message(),
            format!("cols and rows are 1 to 1000 cells, not {cols}x{rows}")
        );
    }
    assert_eq!(*shell.resizes.lock().unwrap(), [(1000, 1000)]);
}

#[test]
fn fish_is_the_login_shell_after_native_omp_with_its_overlays() {
    use crate::terminal::{OmpCommand, ProviderId};

    let dir = tempfile::tempdir().unwrap();
    let env = contained_test_env(dir.path())
        .with("SHELL", "/usr/bin/fish")
        .with("OVERLORD_OMP", "/bin/sh")
        .with("PI_CONFIG_FILES", "/prior overlay.yml")
        .with("XDG_CONFIG_HOME", "/omp xdg config");
    let login = OmpCommand::Login {
        provider: Some(ProviderId::parse("openai-codex-device").unwrap()),
    };
    let fish = shell_spec(&env, &command_place(dir.path()), 80, 24)
        .with_omp(&env, login)
        .unwrap();
    assert_eq!(fish.program, "/bin/sh");
    assert_eq!(fish.args[3..], ["/bin/sh", "login", "openai-codex-device"]);
    let overlay = crate::omp::omp_dir(&env).join("config.yml");
    let vars: std::collections::BTreeMap<_, _> = fish.env.into_iter().collect();
    assert_eq!(vars["SHELL"], "/usr/bin/fish");
    assert_eq!(vars["XDG_CONFIG_HOME"], "/omp xdg config");
    assert_eq!(
        vars["PI_CONFIG_FILES"],
        format!("/prior overlay.yml:{}", overlay.display())
    );
    assert!(ProviderId::parse("$(id)").is_err());
}

fn contained_test_env(dir: &std::path::Path) -> Env {
    Env::empty()
        .with("HOME", dir.to_string_lossy())
        .with("OVERLORD_ROOT", dir.join("over lord").to_string_lossy())
        .with(
            "OVERLORD_AGENT_DIR",
            dir.join("agent files").to_string_lossy(),
        )
}

fn command_place(dir: &std::path::Path) -> Place {
    Place {
        cwd: dir.to_str().unwrap().into(),
        title: "Lead".into(),
        workspace: "/k".into(),
        session: Some("Lead".into()),
        ticket: None,
        branch: None,
    }
}

#[test]
fn the_omp_child_reads_the_contained_credentials_but_the_shell_never_inherits_them() {
    use std::os::unix::fs::PermissionsExt as _;

    use crate::terminal::OmpCommand;

    let dir = tempfile::tempdir().unwrap();
    let shell = dir.path().join("test shell");
    let omp = dir.path().join("test omp");
    let scripts = [
        (
            &shell,
            r#"#!/bin/sh
printf 'shell <%s> <%s> <%s> <%s> <%s>\n' "$PI_CODING_AGENT_DIR" "$OMP_CREDENTIAL_KEY_FILE" "$OVERLORD_TOKEN" "$EXAMPLE_PROVIDER_API_KEY" "$OMP_AUTH_BROKER_TOKEN"
"#,
        ),
        (
            &omp,
            r#"#!/bin/sh
printf 'omp <%s> <%s> <%s> <%s> <%s>\n' "$PI_CODING_AGENT_DIR" "$OMP_CREDENTIAL_KEY_FILE" "$OMP_AUTH_ENCRYPT" "$OMP_PROFILE" "$OVERLORD_TOKEN"
printf 'auth <%s> <%s> <%s> <%s>\n' "$EXAMPLE_PROVIDER_API_KEY" "$OMP_AUTH_BROKER_URL" "$OMP_AUTH_BROKER_TOKEN" "$OP_SERVICE_ACCOUNT_TOKEN"
printf 'arg <%s>\n' "$@"
"#,
        ),
    ];
    for (path, script) in scripts {
        std::fs::write(path, script).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let env = contained_test_env(dir.path())
        .with("SHELL", shell.to_string_lossy())
        .with("PATH", dir.path().to_string_lossy())
        .with("OVERLORD_OMP", "test omp")
        .with("OVERLORD_TOKEN", "daemon-secret")
        .with("EXAMPLE_PROVIDER_API_KEY", "fixture-provider")
        .with("OMP_AUTH_BROKER_URL", "https://broker.example.test")
        .with("OMP_AUTH_BROKER_TOKEN", "fixture-broker")
        .with("OP_SERVICE_ACCOUNT_TOKEN", "vault-secret")
        .with("OMP_PROFILE", "inherited-profile")
        .with("OMP_CREDENTIAL_KEY_FILE", "/not-the-managed-key");
    let session_file = "/a session/$(not a command); 'quoted'.jsonl";
    let spec = shell_spec(&env, &command_place(dir.path()), 80, 24)
        .with_omp(
            &env,
            OmpCommand::Resume {
                session_file: session_file.into(),
            },
        )
        .unwrap();
    for secret in [
        "daemon-secret",
        "fixture-provider",
        "fixture-broker",
        "vault-secret",
    ] {
        assert!(!format!("{spec:?}").contains(secret));
    }

    let output = std::process::Command::new(&spec.program)
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(spec.env)
        .output()
        .unwrap();
    assert!(output.status.success());
    let omp_dir = crate::omp::omp_dir(&env);
    assert_eq!(
        std::str::from_utf8(&output.stdout).unwrap(),
        format!(
            "omp <{}> <{}> <1> <> <>\nauth <fixture-provider> <https://broker.example.test> <fixture-broker> <>\narg <--config>\narg <{}>\narg <-r>\narg <{session_file}>\nshell <> <> <> <> <>\n",
            overlord_core::version::agent_dir(&env).display(),
            crate::omp::credential_key_file(&env).display(),
            omp_dir.join("config.yml").display(),
        )
    );
}
