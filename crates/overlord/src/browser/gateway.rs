//! overlordd's one client of the browser host's socket: an actor that owns the [`Mux`](super::mux::Mux) and the
//! connections to it. Sessions' omp connections (`browser::http`) and the web app's live views (`api::routes::browser`)
//! reach it through a [`Browser`] handle; it reconnects when the host goes away, dropping what hung on the old Chrome.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot, watch};

use super::frame::{MAX_FRAME, read_frame};
use super::mux::{ConnId, Input, Mux, Out, Tab, ViewerId, ViewerOut};

const RECONNECT_EVERY: Duration = Duration::from_secs(2);
/// What an omp connection or a live view may have queued before it is cut: a client that does not read.
const CONN_QUEUE: usize = 1024;
const VIEWER_QUEUE: usize = 4;

/// What the handle asks the actor.
enum Cmd {
    Connect {
        session: String,
        reply: oneshot::Sender<Option<Connection>>,
    },
    Client(ConnId, Value),
    Disconnect(ConnId),
    Snapshot(oneshot::Sender<Snapshot>),
    Watch {
        tab: String,
        reply: oneshot::Sender<Option<Viewing>>,
    },
    Unwatch(ViewerId),
    Ack(ViewerId, i64),
    Take(ViewerId),
    Release(ViewerId),
    Input(ViewerId, Input),
    Close(String),
}

/// An omp connection to Chrome: its id, and what Chrome says to it. The receiver closes when Chrome goes away or the
/// connection is cut.
#[derive(Debug)]
pub struct Connection {
    pub id: ConnId,
    pub from_chrome: mpsc::Receiver<Value>,
}

/// A live view of one tab: its id, and what it is sent.
#[derive(Debug)]
pub struct Viewing {
    pub id: ViewerId,
    pub out: mpsc::Receiver<ViewerOut>,
}

/// The browser as the web app lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub up: bool,
    pub tabs: Vec<Tab>,
    pub version: Option<Value>,
}

/// Why the browser could not be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreachable {
    /// No server browser is configured.
    Off,
    /// Its host does not answer.
    Down,
}

/// The handle to the browser actor: cheap to share, every call a message. Without `browser.socket` nothing runs and
/// every call says [`Unreachable::Off`].
#[derive(Debug)]
pub struct Browser {
    socket: Option<PathBuf>,
    tx: mpsc::Sender<Cmd>,
    rx: Mutex<Option<mpsc::Receiver<Cmd>>>,
    changed: watch::Sender<u64>,
}

impl Browser {
    /// A browser at `socket`; none: the server browser is off.
    pub fn new(socket: Option<PathBuf>) -> Browser {
        let (tx, rx) = mpsc::channel(4096);
        Browser {
            socket,
            tx,
            rx: Mutex::new(Some(rx)),
            changed: watch::channel(0).0,
        }
    }

    pub fn enabled(&self) -> bool {
        self.socket.is_some()
    }

    /// Starts the actor on the current runtime; once, and only when a socket is configured.
    pub fn spawn(&self) {
        let (Some(socket), Some(rx)) = (self.socket.clone(), crate::locks::lock(&self.rx).take())
        else {
            return;
        };
        let changed = self.changed.clone();
        tokio::spawn(run(socket, rx, changed));
    }

    async fn ask<T>(&self, make: impl FnOnce(oneshot::Sender<T>) -> Cmd) -> Result<T, Unreachable> {
        if !self.enabled() {
            return Err(Unreachable::Off);
        }
        let (reply, answer) = oneshot::channel();
        self.tx
            .send(make(reply))
            .await
            .map_err(|_| Unreachable::Down)?;
        answer.await.map_err(|_| Unreachable::Down)
    }

    /// A connection for `session`'s omp.
    pub async fn connect(&self, session: &str) -> Result<Connection, Unreachable> {
        self.ask(|reply| Cmd::Connect {
            session: session.to_owned(),
            reply,
        })
        .await?
        .ok_or(Unreachable::Down)
    }

    pub async fn send(&self, conn: ConnId, msg: Value) {
        let _ = self.tx.send(Cmd::Client(conn, msg)).await;
    }

