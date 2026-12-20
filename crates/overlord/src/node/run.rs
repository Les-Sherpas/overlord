//! `overlord daemon --node <central-url>`: overlordd as a node of a central (docs/design/distributed-overlord,
//! README section 3). No API, no board, no loops of its own: the node keeps its uplink to the central up and runs the
//! sessions the central sends it on its own session host. The central is the one `node join` enrolled this machine
//! with; its omp calls models through the central's Mimic hub alone, with the node's own hub key ([`mimic_config`]).
//! Its vault ([`super::node_vault`]) probes what it can grant beside it, and signs every grant out when it stops.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use overlord_core::clock::SystemClock;
use overlord_core::exec::RealExec;
use overlord_core::state::StateDir;
use overlord_core::{Clock, Env, Error};
use overlord_node_proto::{Body, Frame};

use super::follow::{self, Follow, FollowConfig, Install, Quiesce, Started};
use super::host::{HostProbe, MeshPeersFacts, RunningSessions, UpgradeFacts, VaultFacts};
use super::identity::NodeIdentity;
use super::local_approval::NodeLocal;
use super::mesh_relay::NodeMeshRelay;
use super::node_vault::{self, NodeVault, VaultConfig};
use super::session::{NodeSessions, NodeSessionsConfig};
use super::uplink::Probe as _;
use super::uplink::{Uplink, UplinkConfig, WsDial};
use crate::build::RELEASE;
use crate::mesh_bridge::MeshBridge;
use crate::mimic::config::{self as mimic_settings, MimicConfig};
use crate::mimic::sync::{Outcome, SYNC_EVERY, sync_with};
use crate::rpc::hosting::{Hosting, HostingOptions};
use crate::rpc::supervisor::QUIET_BOUND;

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

/// The node's Mimic: the central's hub its identity names, with the hub key its enrollment wrote to
/// `<state>/mimic-key`. Whatever `mimic.url` says on this machine, the node's `models.yml` is written from this alone.
pub fn mimic_config(env: &Env, identity: &NodeIdentity) -> Result<MimicConfig, Error> {
    let url = identity.mimic_url()?.to_owned();
    let key = mimic_settings::key(env)?.ok_or_else(|| {
        Error::refused(format!(
            "node {} has no Mimic hub key in {}: revoke it on the central (`overlord node revoke <name>`), remove this machine's node identity and enroll it again",
            identity.node().0,
            mimic_settings::key_file(env).map_or_else(|_| "the state dir".to_owned(), |p| p.display().to_string())
        ))
    })?;
    Ok(MimicConfig { url, key })
}

/// Refused when the agent dir's `models.yml` is another Overlord's: its `mimic` provider reads a key other than this
/// state dir's `<state>/mimic-key` (a standalone overlordd sharing the agent dir, which rewrites the file from its own
/// Mimic as the node rewrites it from the central's hub). A node needs an agent dir of its own as well as a state dir.
pub fn check_agent_dir(env: &Env) -> Result<(), Error> {
    let file = crate::mimic::models_yml::file(env);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Error::internal(format!("{}: {e}", file.display()))),
    };
    let own = crate::mimic::models_yml::key_command(&mimic_settings::key_file(env)?);
    match crate::mimic::models_yml::legacy_mimic(&text) {
        Some(other) if other.api_key.as_deref() != Some(own.as_str()) => {
            Err(Error::refused(format!(
                "{} is another Overlord's: its Mimic provider ({}) reads another key than this state dir's, and both would rewrite it; run the node with an agent dir of its own (OVERLORD_AGENT_DIR) as well as a state dir of its own (OVERLORD_STATE_DIR)",
                file.display(),
                other.base_url
            )))
        }
        _ => Ok(()),
    }
}

/// The first wait before asking a Mimic again after a [`Outcome::Kept`]; it doubles up to [`SYNC_EVERY`]. The hub
/// often is not reachable yet at the node's start (a container node's forwarder starts after the node).
const MODELS_RETRY: std::time::Duration = std::time::Duration::from_secs(2);

