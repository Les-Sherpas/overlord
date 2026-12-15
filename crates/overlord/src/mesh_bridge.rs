//! omp's agent mesh across hosts. Each host's omp daemon holds its own mesh (a Unix socket), so a session on a node
//! and one on the central are on two meshes that never meet. Each host's overlordd bridges them: it joins its own mesh
//! as one peer per session that runs on another host (a proxy, titled with that session's name, on a pid no process
//! of the host can have: [`PROXY_PID_FLOOR`]), so `agent://peers?all` lists it beside the host's own sessions and
//! `write agent://<pid>` reaches it as any peer.
//!
//! - A message a local session writes to a proxy reaches overlordd as the daemon's `deliver` on that proxy's tunnel:
//!   overlordd names its sender (the title its omp publishes), hands it to its [`IrcRoute`] as an `irc`
//!   ([`IrcBody`]) and answers the daemon's receipt with the [`IrcResultBody`] that comes back.
//! - An `irc` from another host ([`MeshBridge::deliver`]) is sent on this mesh from the sender's proxy (made on the
//!   spot when the bridge holds none yet), to the local session whose title is the `irc`'s `to`: the receiver reads it
//!   from `agent://<proxy pid>`, labelled with the sender's name, and its reply goes back the same way.
//!
//! Which sessions run elsewhere is the route's to say ([`MeshBridge::publish`]): the central from its nodes' `load`s,
//! a node from the central's `peers` frame (`crate::node::mesh_relay`). A proxy whose join the daemon dropped (a
//! restart) is joined again at the next [`MeshBridge::reconcile`].

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use overlord_core::Clock;
use overlord_node_proto::{IrcBody, IrcResultBody, MeshPeer};
use serde_json::{Value, json};
use tokio::io::{BufReader, Lines};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::locks::lock;
use crate::mesh::{DELIVERED, Mesh, MeshPeerFacts, Pending, TITLE, join_as, write_line};

/// The lowest pid a proxy takes: above every pid a host hands out (Linux's `pid_max` tops at 2^22, macOS's at
/// 99 999), so a proxy never takes a real omp's place on the mesh, which keys its peers by pid.
pub const PROXY_PID_FLOOR: u32 = 4_200_000_000;
/// How long a message to another host's session may take, its receipt included: under the 30 s the omp daemon waits
/// for a `deliver`'s receipt before it fails the send.
pub const CARRY_WITHIN: Duration = Duration::from_secs(25);
/// How long the receiving host waits for its own mesh's receipt: inside [`CARRY_WITHIN`], so the answer still travels
/// back in time.
pub const DELIVER_WITHIN: Duration = Duration::from_secs(20);
/// How long a proxy's join of the local mesh may take: the message "no answer within 5 s" names it.
const JOIN_WITHIN: Duration = Duration::from_secs(5);
/// How long a proxy made for an incoming message's sender stays when the route names no such session (yet): the
/// receiver's reply goes to it.
const MADE_FOR_A_MESSAGE_KEEP_S: f64 = 300.0;

/// A future answering an [`IrcBody`]: never an error, a failure is a receipt `failed` with its reason.
pub type IrcFuture<'a> = Pin<Box<dyn Future<Output = IrcResultBody> + Send + 'a>>;

/// Where a host's overlordd sends a local session's message to a session on another host: over the node link.
pub trait IrcRoute: Send + Sync + fmt::Debug {
    fn carry(&self, irc: IrcBody) -> IrcFuture<'_>;
}

/// The receipt of a message that was not delivered, and why.
pub fn failed(request: &str, why: impl Into<String>) -> IrcResultBody {
    IrcResultBody {
        request: request.to_owned(),
        outcome: "failed".to_owned(),
        error: Some(why.into()),
    }
}

/// Whether a receipt's outcome says the receiving agent has the message.
pub fn delivered(result: &IrcResultBody) -> bool {
    DELIVERED.contains(&result.outcome.as_str())
}

/// A fresh id for one message.
pub fn new_request(seq: u64) -> String {
    let random = crate::digest::random_bytes(8).unwrap_or_default();
    format!("{}-{seq}", crate::digest::hex(&random))
}

