//! overlordd as a peer on omp's agent mesh, the room the contained omps' daemon holds ([`crate::omp::daemon_dir`]):
//! it tells a session's omp a notice as an IRC message from `overlord` ([`Irc`]), which the session reads as an
//! `irc:incoming` message, never as its user's words. The wire is omp's daemon protocol (19.4.4): JSONL on
//! `daemon.sock`, a hello on each connection, the `agents` unit opened on one (its lease) and attached on another (the
//! tunnel the mesh frames run on).

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use overlord_core::{Clock, Error};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::rpc::backend::BoxFuture;

/// The title overlordd publishes on the mesh: what a receiver shows as the message's sender (`fromLabel`).
pub const TITLE: &str = "overlord";
/// How many notices one session's omp takes from one peer in [`WINDOW`]: the receiver refuses the next.
pub const BUDGET: usize = 20;
/// The receiver's window, in seconds.
pub const WINDOW: f64 = 600.0;
/// The mesh unit version the daemon must advertise (`caps.agents`).
const AGENTS_CAP: u64 = 3;
/// The receipts that mean the message reached the session's agent.
pub const DELIVERED: [&str; 3] = ["injected", "woken", "revived"];
/// The answer a session that writes to overlord gets.
const NO_REPLY: &str = "overlord takes no messages: its notices need no reply";

/// Tells a session's omp, by its pid, a text as an IRC message to its main agent, and reads what every omp on the mesh
/// publishes of itself.
pub trait Irc: Send + Sync + fmt::Debug {
    /// `Ok` once its receipt says the agent has it (queued in its turn, or woken by it); `Err` says why not.
    fn tell<'a>(&'a self, pid: u32, body: &'a str) -> BoxFuture<'a, ()>;
    /// How many subagents (`task` children) each omp on the mesh runs now, by pid, as its last published state says;
    /// `Err` when the mesh cannot be reached.
    fn subagents(&self) -> BoxFuture<'_, HashMap<u32, usize>>;
}

/// How long the mesh waits: each connection's handshake, and a message's receipt (the daemon gives up at 30 s).
#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    pub handshake: Duration,
    pub receipt: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            handshake: Duration::from_secs(5),
            receipt: Duration::from_secs(35),
        }
    }
}

/// overlordd's mesh peer: connects on the first notice, again after the daemon drops it, and keeps each target pid's
/// deliveries of the last [`WINDOW`] so the [`BUDGET`]-th is the last it sends.
#[derive(Debug)]
pub struct Mesh {
    dir: PathBuf,
    home: String,
    clock: Arc<dyn Clock>,
    timeouts: Timeouts,
    conn: tokio::sync::Mutex<Option<Arc<Conn>>>,
    delivered: Mutex<HashMap<u32, VecDeque<f64>>>,
    seq: AtomicU64,
}

/// One live join: the control connection that holds the unit's lease, and the tunnel the frames run on.
#[derive(Debug)]
struct Conn {
    _control: (Lines<BufReader<OwnedReadHalf>>, OwnedWriteHalf),
    tunnel: Arc<tokio::sync::Mutex<OwnedWriteHalf>>,
    pending: Pending,
    roster: Roster,
    closed: Arc<AtomicBool>,
    reader: JoinHandle<()>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

/// The sends waiting on their receipt, by id.
type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>>;
/// Each peer as the daemon's `roster` and `peer` frames last said, by pid.
type Roster = Arc<Mutex<HashMap<u32, MeshPeerFacts>>>;

/// What a peer on the mesh publishes of itself, as overlordd reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeshPeerFacts {
    /// Its title: an Overlord session's omp is titled with the session's name (`overlord-peers`).
    pub title: Option<String>,
    pub cwd: String,
    /// The state its omp publishes (`idle`, `running`, …).
    pub status: String,
    /// How many of its published `agents` (its subagents) are `running`; omp's other states (`idle`, `parked`,
    /// `aborted`) hold no turn.
    pub running: usize,
}