/// How long to wait before the next ask of Mimic: [`SYNC_EVERY`] after a write, [`MODELS_RETRY`] doubling after each
/// consecutive `Kept` (`failures` of them so far, at least one).
pub(crate) fn models_wait(last: &Outcome, failures: u32) -> std::time::Duration {
    match last {
        Outcome::Kept(_) => MODELS_RETRY
            .saturating_mul(1 << failures.saturating_sub(1).min(8))
            .min(SYNC_EVERY),
        _ => SYNC_EVERY,
    }
}

/// Write the node's `models.yml` from `mimic` after `last`, the first write's outcome, again after [`models_wait`]; an
/// outcome is logged when it differs from the one before.
async fn keep_models(env: Env, mimic: MimicConfig, clock: Arc<dyn Clock>, mut last: Outcome) {
    let mut failures = u32::from(matches!(last, Outcome::Kept(_)));
    loop {
        clock.sleep(models_wait(&last, failures)).await;
        let outcome = sync_with(&env, mimic.clone()).await;
        failures = if matches!(outcome, Outcome::Kept(_)) {
            failures + 1
        } else {
            0
        };
        if outcome != last {
            tracing::info!("overlordd: node models.yml {outcome}");
            last = outcome;
        }
    }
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

/// What the node needs before it reaches its central: each step a new release may fail at, which rolls it back.
struct Ready {
    identity: NodeIdentity,
    mimic: MimicConfig,
    home: PathBuf,
    hosting: Hosting,
}

async fn ready(env: &Env, central: &str) -> Result<Ready, Error> {
    let identity = identity_for(env, central)?;
    check_agent_dir(env)?;
    let mimic = mimic_config(env, &identity)?;
    let home = node_home(env)?;
    std::fs::create_dir_all(&home)?;
    let hosting = Hosting::load(HostingOptions::for_node(env)?).await?;
    Ok(Ready {
        identity,
        mimic,
        home,
        hosting,
    })
}

/// Run the node until SIGTERM or SIGINT, or until a move to the central's release ([`super::follow`]) stopped its
/// sessions: its session host (its own children, in its own state dir, resumed at its start and stopped, kept, at its
/// end) runs the central's frames ([`NodeSessions`]). Ends too, with an error, once the central refuses the node for
/// good ([`stopped`]).
pub async fn main(env: Env, central: &str) -> Result<(), Error> {
    // Two TLS providers are built in; the uplink's client takes this one.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let state = StateDir::resolve(&env)?;
    let marker = state.path().join(follow::MARKER);
    let install = Install::of_running(&env);
    let started = follow::at_start(&marker, RELEASE, clock.now());
    let Ready {
        identity,
        mimic,
        home,
        hosting,
    } = ready(&env, central).await?;
    follow::settle_start(&marker);
    if let Started::Arrived { from } = &started {
        tracing::info!("overlordd: node moved from {from} to {}", RELEASE);
    }
    let first = sync_with(&env, mimic.clone()).await;
    tracing::info!("overlordd: node models.yml {first}, from {}", mimic.url);
    let models = tokio::spawn(keep_models(env.clone(), mimic, Arc::clone(&clock), first));
    let config = UplinkConfig::new(identity.uplink_url()?);
    let central = identity.central().to_owned();
    tracing::info!(
        "overlordd: node {} of {}, home {}",
        identity.node().0,
        identity.central(),
        home.display()
    );
    let follow = {
        let rpc = Arc::clone(&hosting.rpc);
        let quiesce: Quiesce = Arc::new(move || {
            let rpc = Arc::clone(&rpc);
            Box::pin(async move { rpc.quiesce(QUIET_BOUND).await.map(|_| ()) })
        });
        Follow::new(
            FollowConfig {
                running: RELEASE.to_owned(),
                install,
                marker,
                supervised: follow::supervised(&env),
            },
            &started,
            Arc::clone(&clock),
            quiesce,
        )
    };
    let sessions: Arc<OnceLock<Arc<NodeSessions>>> = Arc::default();
    let running: RunningSessions = {
        let sessions = Arc::clone(&sessions);
        Arc::new(move || sessions.get().map_or_else(Vec::new, |s| s.running()))
    };
    let vault: Arc<OnceLock<Arc<NodeVault>>> = Arc::default();
    let vault_facts: VaultFacts = {
        let vault = Arc::clone(&vault);
        Arc::new(move || vault.get().map_or_else(Default::default, |v| v.facts()))
    };
    let upgrade_facts: UpgradeFacts = {
        let follow = Arc::clone(&follow);
        Arc::new(move || follow.upgrade())
    };
    let bridge = MeshBridge::new(Arc::clone(&hosting.mesh), Arc::clone(&clock));
    let mesh_peers: MeshPeersFacts = {
        let bridge = Arc::clone(&bridge);
        Arc::new(move || bridge.local())
    };
    let probe = Arc::new(HostProbe::new(
        env.clone(),
        home.clone(),
        running,
        vault_facts,
        RELEASE.to_owned(),
        upgrade_facts,
        mesh_peers,
    ));
    let uplink = Uplink::connect(
        config,
        Arc::new(identity),
        Arc::new(WsDial::new(Arc::clone(&clock))),
        Arc::<HostProbe>::clone(&probe),
        Arc::clone(&clock),
    );
    let sender = uplink.sender();
    let announce: Arc<dyn Fn() + Send + Sync> = {
        let sender = sender.clone();
        Arc::new(move || {
            if let Err(full) = sender.send(Body::Load(probe.load())) {
                tracing::warn!("node: a load is dropped: {full}");
            }
        })
    };
    follow.set_announce(Arc::clone(&announce));
    let mesh_relay = NodeMeshRelay::install(Arc::new(sender.clone()), &bridge);
    let relaying = tokio::spawn(Arc::clone(&mesh_relay).run(Arc::clone(&clock), announce));
    let node_vault = NodeVault::new(
        VaultConfig {
            env: env.clone(),
            dir: state.path().join("vault"),
            node: node_vault::machine_name(),
            extra_env: Vec::new(),
            mode: node_vault::VaultMode::Grants,
            blacklist: None,
        },
        node_vault::platform::for_node(&env),
        Arc::new(sender.clone()),
        Arc::clone(&clock),
    );
    let node = NodeSessions::new(
        NodeSessionsConfig {
            backend: Arc::clone(&hosting.rpc),
            home,
            central,
            uplink: Arc::new(sender.clone()),
            clock: Arc::clone(&clock),
            exec: Arc::new(RealExec::new(env.clone())),
            snapshots: state.node_snapshots_dir(),
            sessions_root: overlord_core::version::agent_dir(&env).join("sessions"),
            local: NodeLocal::for_node(&env, state.path()),
            vault: Some(Arc::clone(&node_vault)),
            follow: Some(Arc::clone(&follow)),
            mesh_relay: Some(mesh_relay),
        },
        &env,
    );
    let probes = tokio::spawn(Arc::clone(&node_vault).run_probes());
    let _ = vault.set(Arc::clone(&node_vault));
    let _ = sessions.set(Arc::clone(&node));
    hosting.resume();
    let signals = crate::daemon::signals()?;
    let stop = async {
        tokio::select! {
            () = signals => {}
            to = follow.restart_requested() => {
                tracing::info!("overlordd: node restarting into {to}: its service manager starts it again");
            }
        }
    };
    serve(node, uplink, stop, clock.as_ref()).await;
    probes.abort();
    relaying.abort();
    // Every grant signs out before the node stops: no vault session outlives the daemon that holds it.
    node_vault.close_all().await;
    hosting.close().await;
    models.abort();
    tracing::info!("overlordd: node stopped");
    stopped(sender.refused())
}

/// How the node daemon ends: `Ok` on a signal; an error, so its exit status is non-zero, once its uplink stopped on the
/// central's final refusal `refused`: a supervisor restarting it would be refused again.
pub fn stopped(refused: Option<String>) -> Result<(), Error> {
    match refused {
        None => Ok(()),
        Some(why) => Err(Error::refused(format!(
            "the central refused this node for good ({why}): it was revoked; `overlord node join <central> <code>` enrolls it again"
        ))),
    }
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
