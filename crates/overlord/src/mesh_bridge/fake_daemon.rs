#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! A fake omp daemon holding an agents mesh, as omp 19.6's `daemon/modules/agents.ts` does it: a hello per connection
//! (its `client.pid` names the peer), `open` and `attach` on the `agents` unit, then JSONL frames on the tunnel:
//! `state` (published to the others as `peer`), `send` (handed to the `toPid` peer as `deliver`, its `receipt` handed
//! back to the sender under the sender's id; a pid with no peer is a `failed` receipt), `roster` to everyone on each
//! join and leave. A second tunnel of one pid closes the first. And [`FakeSession`]: an omp session on such a mesh.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::mesh::{Joined, join_as, write_line};

const TOKEN: &str = "fake-daemon-token";

#[derive(Default)]
struct Room {
    peers: HashMap<u32, (u64, UnboundedSender<Value>, Option<Value>)>,
    /// The `deliver`s waiting for their receipt: daemon id → (origin pid, origin id).
    inflight: HashMap<String, (u32, Value)>,
    next: u64,
}

impl Room {
    fn roster(&self) {
        let peers: Vec<Value> = self
            .peers
            .values()
            .filter_map(|(_, _, peer)| peer.clone())
            .collect();
        for (_, tx, _) in self.peers.values() {
            let _ = tx.send(json!({"t": "roster", "peers": peers}));
        }
    }
}

/// A fake daemon serving `<dir>/daemon.sock`, its token in `<dir>/token`.
pub struct FakeDaemon {
    pub dir: PathBuf,
    _tmp: tempfile::TempDir,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl FakeDaemon {
    pub fn start() -> FakeDaemon {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        std::fs::write(dir.join("token"), TOKEN).unwrap();
        let listener = UnixListener::bind(dir.join("daemon.sock")).unwrap();
        let room = Arc::new(Mutex::new(Room::default()));
        let server = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(connection(stream, Arc::clone(&room)));
            }
        });
        FakeDaemon {
            dir,
            _tmp: tmp,
            server,
        }
    }
}

async fn send_line(w: &mut OwnedWriteHalf, v: &Value) {
    let _ = w.write_all(format!("{v}\n").as_bytes()).await;
}

async fn connection(stream: tokio::net::UnixStream, room: Arc<Mutex<Room>>) {
    let (r, mut w) = stream.into_split();
    let mut lines = BufReader::new(r).lines();
    let Ok(Some(hello)) = lines.next_line().await else {
        return;
    };
    let hello: Value = serde_json::from_str(&hello).unwrap();
    if hello["token"] != TOKEN {
        send_line(&mut w, &json!({"error": "Daemon authentication failed"})).await;
        return;
    }
    let pid = u32::try_from(hello["client"]["pid"].as_u64().unwrap()).unwrap();
    send_line(
        &mut w,
        &json!({"v": 1, "daemon": {"pid": 1}, "caps": {"agents": 3}}),
    )
    .await;
    while let Ok(Some(line)) = lines.next_line().await {
        let req: Value = serde_json::from_str(&line).unwrap();
        match req["op"].as_str() {
            Some("open") => {
                send_line(
                    &mut w,
                    &json!({"id": req["id"], "ok": true, "result": {"unit": {"id": "agents-room"}}}),
                )
                .await;
            }
            Some("attach") => {
                send_line(
                    &mut w,
                    &json!({"id": req["id"], "ok": true, "result": {"unit": {"id": "agents-room"}}}),
                )
                .await;
                tunnel(pid, lines, w, room).await;
                return;
            }
            _ => {
                send_line(
                    &mut w,
                    &json!({"id": req["id"], "ok": false, "error": "unknown op"}),
                )
                .await;
            }
        }
    }
}