/// The pid `name`'s proxy takes: a stable hash of the name over [`PROXY_PID_FLOOR`]..=`u32::MAX`, the next free one
/// when `taken` holds it.
pub fn proxy_pid(name: &str, taken: impl Fn(u32) -> bool) -> u32 {
    let span = u64::from(u32::MAX - PROXY_PID_FLOOR) + 1;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let mut offset = hash % span;
    for _ in 0..span {
        let pid = PROXY_PID_FLOOR.saturating_add(u32::try_from(offset).unwrap_or_default());
        if !taken(pid) {
            return pid;
        }
        offset = (offset + 1) % span;
    }
    PROXY_PID_FLOOR
}

/// The sessions of this host on its mesh, by name, from the mesh's peers: every titled peer but overlordd itself and
/// the proxies of sessions elsewhere. Sorted by name, one per name (the lowest pid when two omps share one).
pub fn local_peers<S: std::hash::BuildHasher>(
    peers: &HashMap<u32, MeshPeerFacts, S>,
    own_pid: u32,
) -> Vec<(u32, MeshPeer)> {
    let mut by_name: BTreeMap<String, (u32, MeshPeer)> = BTreeMap::new();
    for (pid, facts) in peers {
        let Some(title) = facts.title.as_deref() else {
            continue;
        };
        if *pid >= PROXY_PID_FLOOR || *pid == own_pid || title == TITLE {
            continue;
        }
        let peer = MeshPeer {
            name: title.to_owned(),
            cwd: facts.cwd.clone(),
            status: facts.status.clone(),
        };
        match by_name.get(title) {
            Some((held, _)) if held <= pid => {}
            _ => {
                by_name.insert(title.to_owned(), (*pid, peer));
            }
        }
    }
    by_name.into_values().collect()
}

/// The `state` frame a proxy publishes: the session's name as its title and its session id, its directory as its
/// project and cwd.
fn proxy_state(peer: &MeshPeer) -> Value {
    json!({"t": "state", "state": {
        "project": peer.cwd,
        "sessionFile": null,
        "sessionId": peer.name,
        "cwd": peer.cwd,
        "status": peer.status,
        "agents": [],
        "title": peer.name,
    }})
}

/// One proxy's join.
#[derive(Debug)]
struct ProxyConn {
    _control: (Lines<BufReader<OwnedReadHalf>>, OwnedWriteHalf),
    tunnel: Arc<tokio::sync::Mutex<OwnedWriteHalf>>,
    pending: Pending,
    closed: Arc<AtomicBool>,
    reader: JoinHandle<()>,
}

impl Drop for ProxyConn {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

/// What a send through a proxy needs: its tunnel, its pending sends and its closed flag.
type ProxyHandles = (
    Arc<tokio::sync::Mutex<OwnedWriteHalf>>,
    Pending,
    Arc<AtomicBool>,
);

/// One send waiting on its receipt in a proxy's [`Pending`]: removed when dropped, so every exit of
/// [`MeshBridge::deliver`] leaves the map as it found it (a receipt already took it out: removing is then a no-op).
struct PendingEntry<'a> {
    pending: &'a Pending,
    id: String,
}

impl<'a> PendingEntry<'a> {
    fn insert(pending: &'a Pending, id: String, tx: oneshot::Sender<Value>) -> PendingEntry<'a> {
        lock(pending).insert(id.clone(), tx);
        PendingEntry { pending, id }
    }
}

impl Drop for PendingEntry<'_> {
    fn drop(&mut self) {
        lock(self.pending).remove(&self.id);
    }
}

/// A session of another host, as this mesh sees it.
#[derive(Debug)]
struct Proxy {
    peer: MeshPeer,
    pid: u32,
    /// Kept past the route's list until then (epoch seconds): a proxy made for an incoming message's sender. 0 for one
    /// the route names.
    keep_until: f64,
    conn: ProxyConn,
}