    pub async fn disconnect(&self, conn: ConnId) {
        let _ = self.tx.send(Cmd::Disconnect(conn)).await;
    }

    /// The browser's state: whether its host is connected, and its tabs.
    pub async fn snapshot(&self) -> Result<Snapshot, Unreachable> {
        self.ask(Cmd::Snapshot).await
    }

    /// A live view of `tab`; none when no such page is open.
    pub async fn watch(&self, tab: &str) -> Result<Option<Viewing>, Unreachable> {
        self.ask(|reply| Cmd::Watch {
            tab: tab.to_owned(),
            reply,
        })
        .await
    }

    pub async fn unwatch(&self, viewer: ViewerId) {
        let _ = self.tx.send(Cmd::Unwatch(viewer)).await;
    }

    pub async fn ack(&self, viewer: ViewerId, ack: i64) {
        let _ = self.tx.send(Cmd::Ack(viewer, ack)).await;
    }

    pub async fn take(&self, viewer: ViewerId) {
        let _ = self.tx.send(Cmd::Take(viewer)).await;
    }

    pub async fn release(&self, viewer: ViewerId) {
        let _ = self.tx.send(Cmd::Release(viewer)).await;
    }

    pub async fn input(&self, viewer: ViewerId, input: Input) {
        let _ = self.tx.send(Cmd::Input(viewer, input)).await;
    }

    pub async fn close(&self, tab: &str) {
        let _ = self.tx.send(Cmd::Close(tab.to_owned())).await;
    }

    /// Ticks whenever a tab, its title, its owner or its holder changed.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }
}

/// What the actor holds besides the mux: where each connection and each live view is sent.
#[derive(Default)]
struct Sinks {
    conns: std::collections::HashMap<ConnId, mpsc::Sender<Value>>,
    viewers: std::collections::HashMap<ViewerId, mpsc::Sender<ViewerOut>>,
}

async fn run(socket: PathBuf, mut rx: mpsc::Receiver<Cmd>, changed: watch::Sender<u64>) {
    // The command queue outlives each socket; a delayed command must still name only its original handle.
    let mut next_handle = 1;
    loop {
        match UnixStream::connect(&socket).await {
            Ok(stream) => {
                tracing::info!("browser: connected to {}", socket.display());
                next_handle = serve(stream, &mut rx, &changed, next_handle).await;
                tracing::warn!("browser: the host closed {}", socket.display());
                changed.send_modify(|n| *n += 1);
            }
            Err(e) => tracing::debug!("browser: {}: {e}", socket.display()),
        }
        // Down: answer what asks until the next try.
        let deadline = tokio::time::sleep(RECONNECT_EVERY);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                () = &mut deadline => break,
                cmd = rx.recv() => match cmd {
                    Some(cmd) => answer_down(cmd),
                    None => return,
                },
            }
        }
    }
}

fn answer_down(cmd: Cmd) {
    match cmd {
        Cmd::Connect { reply, .. } => {
            let _ = reply.send(None);
        }
        Cmd::Snapshot(reply) => {
            let _ = reply.send(Snapshot {
                up: false,
                tabs: Vec::new(),
                version: None,
            });
        }
        Cmd::Watch { reply, .. } => {
            let _ = reply.send(None);
        }
        _ => {}
    }
}

fn frame_bytes(msg: &Value) -> Vec<u8> {
    let mut bytes = msg.to_string().into_bytes();
    bytes.push(0);
    bytes
}

