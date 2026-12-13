//! `overlord daemon --node <central-url>`: overlordd as a node of a central (docs/design/distributed-overlord,
//! README section 3). No API, no board, no loops of its own: the node keeps its uplink to the central up and runs the
//! sessions the central sends it on its own session host. The central is the one `node join` enrolled this machine
//! with.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use overlord_core::clock::SystemClock;
use overlord_core::state::StateDir;
use overlord_core::{Clock, Env, Error};
use overlord_node_proto::Frame;

use super::host::{HostProbe, RunningSessions};
use super::identity::NodeIdentity;
use super::session::NodeSessions;
use super::uplink::{Uplink, UplinkConfig, WsDial};
use crate::rpc::hosting::{Hosting, HostingOptions};

/// Where a node keeps its replicas: `OVERLORD_NODE_HOME`, else `~/.overlord/home` (decision D5's layout, the same
/// relative paths as the central's).
pub fn node_home(env: &Env) -> Result<PathBuf, Error> {
    if let Some(home) = env.get("OVERLORD_NODE_HOME").filter(|h| !h.is_empty()) {
        return Ok(PathBuf::from(home));
    }
    let home = env.get("HOME").filter(|h| !h.is_empty()).ok_or_else(|| {
        Error::refused(
            "neither OVERLORD_NODE_HOME nor HOME is set: the node has no home for its replicas",
        )
    })?;
    Ok(PathBuf::from(home).join(".overlord").join("home"))
}

/// The identity of this state dir, refused when it enrolled with another central than `central`.
pub fn identity_for(env: &Env, central: &str) -> Result<NodeIdentity, Error> {
    let identity = NodeIdentity::load(&StateDir::resolve(env)?.node_identity_file())?;
    if identity.central() != central.trim_end_matches('/') {
        return Err(Error::refused(format!(
            "this machine enrolled as a node of {}, not {central}: `overlord daemon --node {}`",
            identity.central(),
            identity.central()
        )));
    }
    Ok(identity)
}

/// How often the node reads its sessions' statuses and reports those that changed.
pub const POLL_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// Where the node's frames from the central come from: its uplink, a channel in a test.
pub trait FrameSource: Send + 'static {
    /// The next frame; `None` once there will be no more.
    fn next_frame(&mut self) -> impl Future<Output = Option<Frame>> + Send;
}

impl FrameSource for Uplink {
    fn next_frame(&mut self) -> impl Future<Output = Option<Frame>> + Send {
        self.recv()
    }
}

/// Run the node until SIGTERM or SIGINT: its session host (its own children, in its own state dir, resumed at its
/// start and stopped, kept, at its end) runs the central's frames ([`NodeSessions`]).
pub async fn main(env: Env, central: &str) -> Result<(), Error> {
    // Two TLS providers are built in; the uplink's client takes this one.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let identity = identity_for(&env, central)?;
    let home = node_home(&env)?;
    std::fs::create_dir_all(&home)?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let config = UplinkConfig::new(identity.uplink_url()?);
    let central = identity.central().to_owned();
    tracing::info!(
        "overlordd: node {} of {}, home {}",
        identity.node().0,
        identity.central(),
        home.display()
    );
    let hosting = Hosting::load(HostingOptions::for_node(&env)?).await?;
    let sessions: Arc<OnceLock<Arc<NodeSessions>>> = Arc::default();
    let running: RunningSessions = {
        let sessions = Arc::clone(&sessions);
        Arc::new(move || sessions.get().map_or_else(Vec::new, |s| s.running()))
    };
    let probe = HostProbe::new(env.clone(), home.clone(), running);
    let uplink = Uplink::connect(
        config,
        Arc::new(identity),
        Arc::new(WsDial::new(Arc::clone(&clock))),
        Arc::new(probe),
        Arc::clone(&clock),
    );
    let node = NodeSessions::new(
        Arc::clone(&hosting.rpc),
        home,
        &central,
        Arc::new(uplink.sender()),
        Arc::clone(&clock),
    );
    let _ = sessions.set(Arc::clone(&node));
    hosting.resume();
    serve(node, uplink, crate::daemon::signals()?, clock.as_ref()).await;
    hosting.close().await;
    tracing::info!("overlordd: node stopped");
    Ok(())
}

/// Run `node` until `stop`: the central's frames from `frames`, one after the other in their order, in a task of their
/// own, and the sessions' statuses read every [`POLL_EVERY`] beside it, so a frame slow to run (a spawn whose child is
/// slow to start) holds neither the poll nor the stop. At `stop`, a frame still running is dropped where it stands,
/// and the uplink with it: the session host's close then stops what it started. Ends too when `frames` does.
pub async fn serve(
    node: Arc<NodeSessions>,
    mut frames: impl FrameSource,
    stop: impl Future<Output = ()>,
    clock: &dyn Clock,
) {
    let mut handling = {
        let node = Arc::clone(&node);
        tokio::spawn(async move {
            while let Some(frame) = frames.next_frame().await {
                node.handle(frame).await;
            }
        })
    };
    let polling = async {
        loop {
            clock.sleep(POLL_EVERY).await;
            node.poll().await;
        }
    };
    tokio::select! {
        () = stop => {}
        _ = &mut handling => {}
        _ = polling => {}
    }
    handling.abort();
}

#[cfg(test)]
mod tests;