/// One host's bridge of its omp mesh to the other hosts'.
#[derive(Debug)]
pub struct MeshBridge {
    mesh: Arc<Mesh>,
    clock: Arc<dyn Clock>,
    route: OnceLock<Arc<dyn IrcRoute>>,
    proxies: tokio::sync::Mutex<BTreeMap<String, Proxy>>,
    /// The sessions elsewhere the route last named.
    wanted: Mutex<Vec<MeshPeer>>,
    /// This host's sessions, as [`MeshBridge::refresh_local`] last read them.
    local: Mutex<Vec<MeshPeer>>,
    seq: AtomicU64,
    /// Ourselves, for the proxies' readers.
    this: Weak<MeshBridge>,
}

impl MeshBridge {
    pub fn new(mesh: Arc<Mesh>, clock: Arc<dyn Clock>) -> Arc<MeshBridge> {
        Arc::new_cyclic(|this| MeshBridge {
            mesh,
            clock,
            route: OnceLock::new(),
            proxies: tokio::sync::Mutex::new(BTreeMap::new()),
            wanted: Mutex::new(Vec::new()),
            local: Mutex::new(Vec::new()),
            seq: AtomicU64::new(0),
            this: this.clone(),
        })
    }

    /// Where a local session's message to a proxy goes. Set once; a second is ignored.
    pub fn set_route(&self, route: Arc<dyn IrcRoute>) {
        let _ = self.route.set(route);
    }

    fn next_request(&self) -> String {
        new_request(self.seq.fetch_add(1, Ordering::Relaxed))
    }

    /// Read this host's sessions off its mesh: whether they changed since the last read. A mesh that cannot be read
    /// changes nothing.
    pub async fn refresh_local(&self) -> bool {
        let Ok(peers) = self.mesh.peers().await else {
            return false;
        };
        let now: Vec<MeshPeer> = local_peers(&peers, std::process::id())
            .into_iter()
            .map(|(_, peer)| peer)
            .collect();
        let mut local = lock(&self.local);
        if *local == now {
            return false;
        }
        *local = now;
        true
    }

    /// This host's sessions, as last read.
    pub fn local(&self) -> Vec<MeshPeer> {
        lock(&self.local).clone()
    }

    /// The sessions elsewhere, as the route last named them.
    pub fn wanted(&self) -> Vec<MeshPeer> {
        lock(&self.wanted).clone()
    }

    /// The sessions that run elsewhere now, by the route: proxies joined for the new ones, updated for the changed,
    /// left for the gone (once a proxy made for a message's sender has outlived its keep).
    pub async fn publish(&self, peers: Vec<MeshPeer>) {
        *lock(&self.wanted) = peers;
        self.reconcile().await;
    }

    /// Bring the proxies to the route's last list: a proxy the daemon dropped is joined again.
    pub async fn reconcile(&self) {
        let wanted = self.wanted();
        let now = self.clock.now();
        let mut proxies = self.proxies.lock().await;
        proxies
            .retain(|name, proxy| wanted.iter().any(|p| &p.name == name) || proxy.keep_until > now);
        for peer in wanted {
            let open = proxies
                .get(&peer.name)
                .is_some_and(|p| !p.conn.closed.load(Ordering::SeqCst));
            if open {
                if let Some(proxy) = proxies.get_mut(&peer.name) {
                    proxy.keep_until = 0.0;
                    if proxy.peer != peer {
                        let state = proxy_state(&peer);
                        let written =
                            write_line(&mut *proxy.conn.tunnel.lock().await, &state).await;
                        if written.is_ok() {
                            proxy.peer = peer;
                        } else {
                            proxy.conn.closed.store(true, Ordering::SeqCst);
                        }
                    }
                }
                continue;
            }
            proxies.remove(&peer.name);
            if let Err(why) = self.join(&mut proxies, peer.clone(), 0.0).await {
                tracing::debug!("mesh bridge: {} not joined: {why}", peer.name);
            }
        }
    }