async fn tunnel(
    pid: u32,
    mut lines: tokio::io::Lines<BufReader<tokio::net::unix::OwnedReadHalf>>,
    mut w: OwnedWriteHalf,
    room: Arc<Mutex<Room>>,
) {
    let (tx, mut rx) = unbounded_channel::<Value>();
    let generation = {
        let mut room = room.lock().unwrap();
        room.next += 1;
        let generation = room.next;
        room.peers.insert(pid, (generation, tx, None));
        room.roster();
        generation
    };
    let writer = tokio::spawn(async move {
        while let Some(v) = rx.recv().await {
            send_line(&mut w, &v).await;
        }
    });
    while let Ok(Some(line)) = lines.next_line().await {
        let frame: Value = serde_json::from_str(&line).unwrap();
        let mut room = room.lock().unwrap();
        if room.peers.get(&pid).map(|p| p.0) != Some(generation) {
            break;
        }
        match frame["t"].as_str() {
            Some("state") => {
                let mut peer = frame["state"].clone();
                peer["pid"] = json!(pid);
                room.peers.get_mut(&pid).unwrap().2 = Some(peer.clone());
                for (other, (_, tx, _)) in &room.peers {
                    if *other != pid {
                        let _ = tx.send(json!({"t": "peer", "peer": peer}));
                    }
                }
            }
            Some("send") => {
                let to = u32::try_from(frame["toPid"].as_u64().unwrap()).unwrap();
                let own = room.peers[&pid].1.clone();
                let Some((_, target, _)) = room.peers.get(&to) else {
                    let _ = own.send(json!({"t": "receipt", "id": frame["id"], "receipt": {
                        "to": frame["to"], "outcome": "failed", "error": format!("No live omp instance with pid {to}.")}}));
                    continue;
                };
                let target = target.clone();
                room.next += 1;
                let id = format!("d{}", room.next);
                room.inflight.insert(id.clone(), (pid, frame["id"].clone()));
                let mut deliver = json!({"t": "deliver", "id": id, "fromPid": pid, "from": frame["from"],
                    "to": frame["to"], "body": frame["body"]});
                if frame["progress"] == true {
                    deliver["progress"] = json!(true);
                }
                let _ = target.send(deliver);
            }
            Some("receipt") => {
                let id = frame["id"].as_str().unwrap_or_default().to_owned();
                if let Some((origin, origin_id)) = room.inflight.remove(&id)
                    && let Some((_, tx, _)) = room.peers.get(&origin)
                {
                    let _ = tx.send(
                        json!({"t": "receipt", "id": origin_id, "receipt": frame["receipt"]}),
                    );
                }
            }
            _ => {}
        }
    }
    writer.abort();
    let mut room = room.lock().unwrap();
    if room.peers.get(&pid).map(|p| p.0) == Some(generation) {
        room.peers.remove(&pid);
        room.roster();
    }
}

/// A message an omp session received: who it came from as the session reads it (the sender's title, `/<id>` for a
/// subagent), the sender's pid, and its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub from_label: String,
    pub from_pid: u32,
    pub body: String,
}

/// An omp session on a fake daemon's mesh, titled `name`: it answers every `deliver` `injected` and keeps it, labelled
/// as omp labels it (its sender's published title), and sends with [`FakeSession::write`].
pub struct FakeSession {
    tunnel: Arc<tokio::sync::Mutex<OwnedWriteHalf>>,
    roster: Arc<Mutex<HashMap<u32, Value>>>,
    receipts: Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<Value>>>>,
    received: tokio::sync::Mutex<UnboundedReceiver<Received>>,
    _control: (
        tokio::io::Lines<BufReader<tokio::net::unix::OwnedReadHalf>>,
        OwnedWriteHalf,
    ),
    reader: tokio::task::JoinHandle<()>,
    seq: Mutex<u64>,
}

