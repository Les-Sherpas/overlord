//! `overlord daemon --node <central> --vault-only [--vault-unlock-socket <path>]`: a vault node (design art-kteplztg
//! §2). It links to its central with its own identity, like any node, but runs no session and no omp: its `hello`
//! offers nothing but the node feature (`session_layer` 0, so placement never picks it), and the only frames it answers
//! are `vault` ones and `host_exec` ones (a command on its Mac itself, through the helper's vault token), through its
//! [`NodeVault`]. It is the only node that holds a vault, and the only one that runs a command on its Mac.
//!
//! - Without a socket it opens windows with Touch ID through the Mac's helper (`authenticate:biometric`): the helper
//!   socket and the vault token file are the same settings as a node's (`OVERLORD_NODE_HELPER_SOCKET`,
//!   `OVERLORD_NODE_HELPER_TOKEN_FILE`), the token being the vault one. With neither it advertises nothing and says
//!   why at its start.
//! - With `--vault-unlock-socket` it opens windows only from an SSH login (`authenticate:ssh`, [`unlock_socket`]).
//!
//! Its blacklist is `$OVERLORD_VAULT_BLACKLIST` ([`BLACKLIST_SETTING`]), read once at the start. It follows no release
//! of the central by itself: its service is recreated with the image (`overlord-mac-node up`, the stack's compose).

use std::path::PathBuf;
use std::sync::Arc;

use overlord_core::clock::SystemClock;
use overlord_core::state::StateDir;
use overlord_core::{Clock, Env, Error};
use overlord_node_proto::vault::Authenticate;
use overlord_node_proto::{Body, HelloBody, HostFacts, LoadBody, MAJOR, NodeCaps};

use super::node_vault::platform::{self, MacHelper};
use super::node_vault::{self, NodeVault, NodeVaultFacts, VaultConfig, unlock_socket};
use super::run::{identity_for, stopped};
use super::uplink::{Probe, Uplink, UplinkConfig, WsDial};
use crate::build::RELEASE;

/// The setting naming the vault node's blacklist file.
pub const BLACKLIST_SETTING: &str = "OVERLORD_VAULT_BLACKLIST";

/// What a vault node says of itself: nothing placement could use, and its vault's facts.
struct VaultProbe {
    vault: Arc<std::sync::OnceLock<Arc<NodeVault>>>,
}

impl std::fmt::Debug for VaultProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultProbe")
    }
}

impl Probe for VaultProbe {
    fn hello(&self) -> HelloBody {
        HelloBody {
            majors: vec![MAJOR],
            caps: NodeCaps {
                nodes: 1,
                session_layer: 0,
                ask_approval: 0,
                exec: 0,
                session_move: 0,
                transcript_tail: 0,
                self_upgrade: 0,
                mesh_bridge: 0,
                exec_mode: 0,
            },
            host: HostFacts {
                os: std::env::consts::OS.to_owned(),
                arch: std::env::consts::ARCH.to_owned(),
                cpus: 1,
                memory_total_bytes: 0,
                disk_free_bytes: 0,
                tools: Vec::new(),
            },
            version: Some(RELEASE.to_owned()),
        }
    }

    fn load(&self) -> LoadBody {
        let NodeVaultFacts {
            capabilities,
            windows,
        } = self
            .vault
            .get()
            .map_or_else(Default::default, |v| v.facts());
        LoadBody {
            sessions: Vec::new(),
            load_average: 0.0,
            memory_free_bytes: 0,
            disk_free_bytes: 0,
            queue_len: 0,
            capabilities,
            grants: Vec::new(),
            windows,
            upgrade: None,
            peers: Vec::new(),
            exec_mode: None,
        }
    }
}

/// Answer `body` when it is a `vault` or a `host_exec` frame. Any other is logged and dropped: the central sends a
/// vault node none, its `hello` offering no session, node command, mesh nor upgrade.
fn handle(vault: &Arc<NodeVault>, body: Body) {
    match body {
        Body::Vault(call) => vault.handle(call),
        Body::HostExec(call) => vault.handle_host_exec(call),
        other => tracing::warn!(
            "vault node: a `{}` frame is dropped: a vault node runs no session nor command",
            other.frame_type().as_str()
        ),
    }
}

/// Run the vault node until SIGTERM or SIGINT, or the central's final refusal.
pub async fn main(env: Env, central: &str, unlock_socket: Option<PathBuf>) -> Result<(), Error> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let state = StateDir::resolve(&env)?;
    let identity = identity_for(&env, central)?;
    let how = if unlock_socket.is_some() {
        Authenticate::Ssh
    } else {
        Authenticate::Biometric
    };
    let helper: Arc<dyn platform::VaultPlatform> = match how {
        Authenticate::Ssh => Arc::new(platform::NoHelper),
        Authenticate::Biometric => {
            let helper = platform::for_node(&env);
            if MacHelper::for_node(&env).is_none() {
                tracing::warn!(
                    "vault node: no Mac helper ({} and {} unset): it opens no window and advertises nothing",
                    platform::HELPER_SOCKET,
                    platform::HELPER_TOKEN
                );
            }
            helper
        }
    };
    let blacklist = env
        .get(BLACKLIST_SETTING)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let listener = unlock_socket
        .as_deref()
        .map(unlock_socket::bind)
        .transpose()?;
    let slot: Arc<std::sync::OnceLock<Arc<NodeVault>>> = Arc::default();
    let uplink = Uplink::connect(
        UplinkConfig::new(identity.uplink_url()?),
        Arc::new(identity),
        Arc::new(WsDial::new(Arc::clone(&clock))),
        Arc::new(VaultProbe {
            vault: Arc::clone(&slot),
        }),
        Arc::clone(&clock),
    );
    let sender = uplink.sender();
    let vault = NodeVault::new(
        VaultConfig {
            env: env.clone(),
            dir: state.path().join("vault"),
            node: node_vault::machine_name(),
            extra_env: Vec::new(),
            authenticate: how,
            blacklist,
        },
        helper,
        Arc::new(sender.clone()),
        Arc::clone(&clock),
    );
    let _ = slot.set(Arc::clone(&vault));
    let probes = tokio::spawn(Arc::clone(&vault).run_probes());
    let serving = listener.map(|listener| {
        tokio::spawn(unlock_socket::serve(
            listener,
            unlock_socket.clone().unwrap_or_default(),
            Arc::clone(&vault),
        ))
    });
    tracing::info!(
        "overlordd: vault node of {central}, opening windows by {}",
        how.as_str()
    );
    let mut uplink = uplink;
    let frames = {
        let vault = Arc::clone(&vault);
        async move {
            while let Some(frame) = uplink.recv().await {
                handle(&vault, frame.body);
            }
        }
    };
    let signals = crate::daemon::signals()?;
    tokio::select! {
        () = signals => {}
        () = frames => {}
    }
    probes.abort();
    if let Some(serving) = serving {
        serving.abort();
    }
    // Every window signs out before the node stops.
    vault.close_all().await;
    tracing::info!("overlordd: vault node stopped");
    stopped(sender.refused())
}