    /// Join the mesh as `peer`'s proxy, kept in `proxies`.
    async fn join(
        &self,
        proxies: &mut BTreeMap<String, Proxy>,
        peer: MeshPeer,
        keep_until: f64,
    ) -> Result<u32, String> {
        let pid = proxy_pid(&peer.name, |pid| {
            proxies
                .values()
                .any(|p| p.pid == pid && p.peer.name != peer.name)
        });
        let joined = tokio::time::timeout(
            JOIN_WITHIN,
            join_as(self.mesh.dir(), pid, &proxy_state(&peer)),
        )
        .await
        .unwrap_or_else(|_| Err("no answer within 5 s".to_owned()))?;
        let tunnel = Arc::new(tokio::sync::Mutex::new(joined.tunnel));
        let pending = Pending::default();
        let closed = Arc::new(AtomicBool::new(false));
        let reader = tokio::spawn(read_proxy(
            joined.tunnel_lines,
            peer.name.clone(),
            self.this.clone(),
            Arc::clone(&tunnel),
            Arc::clone(&pending),
            Arc::clone(&closed),
        ));
        proxies.insert(
            peer.name.clone(),
            Proxy {
                peer,
                pid,
                keep_until,
                conn: ProxyConn {
                    _control: joined.control,
                    tunnel,
                    pending,
                    closed,
                    reader,
                },
            },
        );
        Ok(pid)
    }