impl Drop for FakeSession {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl FakeSession {
    pub async fn join(dir: &Path, pid: u32, name: &str, cwd: &str) -> FakeSession {
        let state = json!({"t": "state", "state": {"project": cwd, "sessionFile": null, "sessionId": name,
            "cwd": cwd, "status": "idle", "agents": [], "title": name}});
        let Joined {
            control,
            tunnel_lines: lines,
            tunnel,
        } = join_as(dir, pid, &state).await.unwrap();
        let tunnel = Arc::new(tokio::sync::Mutex::new(tunnel));
        let roster: Arc<Mutex<HashMap<u32, Value>>> = Arc::default();
        let receipts: Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<Value>>>> =
            Arc::default();
        let (tx, rx) = unbounded_channel();
        let reader = tokio::spawn(read_session(
            lines,
            Arc::clone(&tunnel),
            Arc::clone(&roster),
            Arc::clone(&receipts),
            tx,
        ));
        FakeSession {
            tunnel,
            roster,
            receipts,
            received: tokio::sync::Mutex::new(rx),
            _control: control,
            reader,
            seq: Mutex::new(0),
        }
    }

    /// The pid of the peer titled `title`, as this session's roster says.
    pub fn pid_of(&self, title: &str) -> Option<u32> {
        self.roster
            .lock()
            .unwrap()
            .iter()
            .find(|(_, p)| p["title"] == title)
            .map(|(pid, _)| *pid)
    }

    /// `write agent://<pid>` from this session's main agent: the receipt.
    pub async fn write(&self, pid: u32, body: &str) -> Value {
        let id = {
            let mut seq = self.seq.lock().unwrap();
            *seq += 1;
            format!("w{seq}")
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.receipts.lock().unwrap().insert(id.clone(), tx);
        let frame = json!({"t": "send", "id": id, "toPid": pid, "to": "Main", "from": "Main", "body": body});
        write_line(&mut *self.tunnel.lock().await, &frame)
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), rx)
            .await
            .expect("a receipt")
            .unwrap()
    }

    /// The next message this session receives.
    pub async fn received(&self) -> Received {
        let mut rx = self.received.lock().await;
        tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
            .await
            .expect("a message")
            .unwrap()
    }
}

async fn read_session(
    mut lines: tokio::io::Lines<BufReader<tokio::net::unix::OwnedReadHalf>>,
    tunnel: Arc<tokio::sync::Mutex<OwnedWriteHalf>>,
    roster: Arc<Mutex<HashMap<u32, Value>>>,
    receipts: Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<Value>>>>,
    received: UnboundedSender<Received>,
) {
    while let Ok(Some(line)) = lines.next_line().await {
        let frame: Value = serde_json::from_str(&line).unwrap();
        match frame["t"].as_str() {
            Some("roster") => {
                let mut roster = roster.lock().unwrap();
                roster.clear();
                for peer in frame["peers"].as_array().unwrap() {
                    roster.insert(
                        u32::try_from(peer["pid"].as_u64().unwrap()).unwrap(),
                        peer.clone(),
                    );
                }
            }
            Some("peer") => {
                let peer = &frame["peer"];
                roster.lock().unwrap().insert(
                    u32::try_from(peer["pid"].as_u64().unwrap()).unwrap(),
                    peer.clone(),
                );
            }
            Some("receipt") => {
                let tx = receipts
                    .lock()
                    .unwrap()
                    .remove(frame["id"].as_str().unwrap_or_default());
                if let Some(tx) = tx {
                    let _ = tx.send(frame["receipt"].clone());
                }
            }
            Some("deliver") => {
                let from_pid = u32::try_from(frame["fromPid"].as_u64().unwrap()).unwrap();
                let title = roster
                    .lock()
                    .unwrap()
                    .get(&from_pid)
                    .and_then(|p| p["title"].as_str().map(str::to_owned));
                let from_label = match (title, frame["from"].as_str()) {
                    (Some(t), Some("Main") | None) => t,
                    (Some(t), Some(id)) => format!("{t}/{id}"),
                    (None, _) => from_pid.to_string(),
                };
                let _ = received.send(Received {
                    from_label,
                    from_pid,
                    body: frame["body"].as_str().unwrap_or_default().to_owned(),
                });
                let reply = json!({"t": "receipt", "id": frame["id"], "receipt": {"to": frame["to"], "outcome": "injected"}});
                write_line(&mut *tunnel.lock().await, &reply).await.unwrap();
            }
            _ => {}
        }
    }
}
