//! The central's end of vault grants and unlock windows held by a node (docs/specs/2026-12-06-privileged-access.md):
//! which grants and windows the nodes hold open ([`CentralVault`]), which node a new grant or window goes to
//! ([`route::choose_node`], [`route::choose_unlock_node`]), how a `with_credentials` template names its refs
//! ([`template`]), how its command runs with the values filled ([`run`]), and the secret scan of a commit or push
//! ([`scan`]).
//!
//! What the central holds: the grants' and windows' facts (no secret in them), the calls waiting for a node's
//! `vault_result`, the [`Cleaner`] every value handed out joins, and which `$$SECn$$` each session's agent holds from
//! which window ([`Registered`]). A value lives in overlordd's memory only while one `with_credentials` or
//! `get_credential` runs; a value `get_credential` gave an agent is taken back from it when its window closes.

pub mod route;
pub mod run;
pub mod scan;
pub mod template;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::clean::Cleaner;
use overlord_node_proto::NodeId;
use overlord_node_proto::vault::{
    GrantInfo, Provider, ResolvedRef, VaultAnswer, VaultResultBody, WindowInfo,
};
use serde::Serialize;
use tokio::sync::oneshot;

use crate::rpc::backend::{Backend, SecretCommand};

/// A ref's value as a node sends it: its text when the bytes are UTF-8, else their base64 beside a lossy text only an
/// older central reads.
pub fn resolved_of(reference: String, bytes: Vec<u8>) -> ResolvedRef {
    match String::from_utf8(bytes) {
        Ok(value) => ResolvedRef {
            reference,
            value,
            value_base64: None,
        },
        Err(not_text) => {
            let bytes = not_text.into_bytes();
            ResolvedRef {
                reference,
                value: String::from_utf8_lossy(&bytes).into_owned(),
                value_base64: Some(STANDARD.encode(&bytes)),
            }
        }
    }
}

/// The ref and the exact bytes a node resolved for it: `value_base64` decoded when it sent one, else `value`.
pub fn value_of(resolved: ResolvedRef) -> Result<(String, Vec<u8>), String> {
    match resolved.value_base64 {
        Some(encoded) => STANDARD
            .decode(encoded)
            .map(|bytes| (resolved.reference.clone(), bytes))
            .map_err(|e| {
                format!(
                    "{}: its value_base64 is not base64: {e}",
                    resolved.reference
                )
            }),
        None => Ok((resolved.reference, resolved.value.into_bytes())),
    }
}

/// A grant a node holds open, as the central knows it: the node's facts, and which node.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CentralGrant {
    pub node: NodeId,
    pub node_name: String,
    #[serde(flatten)]
    pub info: GrantInfo,
}

/// An unlock window a node holds open, as the central knows it: the node's facts, and which node.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CentralWindow {
    pub node: NodeId,
    pub node_name: String,
    #[serde(flatten)]
    pub info: WindowInfo,
}

/// A value a window gave a session's agent (`get_credential`), under the secret id the agent holds it by: taken back
/// (`revoke_secret`) when that window closes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    pub session: String,
    pub secret: String,
    pub node: NodeId,
    pub provider: Provider,
}

type Waiting = BTreeMap<String, (NodeId, oneshot::Sender<VaultAnswer>)>;
type Windows = BTreeMap<(NodeId, Provider), CentralWindow>;

/// The vault's state on the central: held as `vault` in [`crate::node::link::Links`].
#[derive(Debug, Default)]
pub struct CentralVault {
    /// Every value handed out since overlordd started, and its forms.
    pub cleaner: Arc<Cleaner>,
    /// The `vault` calls waiting for their `vault_result`, by request id, each with the node it went to.
    waiting: Mutex<Waiting>,
    /// The grants the nodes hold open, by grant id.
    grants: Mutex<BTreeMap<String, CentralGrant>>,
    /// The unlock windows the nodes hold open: one per provider per node.
    windows: Mutex<Windows>,
    /// The values the windows gave sessions' agents, each taken back when its window closes.
    registered: Mutex<Vec<Registered>>,
    /// The session host that takes them back, and the runtime the taking back runs on
    /// ([`CentralVault::revoke_through`]).
    host: OnceLock<(Weak<dyn Backend>, tokio::runtime::Handle)>,
    /// The last `n` of a secret id `vault-<provider>-<n>`.
    secrets: AtomicU64,
}

impl CentralVault {
    pub fn new() -> CentralVault {
        CentralVault::default()
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        crate::locks::lock(&self.waiting)
    }