    /// A session of this host's message to `to`, a session elsewhere, as the daemon delivered it to `to`'s proxy:
    /// carried by the route, its receipt the daemon's answer.
    async fn outgoing(&self, to: &str, frame: &Value) -> Value {
        let text = |name: &str| frame.get(name).and_then(Value::as_str).unwrap_or_default();
        let request = self.next_request();
        let result = 'result: {
            let Some(from_pid) = frame
                .get("fromPid")
                .and_then(Value::as_u64)
                .and_then(|p| u32::try_from(p).ok())
            else {
                break 'result failed(&request, "the daemon named no sender");
            };
            if from_pid >= PROXY_PID_FLOOR {
                break 'result failed(
                    &request,
                    "a message from another host's session is carried once: it does not go on to a third",
                );
            }
            let from = match self.mesh.peers().await {
                Ok(peers) => peers.get(&from_pid).and_then(|f| f.title.clone()),
                Err(e) => break 'result failed(&request, e.message().to_owned()),
            };
            let Some(from) = from else {
                break 'result failed(
                    &request,
                    format!(
                        "omp {from_pid} publishes no name on the mesh: only an Overlord session's message goes to another host"
                    ),
                );
            };
            let Some(route) = self.route.get() else {
                break 'result failed(&request, "overlordd carries no message to another host yet");
            };
            let agent = |name: &str| {
                let agent = text(name);
                if agent.is_empty() { "Main" } else { agent }.to_owned()
            };
            let irc = IrcBody {
                request: request.clone(),
                from,
                from_agent: agent("from"),
                to: to.to_owned(),
                to_agent: agent("to"),
                body: text("body").to_owned(),
                progress: frame.get("progress").and_then(Value::as_bool) == Some(true),
            };
            match tokio::time::timeout(CARRY_WITHIN, route.carry(irc)).await {
                Ok(result) => result,
                Err(_) => failed(
                    &request,
                    format!(
                        "no receipt from {to}'s host within {} s",
                        CARRY_WITHIN.as_secs()
                    ),
                ),
            }
        };
        json!({"to": frame.get("to"), "outcome": result.outcome, "error": result.error})
    }

    /// Whether a session named `name` runs on this host's mesh now.
    pub async fn is_local(&self, name: &str) -> bool {
        self.mesh.peers().await.is_ok_and(|peers| {
            local_peers(&peers, std::process::id())
                .iter()
                .any(|(_, p)| p.name == name)
        })
    }

    /// The open proxy of `from`, a session on another host, joined now when it has none or its tunnel closed: its
    /// tunnel, its pending sends and its closed flag. `Err` is the reason [`MeshBridge::deliver`] fails with.
    async fn ensure_proxy(&self, from: &str) -> Result<ProxyHandles, String> {
        let mut proxies = self.proxies.lock().await;
        let open = proxies
            .get(from)
            .is_some_and(|p| !p.conn.closed.load(Ordering::SeqCst));
        if !open {
            proxies.remove(from);
            let peer = MeshPeer {
                name: from.to_owned(),
                cwd: String::new(),
                status: "idle".to_owned(),
            };
            let keep = self.clock.now() + MADE_FOR_A_MESSAGE_KEEP_S;
            if let Err(why) = self.join(&mut proxies, peer, keep).await {
                return Err(format!("{from} could not join this host's mesh: {why}"));
            }
        }
        let Some(proxy) = proxies.get(from) else {
            return Err("the sender's proxy left the mesh".to_owned());
        };
        Ok((
            Arc::clone(&proxy.conn.tunnel),
            Arc::clone(&proxy.conn.pending),
            Arc::clone(&proxy.conn.closed),
        ))
    }

    /// Deliver `irc`, a message from a session on another host, to the session of this host it names: from the
    /// sender's proxy, so the receiver reads it as the sender's and answers it there.
    pub async fn deliver(&self, irc: IrcBody) -> IrcResultBody {
        let peers = match self.mesh.peers().await {
            Ok(peers) => peers,
            Err(e) => return failed(&irc.request, e.message().to_owned()),
        };
        let Some(pid) = local_peers(&peers, std::process::id())
            .into_iter()
            .find(|(_, p)| p.name == irc.to)
            .map(|(pid, _)| pid)
        else {
            return failed(
                &irc.request,
                format!("no session named {} is on this host's mesh", irc.to),
            );
        };
        let (tunnel, pending, closed) = match self.ensure_proxy(&irc.from).await {
            Ok(handles) => handles,
            Err(why) => return failed(&irc.request, why),
        };
        let id = format!("b{}", self.seq.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        let _waiting = PendingEntry::insert(&pending, id.clone(), tx);
        if closed.load(Ordering::SeqCst) {
            return failed(&irc.request, "the sender's proxy left the mesh");
        }
        let mut frame = json!({
            "t": "send", "id": id, "toPid": pid, "to": irc.to_agent, "from": irc.from_agent, "body": irc.body,
        });
        if irc.progress
            && let Some(fields) = frame.as_object_mut()
        {
            fields.insert("progress".to_owned(), Value::Bool(true));
        }
        if let Err(e) = write_line(&mut *tunnel.lock().await, &frame).await {
            closed.store(true, Ordering::SeqCst);
            return failed(&irc.request, format!("this host's mesh: send: {e}"));
        }
        let receipt = match tokio::time::timeout(DELIVER_WITHIN, rx).await {
            Ok(Ok(receipt)) => receipt,
            Ok(Err(_)) => {
                return failed(&irc.request, "this host's mesh closed before the receipt");
            }
            Err(_) => {
                return failed(
                    &irc.request,
                    format!(
                        "this host's mesh gave no receipt within {} s",
                        DELIVER_WITHIN.as_secs()
                    ),
                );
            }
        };
        let field = |name: &str| receipt.get(name).and_then(Value::as_str);
        IrcResultBody {
            request: irc.request,
            outcome: field("outcome").unwrap_or("failed").to_owned(),
            error: field("error").map(str::to_owned),
        }
    }

    /// The pid of `name`'s proxy, when this bridge holds one.
    #[cfg(test)]
    pub async fn proxy_of(&self, name: &str) -> Option<u32> {
        self.proxies.lock().await.get(name).map(|p| p.pid)
    }
}

/// A proxy's tunnel until it closes: receipts go to the bridge's sends from it, each `deliver` (a local session's
/// message to the session it stands for) is carried by the route and answered with its receipt.
async fn read_proxy(
    mut lines: Lines<BufReader<OwnedReadHalf>>,
    name: String,
    bridge: Weak<MeshBridge>,
    tunnel: Arc<tokio::sync::Mutex<OwnedWriteHalf>>,
    pending: Pending,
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
                let Some(bridge) = bridge.upgrade() else {
                    break;
                };
                let (tunnel, name) = (Arc::clone(&tunnel), name.clone());
                tokio::spawn(async move {
                    let receipt = bridge.outgoing(&name, &frame).await;
                    let reply = json!({"t": "receipt", "id": frame.get("id"), "receipt": receipt});
                    let _ = write_line(&mut *tunnel.lock().await, &reply).await;
                });
            }
            _ => {}
        }
    }
    closed.store(true, Ordering::SeqCst);
    lock(&pending).clear();
}

#[cfg(test)]
pub(crate) mod fake_daemon;

#[cfg(test)]
mod tests;