async fn serve(
    stream: UnixStream,
    rx: &mut mpsc::Receiver<Cmd>,
    changed: &watch::Sender<u64>,
    next_handle: u64,
) -> u64 {
    let (read, mut write) = stream.into_split();
    let mut reader = BufReader::new(read);
    let mut buf = Vec::new();
    let (mut mux, first) = Mux::start(next_handle);
    let mut sinks = Sinks::default();
    if dispatch(first, &mut write, &mut sinks, &mut mux, changed)
        .await
        .is_err()
    {
        return next_handle;
    }
    loop {
        let outs = tokio::select! {
            frame = read_frame(&mut reader, &mut buf, MAX_FRAME) => {
                let frame = match frame {
                    Ok(Some(frame)) => frame,
                    Ok(None) => break,
                    Err(e) => {
                        tracing::warn!("browser: invalid host stream: {e}");
                        break;
                    }
                };
                match serde_json::from_slice::<Value>(&frame) {
                    Ok(msg) => mux.upstream(msg),
                    Err(_) => Vec::new(),
                }
            }
            cmd = rx.recv() => {
                let Some(cmd) = cmd else { break };
                command(cmd, &mut mux, &mut sinks)
            }
        };
        if dispatch(outs, &mut write, &mut sinks, &mut mux, changed)
            .await
            .is_err()
        {
            break;
        }
    }
    // Chrome is gone: every connection and live view of it ends (their receivers close).
    let (conns, viewers) = mux.connections();
    for viewer in viewers {
        if let Some(tx) = sinks.viewers.get(&viewer) {
            let _ = tx.try_send(ViewerOut::Gone("the browser restarted".into()));
        }
    }
    drop(conns);
    mux.next_handle()
}

fn command(cmd: Cmd, mux: &mut Mux, sinks: &mut Sinks) -> Vec<Out> {
    match cmd {
        Cmd::Connect { session, reply } => {
            let (id, outs) = mux.connect(&session);
            let (tx, rx) = mpsc::channel(CONN_QUEUE);
            sinks.conns.insert(id, tx);
            let _ = reply.send(Some(Connection {
                id,
                from_chrome: rx,
            }));
            outs
        }
        Cmd::Client(conn, msg) => mux.client(conn, msg),
        Cmd::Disconnect(conn) => {
            sinks.conns.remove(&conn);
            mux.disconnect(conn)
        }
        Cmd::Snapshot(reply) => {
            let _ = reply.send(Snapshot {
                up: true,
                tabs: mux.tabs(),
                version: mux.version().cloned(),
            });
            Vec::new()
        }
        Cmd::Watch { tab, reply } => {
            if let Some((id, outs)) = mux.watch(&tab) {
                let (tx, rx) = mpsc::channel(VIEWER_QUEUE);
                sinks.viewers.insert(id, tx);
                let _ = reply.send(Some(Viewing { id, out: rx }));
                outs
            } else {
                let _ = reply.send(None);
                Vec::new()
            }
        }
        Cmd::Unwatch(viewer) => {
            sinks.viewers.remove(&viewer);
            mux.unwatch(viewer)
        }
        Cmd::Ack(viewer, ack) => mux.ack(viewer, ack),
        Cmd::Take(viewer) => mux.take(viewer),
        Cmd::Release(viewer) => mux.release(viewer),
        Cmd::Input(viewer, input) => mux.input(viewer, input),
        Cmd::Close(tab) => mux.close_by_user(&tab),
    }
}

/// Sends what the mux asked to send; a connection that does not read is cut (and may ask for more to send).
async fn dispatch(
    mut outs: Vec<Out>,
    write: &mut tokio::net::unix::OwnedWriteHalf,
    sinks: &mut Sinks,
    mux: &mut Mux,
    changed: &watch::Sender<u64>,
) -> Result<(), std::io::Error> {
    while !outs.is_empty() {
        let mut more = Vec::new();
        for out in std::mem::take(&mut outs) {
            match out {
                Out::Upstream(msg) => write.write_all(&frame_bytes(&msg)).await?,
                Out::Client(conn, msg) => {
                    let cut = sinks
                        .conns
                        .get(&conn)
                        .is_none_or(|tx| tx.try_send(msg).is_err());
                    if cut && sinks.conns.remove(&conn).is_some() {
                        more.extend(mux.disconnect(conn));
                    }
                }
                Out::Viewer(viewer, out) => {
                    let gone = matches!(out, ViewerOut::Gone(_));
                    if let Some(tx) = sinks.viewers.get(&viewer) {
                        let _ = tx.try_send(out);
                    }
                    if gone {
                        sinks.viewers.remove(&viewer);
                    }
                }
                Out::Changed => changed.send_modify(|n| *n += 1),
            }
        }
        outs = more;
    }
    Ok(())
}