/// A peer's pid and its facts. `None` for a peer with no pid.
fn peer_facts(peer: &Value) -> Option<(u32, MeshPeerFacts)> {
    let pid = u32::try_from(peer.get("pid")?.as_u64()?).ok()?;
    let text = |name: &str| {
        peer.get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let running = peer
        .get("agents")
        .and_then(Value::as_array)
        .map_or(0, |agents| {
            agents
                .iter()
                .filter(|a| a.get("status").and_then(Value::as_str) == Some("running"))
                .count()
        });
    let title = peer
        .get("title")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    Some((
        pid,
        MeshPeerFacts {
            title,
            cwd: text("cwd"),
            status: text("status"),
            running,
        },
    ))
}

/// A tunnel frame folded into `roster`: `roster` replaces it (sent on every join and leave), `peer` replaces one
/// peer's entry (sent on each of its state changes); any other frame leaves it.
fn fold_roster(roster: &mut HashMap<u32, MeshPeerFacts>, frame: &Value) {
    match frame.get("t").and_then(Value::as_str) {
        Some("roster") => {
            *roster = frame
                .get("peers")
                .and_then(Value::as_array)
                .map_or_else(HashMap::new, |peers| {
                    peers.iter().filter_map(peer_facts).collect()
                });
        }
        Some("peer") => {
            if let Some((pid, facts)) = frame.get("peer").and_then(peer_facts) {
                roster.insert(pid, facts);
            }
        }
        _ => {}
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) async fn write_line(w: &mut OwnedWriteHalf, frame: &Value) -> std::io::Result<()> {
    let mut line = frame.to_string();
    line.push('\n');
    w.write_all(line.as_bytes()).await
}

/// One connection past its hello: the daemon's welcome must offer the agents unit.
async fn handshake(
    socket: &Path,
    hello: &Value,
) -> Result<(Lines<BufReader<OwnedReadHalf>>, OwnedWriteHalf), String> {
    let stream = UnixStream::connect(socket)
        .await
        .map_err(|e| format!("{}: {e}", socket.display()))?;
    let (r, mut w) = stream.into_split();
    let mut lines = BufReader::new(r).lines();
    write_line(&mut w, hello)
        .await
        .map_err(|e| format!("hello: {e}"))?;
    let welcome = next_frame(&mut lines).await?;
    if let Some(error) = welcome.get("error").and_then(Value::as_str) {
        return Err(format!("the daemon refused the hello: {error}"));
    }
    let cap = welcome.pointer("/caps/agents").and_then(Value::as_u64);
    if cap != Some(AGENTS_CAP) {
        return Err(format!(
            "the daemon offers no agents mesh v{AGENTS_CAP} (caps.agents {})",
            cap.map_or_else(|| "absent".to_owned(), |c| c.to_string())
        ));
    }
    Ok((lines, w))
}

async fn next_frame(lines: &mut Lines<BufReader<OwnedReadHalf>>) -> Result<Value, String> {
    loop {
        match lines.next_line().await {
            Ok(Some(line)) if line.trim().is_empty() => {}
            Ok(Some(line)) => {
                return serde_json::from_str(&line).map_err(|e| format!("unreadable frame: {e}"));
            }
            Ok(None) => return Err("the daemon closed the connection".to_owned()),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// One request on a handshaken connection: its `result`, or the daemon's error.
async fn request(
    lines: &mut Lines<BufReader<OwnedReadHalf>>,
    w: &mut OwnedWriteHalf,
    frame: &Value,
) -> Result<Value, String> {
    let op = frame
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    write_line(w, frame)
        .await
        .map_err(|e| format!("{op}: {e}"))?;
    loop {
        let reply = next_frame(lines).await.map_err(|e| format!("{op}: {e}"))?;
        if reply.get("id") != frame.get("id") {
            continue;
        }
        return if reply.get("ok") == Some(&Value::Bool(true)) {
            Ok(reply.get("result").cloned().unwrap_or(Value::Null))
        } else {
            Err(format!(
                "{op}: {}",
                reply
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("refused")
            ))
        };
    }
}

/// The tunnel's frames until it closes: receipts go to their sends, a session's message to overlord is refused, the
/// daemon's `roster` and `peer` frames are kept in `roster`.
async fn read_tunnel(
    mut lines: Lines<BufReader<OwnedReadHalf>>,
    tunnel: Arc<tokio::sync::Mutex<OwnedWriteHalf>>,
    pending: Pending,
    roster: Roster,
    closed: Arc<AtomicBool>,
) {
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(frame) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match frame.get("t").and_then(Value::as_str) {
            Some("receipt") => {
                let sender = frame
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|id| lock(&pending).remove(id));
                if let Some(tx) = sender {
                    let _ = tx.send(frame.get("receipt").cloned().unwrap_or(Value::Null));
                }
            }
            Some("deliver") => {
                let reply = json!({
                    "t": "receipt",
                    "id": frame.get("id"),
                    "receipt": {"to": frame.get("to"), "outcome": "failed", "error": NO_REPLY},
                });
                let _ = write_line(&mut *tunnel.lock().await, &reply).await;
            }
            _ => fold_roster(&mut lock(&roster), &frame),
        }
    }
    closed.store(true, Ordering::SeqCst);
    lock(&pending).clear();
}

/// One join's connections, past the `state` that publishes the peer: the control connection that holds the unit's
/// lease, and the tunnel the mesh frames run on, both still to be read.
pub(crate) struct Joined {
    pub control: (Lines<BufReader<OwnedReadHalf>>, OwnedWriteHalf),
    pub tunnel_lines: Lines<BufReader<OwnedReadHalf>>,
    pub tunnel: OwnedWriteHalf,
}

/// Join the mesh of the daemon in `dir` as the peer `pid`, publishing `state` (a `{"t": "state", …}` frame): the
/// daemon keys its peers by the pid each hello names, and a second join as one pid closes the first.
pub(crate) async fn join_as(dir: &Path, pid: u32, state: &Value) -> Result<Joined, String> {
    let token_file = dir.join("token");
    let token = tokio::fs::read_to_string(&token_file)
        .await
        .map_err(|e| format!("{}: {e}", token_file.display()))?;
    let exe = std::env::current_exe().map_or_else(
        |_| "overlord".to_owned(),
        |p| p.to_string_lossy().into_owned(),
    );
    let hello = json!({
        "v": 1,
        "token": token.trim(),
        "client": {
            "pid": pid,
            "build": concat!("overlord ", env!("CARGO_PKG_VERSION")),
            "exe": [exe],
        },
    });
    let socket = dir.join("daemon.sock");
    let (mut cl, mut cw) = handshake(&socket, &hello).await?;
    let opened = request(
        &mut cl,
        &mut cw,
        &json!({"id": "open", "op": "open", "kind": "agents", "scope": {"kind": "global"}, "key": "room", "label": "agent mesh"}),
    )
    .await?;
    let unit = opened
        .pointer("/unit/id")
        .and_then(Value::as_str)
        .ok_or("open: no unit id")?
        .to_owned();
    let (mut tl, mut tw) = handshake(&socket, &hello).await?;
    request(
        &mut tl,
        &mut tw,
        &json!({"id": "attach", "op": "attach", "unit": unit}),
    )
    .await?;
    write_line(&mut tw, state)
        .await
        .map_err(|e| format!("state: {e}"))?;
    Ok(Joined {
        control: (cl, cw),
        tunnel_lines: tl,
        tunnel: tw,
    })
}

impl Mesh {
    /// The peer for the daemon in `dir`; `home` (overlordd's state dir) is the project and cwd it publishes.
    pub fn new(dir: PathBuf, home: &Path, clock: Arc<dyn Clock>) -> Mesh {
        Mesh {
            dir,
            home: home.to_string_lossy().into_owned(),
            clock,
            timeouts: Timeouts::default(),
            conn: tokio::sync::Mutex::new(None),
            delivered: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(0),
        }
    }

    #[must_use]
    pub fn with_timeouts(mut self, timeouts: Timeouts) -> Mesh {
        self.timeouts = timeouts;
        self
    }

    /// A slot in `pid`'s window at `now`, refused once `pid` holds [`BUDGET`] in the last [`WINDOW`]. Taken before the
    /// send, so concurrent notices to one pid cannot all pass the check; every pid's expired slots go at once.
    fn reserve(&self, pid: u32, now: f64) -> Result<(), Error> {
        let mut delivered = lock(&self.delivered);
        delivered.retain(|_, sent| {
            while sent.front().is_some_and(|&at| at <= now - WINDOW) {
                sent.pop_front();
            }
            !sent.is_empty()
        });
        let sent = delivered.entry(pid).or_default();
        if sent.len() >= BUDGET {
            return Err(Error::refused(format!(
                "overlord's IRC budget for pid {pid} is spent: {BUDGET} notices in {} minutes",
                WINDOW / 60.0
            )));
        }
        sent.push_back(now);
        Ok(())
    }

    /// Give back the slot a notice that did not reach `pid` took at `at`.
    fn release(&self, pid: u32, at: f64) {
        let mut delivered = lock(&self.delivered);
        if let Some(sent) = delivered.get_mut(&pid) {
            if let Some(i) = sent.iter().rposition(|t| t.to_bits() == at.to_bits()) {
                sent.remove(i);
            }
            if sent.is_empty() {
                delivered.remove(&pid);
            }
        }
    }

    /// The live join, or a new one.
    async fn joined(&self) -> Result<Arc<Conn>, Error> {
        let mut conn = self.conn.lock().await;
        if let Some(c) = conn.as_ref().filter(|c| !c.closed.load(Ordering::SeqCst)) {
            return Ok(Arc::clone(c));
        }
        *conn = None;
        let joined = tokio::time::timeout(self.timeouts.handshake, self.join())
            .await
            .unwrap_or_else(|_| {
                Err(format!(
                    "no answer within {} s",
                    self.timeouts.handshake.as_secs_f64()
                ))
            })
            .map_err(|why| Error::Unavailable(format!("omp's agent mesh: {why}")))?;
        let joined = Arc::new(joined);
        *conn = Some(Arc::clone(&joined));
        Ok(joined)
    }

    async fn join(&self) -> Result<Conn, String> {
        let state = json!({"t": "state", "state": {
            "project": self.home,
            "sessionFile": null,
            "sessionId": TITLE,
            "cwd": self.home,
            "status": "idle",
            "agents": [],
            "title": TITLE,
        }});
        let mut joined = join_as(&self.dir, std::process::id(), &state).await?;
        // The daemon sends the roster on every attach: read it before the join counts, so the peers read right after
        // a join are the mesh's, not an empty list.
        let roster = Roster::default();
        loop {
            let frame = next_frame(&mut joined.tunnel_lines).await?;
            fold_roster(&mut lock(&roster), &frame);
            if frame.get("t").and_then(Value::as_str) == Some("roster") {
                break;
            }
        }
        let tunnel = Arc::new(tokio::sync::Mutex::new(joined.tunnel));
        let pending = Pending::default();
        let closed = Arc::new(AtomicBool::new(false));
        let reader = tokio::spawn(read_tunnel(
            joined.tunnel_lines,
            Arc::clone(&tunnel),
            Arc::clone(&pending),
            Arc::clone(&roster),
            Arc::clone(&closed),
        ));
        Ok(Conn {
            _control: joined.control,
            tunnel,
            pending,
            roster,
            closed,
            reader,
        })
    }

    /// Every peer on the mesh as it last published itself, by pid (overlordd itself and the peers it publishes for
    /// sessions on other hosts included); `Err` when the mesh cannot be reached.
    pub async fn peers(&self) -> Result<HashMap<u32, MeshPeerFacts>, Error> {
        let conn = self.joined().await?;
        Ok(lock(&conn.roster).clone())
    }

    /// The daemon's directory: what a peer overlordd publishes for another host's session joins too.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    async fn send(&self, pid: u32, body: &str) -> Result<(), Error> {
        let at = self.clock.now();
        self.reserve(pid, at)?;
        let sent = self.deliver(pid, body).await;
        if sent.is_err() {
            self.release(pid, at);
        }
        sent
    }

    /// One send and its receipt: `Ok` once the agent has it.
    async fn deliver(&self, pid: u32, body: &str) -> Result<(), Error> {
        let conn = self.joined().await?;
        let id = format!("s{}", self.seq.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        lock(&conn.pending).insert(id.clone(), tx);
        // The reader marks the join closed before it drops the pending sends: one registered after that would wait out
        // the receipt's timeout.
        if conn.closed.load(Ordering::SeqCst) {
            lock(&conn.pending).remove(&id);
            return Err(Error::Unavailable(
                "omp's agent mesh closed the connection".to_owned(),
            ));
        }
        let frame = json!({"t": "send", "id": id, "toPid": pid, "to": "Main", "from": "Main", "body": body});
        if let Err(e) = write_line(&mut *conn.tunnel.lock().await, &frame).await {
            conn.closed.store(true, Ordering::SeqCst);
            lock(&conn.pending).remove(&id);
            return Err(Error::Unavailable(format!("omp's agent mesh: send: {e}")));
        }
        let receipt = match tokio::time::timeout(self.timeouts.receipt, rx).await {
            Ok(Ok(receipt)) => receipt,
            Ok(Err(_)) => {
                return Err(Error::Unavailable(
                    "omp's agent mesh closed the connection before the receipt".to_owned(),
                ));
            }
            Err(_) => {
                lock(&conn.pending).remove(&id);
                return Err(Error::refused(format!(
                    "omp's agent mesh: no receipt within {} s",
                    self.timeouts.receipt.as_secs_f64()
                )));
            }
        };
        let field = |name: &str| receipt.get(name).and_then(Value::as_str);
        let outcome = field("outcome").unwrap_or_default();
        if DELIVERED.contains(&outcome) {
            return Ok(());
        }
        Err(Error::refused(field("error").map_or_else(
            || format!("omp's agent mesh: receipt {outcome:?}"),
            str::to_owned,
        )))
    }
}

impl Irc for Mesh {
    fn tell<'a>(&'a self, pid: u32, body: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(self.send(pid, body))
    }
    fn subagents(&self) -> BoxFuture<'_, HashMap<u32, usize>> {
        Box::pin(async move {
            let peers = self.peers().await?;
            Ok(peers
                .into_iter()
                .map(|(pid, facts)| (pid, facts.running))
                .collect())
        })
    }
}

/// The tests' irc: records each `(pid, body)` and answers the next scripted result (`Ok` once the script runs out);
/// its `roster` is what `subagents` answers, `None` as a mesh that cannot be reached.
#[derive(Debug, Default)]
pub struct RecordingIrc {
    pub told: Mutex<Vec<(u32, String)>>,
    pub answers: Mutex<VecDeque<Result<(), String>>>,
    pub roster: Mutex<Option<HashMap<u32, usize>>>,
}

impl Irc for RecordingIrc {
    fn tell<'a>(&'a self, pid: u32, body: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            lock(&self.told).push((pid, body.to_owned()));
            match lock(&self.answers).pop_front() {
                Some(Err(why)) => Err(Error::refused(why)),
                _ => Ok(()),
            }
        })
    }
    fn subagents(&self) -> BoxFuture<'_, HashMap<u32, usize>> {
        let roster = lock(&self.roster).clone();
        Box::pin(async move {
            roster.ok_or_else(|| Error::Unavailable("omp's agent mesh: unreachable".to_owned()))
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    #[tokio::test]
    async fn the_recording_irc_keeps_each_notice_and_fails_the_scripted_ones() {
        let irc = RecordingIrc::default();
        lock(&irc.answers).extend([Ok(()), Err("no room".to_owned())]);
        irc.tell(1, "a").await.unwrap();
        let err = irc.tell(2, "b").await.unwrap_err();
        assert_eq!(err.message(), "no room");
        irc.tell(3, "c").await.unwrap();
        assert_eq!(
            *lock(&irc.told),
            [
                (1, "a".to_owned()),
                (2, "b".to_owned()),
                (3, "c".to_owned())
            ]
        );
    }

    #[test]
    fn the_roster_frame_replaces_every_peer_and_counts_only_running_subagents() {
        let mut roster = HashMap::from([(7, with_running(3))]);
        fold_roster(
            &mut roster,
            &json!({"t": "roster", "peers": [
                {"pid": 501, "title": "A", "agents": [
                    {"id": "0-Scan", "status": "running"},
                    {"id": "1-Fix", "status": "running"},
                    {"id": "2-Old", "status": "parked"},
                    {"id": "3-Gone", "status": "aborted"},
                    {"id": "4-Wait", "status": "idle"}
                ]},
                {"pid": 502, "agents": []},
                {"pid": 503},
                {"title": "no pid", "agents": [{"status": "running"}]}
            ]}),
        );
        assert_eq!(
            running(&roster),
            HashMap::from([(501, 2), (502, 0), (503, 0)])
        );
        assert_eq!(roster[&501].title.as_deref(), Some("A"));
        assert_eq!(roster[&502].title, None);
    }

    fn running(roster: &HashMap<u32, MeshPeerFacts>) -> HashMap<u32, usize> {
        roster.iter().map(|(pid, f)| (*pid, f.running)).collect()
    }

    fn with_running(running: usize) -> MeshPeerFacts {
        MeshPeerFacts {
            running,
            ..MeshPeerFacts::default()
        }
    }

    #[test]
    fn a_peer_frame_replaces_that_peer_alone_and_other_frames_leave_the_roster() {
        let mut roster = HashMap::from([(501, with_running(2)), (502, with_running(0))]);
        fold_roster(
            &mut roster,
            &json!({"t": "peer", "peer": {"pid": 502, "agents": [{"status": "running"}]}}),
        );
        fold_roster(&mut roster, &json!({"t": "receipt", "id": "s1"}));
        fold_roster(
            &mut roster,
            &json!({"t": "peer", "peer": {"title": "no pid"}}),
        );
        assert_eq!(running(&roster), HashMap::from([(501, 2), (502, 1)]));
    }
}