    fn grants_held(&self) -> MutexGuard<'_, BTreeMap<String, CentralGrant>> {
        crate::locks::lock(&self.grants)
    }

    /// Wait for `node`'s answer to `request`: taken before the `vault` leaves, so no answer comes before anyone listens.
    pub fn wait(&self, node: &NodeId, request: &str) -> oneshot::Receiver<VaultAnswer> {
        let (tx, rx) = oneshot::channel();
        self.waiting()
            .insert(request.to_owned(), (node.clone(), tx));
        rx
    }

    /// Nobody waits for `request` any more: its `vault` was refused, or its answer is late.
    pub fn forget(&self, request: &str) {
        self.waiting().remove(request);
    }

    fn windows_held(&self) -> MutexGuard<'_, Windows> {
        crate::locks::lock(&self.windows)
    }

    /// The session host a closed window's values are taken back through, on the runtime calling this (overlordd's,
    /// which outlives any one verb's): the first one given stays. Outside a runtime, none is kept.
    pub fn revoke_through(&self, host: Weak<dyn Backend>) {
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let _ = self.host.set((host, runtime));
        } else {
            tracing::warn!("vault: no runtime to take a closed window's secrets back on");
        }
    }

    /// `node` is gone (revoked): its waiting calls fail now, its grants and windows are forgotten, and what its windows
    /// gave is taken back.
    pub fn forget_node(&self, node: &NodeId) {
        self.waiting().retain(|_, (of, _)| of != node);
        self.grants_held().retain(|_, grant| grant.node != *node);
        let closed: Vec<(NodeId, Provider)> = {
            let mut windows = self.windows_held();
            let keys: Vec<(NodeId, Provider)> = windows
                .keys()
                .filter(|(of, _)| of == node)
                .cloned()
                .collect();
            for key in &keys {
                windows.remove(key);
            }
            keys
        };
        self.closed(&closed);
    }

    /// `node`'s `load` named `grants` and `windows` as the ones it holds open: they replace every grant and window the
    /// central held for it. A window it no longer names closed: what it gave is taken back.
    pub fn loaded(
        &self,
        node: &NodeId,
        node_name: &str,
        grants: &[GrantInfo],
        windows: &[WindowInfo],
    ) {
        {
            let mut held = self.grants_held();
            held.retain(|_, grant| grant.node != *node);
            for info in grants {
                held.insert(
                    info.grant.clone(),
                    CentralGrant {
                        node: node.clone(),
                        node_name: node_name.to_owned(),
                        info: info.clone(),
                    },
                );
            }
        }
        let closed: Vec<(NodeId, Provider)> = {
            let mut held = self.windows_held();
            let gone: Vec<(NodeId, Provider)> = held
                .keys()
                .filter(|(of, provider)| {
                    of == node && !windows.iter().any(|w| w.provider == *provider)
                })
                .cloned()
                .collect();
            for key in &gone {
                held.remove(key);
            }
            for info in windows {
                held.insert(
                    (node.clone(), info.provider),
                    CentralWindow {
                        node: node.clone(),
                        node_name: node_name.to_owned(),
                        info: info.clone(),
                    },
                );
            }
            gone
        };
        self.closed(&closed);
    }

    /// `node`'s `vault_result`: the grants and windows follow what it says (`granted`, `revoked`, `closed`,
    /// `unlocked`, `locked`, `window_closed`), then the answer goes to whoever waits for its request. Refused (the
    /// frame dropped) for a request nobody waits for, or one sent to another node; an unprompted `closed` or
    /// `window_closed` waits for no one. An unprompted `unlocked` (an SSH login opened the window) is kept only from a
    /// node whose `capabilities` (its last `load`'s) advertise the provider; from another it is refused.
    pub fn answered(
        &self,
        node: &NodeId,
        node_name: &str,
        capabilities: &[String],
        result: VaultResultBody,
    ) -> Result<(), String> {
        match &result.answer {
            VaultAnswer::Unlocked { window, .. } => {
                if result.request.is_none()
                    && !capabilities
                        .iter()
                        .any(|c| *c == window.provider.capability())
                {
                    return Err(format!(
                        "an unprompted unlocked of {} from a node that does not advertise {}",
                        window.provider.as_str(),
                        window.provider.capability()
                    ));
                }
                self.windows_held().insert(
                    (node.clone(), window.provider),
                    CentralWindow {
                        node: node.clone(),
                        node_name: node_name.to_owned(),
                        info: window.clone(),
                    },
                );
            }
            VaultAnswer::Locked { provider } | VaultAnswer::WindowClosed { provider, .. } => {
                let key = (node.clone(), *provider);
                self.windows_held().remove(&key);
                // Taken back even when no window was known: what a window gave outlives the central's knowing it.
                self.closed(&[key]);
            }
            _ => {}
        }
        match &result.answer {
            VaultAnswer::Granted { grant, .. } => {
                self.grants_held().insert(
                    grant.grant.clone(),
                    CentralGrant {
                        node: node.clone(),
                        node_name: node_name.to_owned(),
                        info: grant.clone(),
                    },
                );
            }
            VaultAnswer::Revoked { grant } | VaultAnswer::Closed { grant, .. } => {
                let mut held = self.grants_held();
                if held.get(grant).is_some_and(|g| g.node == *node) {
                    held.remove(grant);
                }
            }
            VaultAnswer::Found { .. }
            | VaultAnswer::Resolved { .. }
            | VaultAnswer::Refused { .. }
            | VaultAnswer::Unlocked { .. }
            | VaultAnswer::Locked { .. }
            | VaultAnswer::WindowClosed { .. } => {}
        }
        let Some(request) = result.request else {
            return Ok(());
        };
        let mut waiting = self.waiting();
        match waiting.get(&request) {
            None => Err(format!(
                "vault_result {request}: no vault call waits for it (answered already, or past its time)"
            )),
            Some((of, _)) if of != node => Err(format!(
                "vault_result {request}: that call went to node {}, not to this one",
                of.0
            )),
            Some(_) => {
                if let Some((_, tx)) = waiting.remove(&request) {
                    let _ = tx.send(result.answer);
                }
                Ok(())
            }
        }
    }

    /// Every grant open at `now` (epoch seconds), by grant id; one past its `until_ts` is forgotten.
    pub fn grants(&self, now: f64) -> Vec<CentralGrant> {
        let mut held = self.grants_held();
        held.retain(|_, grant| grant.info.until_ts > now);
        held.values().cloned().collect()
    }

    /// `node` holds no grant `id` (it said `no_grant`): the central forgets it.
    pub fn forget_grant(&self, node: &NodeId, id: &str) {
        let mut held = self.grants_held();
        if held.get(id).is_some_and(|g| g.node == *node) {
            held.remove(id);
        }
    }

    /// The grant `id`, when open at `now`.
    pub fn grant(&self, id: &str, now: f64) -> Option<CentralGrant> {
        self.grants(now).into_iter().find(|g| g.info.grant == id)
    }

    /// Every window open at `now` (epoch seconds), whatever its node's link: one past its `until_ts` is forgotten,
    /// and what it gave is taken back.
    pub fn windows(&self, now: f64) -> Vec<CentralWindow> {
        let (open, expired) = {
            let mut held = self.windows_held();
            let expired: Vec<(NodeId, Provider)> = held
                .iter()
                .filter(|(_, w)| w.info.until_ts <= now)
                .map(|(key, _)| key.clone())
                .collect();
            for key in &expired {
                held.remove(key);
            }
            (held.values().cloned().collect::<Vec<_>>(), expired)
        };
        self.closed(&expired);
        open
    }

    /// A new secret id for a value of `provider`: `vault-<provider>-<n>`, `n` counting since overlordd started.
    pub fn next_secret(&self, provider: Provider) -> String {
        let n = self.secrets.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        format!("vault-{}-{n}", provider.as_str())
    }

    /// `registered` now holds a value of its window: kept to take it back when the window closes, or taken back at
    /// once when the window closed while it was handed out.
    pub fn hold(&self, registered: Registered, now: f64) {
        let key = (registered.node.clone(), registered.provider);
        let open = self
            .windows_held()
            .get(&key)
            .is_some_and(|w| w.info.until_ts > now);
        if open {
            crate::locks::lock(&self.registered).push(registered);
        } else {
            self.revoke(vec![registered]);
        }
    }

    /// The values held from the windows `closed` names: dropped, and taken back from their sessions' agents.
    fn closed(&self, closed: &[(NodeId, Provider)]) {
        if closed.is_empty() {
            return;
        }
        let gone: Vec<Registered> = {
            let mut held = crate::locks::lock(&self.registered);
            let (gone, kept) = std::mem::take(&mut *held)
                .into_iter()
                .partition(|r| closed.iter().any(|(n, p)| *n == r.node && *p == r.provider));
            *held = kept;
            gone
        };
        self.revoke(gone);
    }

    /// `revoke_secret` each of `gone` in its session, best effort: each failure logged, none retried (an agent that
    /// stopped took its secrets with it).
    fn revoke(&self, gone: Vec<Registered>) {
        if gone.is_empty() {
            return;
        }
        let Some((host, runtime)) = self
            .host
            .get()
            .and_then(|(host, runtime)| Some((host.upgrade()?, runtime)))
        else {
            tracing::warn!(
                "vault: {} secrets of closed windows not taken back: no session host",
                gone.len()
            );
            return;
        };
        runtime.spawn(async move {
            for r in gone {
                let command = SecretCommand::Revoke {
                    secret: r.secret.clone(),
                };
                match host.secret(&r.session, &command).await {
                    Ok(_) => tracing::info!(
                        "vault: {} taken back from {}: its {} window on node {} closed",
                        r.secret,
                        r.session,
                        r.provider.as_str(),
                        r.node.0
                    ),
                    Err(e) => tracing::warn!(
                        "vault: {} not taken back from {}: {}",
                        r.secret,
                        r.session,
                        e.message()
                    ),
                }
            }
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use overlord_node_proto::NodeId;
    use overlord_node_proto::vault::{
        ClosedWhy, GrantInfo, Provider, VaultAnswer, VaultRefusal, VaultResultBody,
    };

    use super::CentralVault;

    fn info(id: &str, until_ts: f64) -> GrantInfo {
        GrantInfo {
            grant: id.to_owned(),
            provider: Provider::OnePassword,
            session: "Ann".to_owned(),
            items: vec!["GitHub".to_owned()],
            reason: "deploy".to_owned(),
            opened_ts: 10.0,
            until_ts,
        }
    }

    fn laptop() -> NodeId {
        NodeId("n-laptop".to_owned())
    }

    #[test]
    fn granted_opens_a_grant_closed_and_revoked_close_it_and_its_deadline_forgets_it() {
        let vault = CentralVault::new();
        let granted = VaultResultBody {
            request: None,
            answer: VaultAnswer::Granted {
                grant: info("g1", 100.0),
                reused: false,
            },
        };
        vault
            .answered(&laptop(), "laptop", &[], granted.clone())
            .unwrap();
        assert!(vault.grant("g1", 50.0).is_some());
        assert!(vault.grant("g1", 100.0).is_none(), "past its until_ts");
        assert_eq!(vault.grants(50.0), Vec::new(), "and forgotten");

        vault
            .answered(&laptop(), "laptop", &[], granted.clone())
            .unwrap();
        let other = NodeId("n-other".to_owned());
        let closed = VaultResultBody {
            request: None,
            answer: VaultAnswer::Closed {
                grant: "g1".to_owned(),
                why: ClosedWhy::Expired,
            },
        };
        vault
            .answered(&other, "other", &[], closed.clone())
            .unwrap();
        assert!(
            vault.grant("g1", 50.0).is_some(),
            "another node closes nothing of laptop's"
        );
        vault.answered(&laptop(), "laptop", &[], closed).unwrap();
        assert!(vault.grant("g1", 50.0).is_none());

        vault.answered(&laptop(), "laptop", &[], granted).unwrap();
        vault
            .answered(
                &laptop(),
                "laptop",
                &[],
                VaultResultBody {
                    request: None,
                    answer: VaultAnswer::Revoked {
                        grant: "g1".to_owned(),
                    },
                },
            )
            .unwrap();
        assert!(vault.grant("g1", 50.0).is_none());
    }

    #[tokio::test]
    async fn an_answer_reaches_its_waiter_once_and_only_from_its_node() {
        let vault = CentralVault::new();
        let rx = vault.wait(&laptop(), "r1");
        let refused = VaultResultBody {
            request: Some("r1".to_owned()),
            answer: VaultAnswer::Refused {
                code: VaultRefusal::Denied,
                detail: String::new(),
            },
        };
        let other = NodeId("n-other".to_owned());
        assert!(
            vault
                .answered(&other, "other", &[], refused.clone())
                .is_err()
        );
        vault
            .answered(&laptop(), "laptop", &[], refused.clone())
            .unwrap();
        assert!(matches!(rx.await.unwrap(), VaultAnswer::Refused { .. }));
        assert!(vault.answered(&laptop(), "laptop", &[], refused).is_err());
    }

    #[test]
    fn forgetting_a_node_drops_its_waits_and_grants() {
        let vault = CentralVault::new();
        vault.loaded(&laptop(), "laptop", &[info("g1", 100.0)], &[]);
        let mut rx = vault.wait(&laptop(), "r1");
        vault.forget_node(&laptop());
        assert_eq!(vault.grants(0.0), Vec::new());
        assert!(rx.try_recv().is_err());
    }
}
