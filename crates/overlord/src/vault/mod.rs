//! The central's end of vault grants held by a node (docs/specs/2026-12-06-privileged-access.md): which grants the nodes
//! hold open ([`CentralVault`]), which node a new grant goes to ([`route::choose_node`]), how a `with_credentials`
//! template names its refs ([`template`]), how its command runs with the values filled ([`run`]), and the secret scan
//! of a commit or push ([`scan`]).
//!
//! What the central holds: the grants' facts (no secret in them), the calls waiting for a node's `vault_result`, and the
//! [`Cleaner`] every value handed out joins. A value lives in overlordd's memory only while one `with_credentials`
//! runs.

pub mod route;
pub mod run;
pub mod scan;
pub mod template;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::clean::Cleaner;
use overlord_node_proto::NodeId;
use overlord_node_proto::vault::{GrantInfo, ResolvedRef, VaultAnswer, VaultResultBody};
use serde::Serialize;
use tokio::sync::oneshot;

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

type Waiting = BTreeMap<String, (NodeId, oneshot::Sender<VaultAnswer>)>;

/// The vault's state on the central: held as `vault` in [`crate::node::link::Links`].
#[derive(Debug, Default)]
pub struct CentralVault {
    /// Every value handed out since overlordd started, and its forms.
    pub cleaner: Arc<Cleaner>,
    /// The `vault` calls waiting for their `vault_result`, by request id, each with the node it went to.
    waiting: Mutex<Waiting>,
    /// The grants the nodes hold open, by grant id.
    grants: Mutex<BTreeMap<String, CentralGrant>>,
}

impl CentralVault {
    pub fn new() -> CentralVault {
        CentralVault::default()
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn grants_held(&self) -> MutexGuard<'_, BTreeMap<String, CentralGrant>> {
        self.grants.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// `node` is gone (revoked): its waiting calls fail now, and its grants are forgotten.
    pub fn forget_node(&self, node: &NodeId) {
        self.waiting().retain(|_, (of, _)| of != node);
        self.grants_held().retain(|_, grant| grant.node != *node);
    }

    /// `node`'s `load` named `grants` as the ones it holds open: they replace every grant the central held for it.
    pub fn loaded(&self, node: &NodeId, node_name: &str, grants: &[GrantInfo]) {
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

    /// `node`'s `vault_result`: the grants follow what it says (`granted`, `revoked`, `closed`), then the answer goes
    /// to whoever waits for its request. Refused (the frame dropped) for a request nobody waits for, or one sent to
    /// another node; an unprompted `closed` waits for no one.
    pub fn answered(
        &self,
        node: &NodeId,
        node_name: &str,
        result: VaultResultBody,
    ) -> Result<(), String> {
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
            | VaultAnswer::Refused { .. } => {}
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
    fn a_load_replaces_the_node_s_grants_and_leaves_other_nodes_alone() {
        let vault = CentralVault::new();
        let build = NodeId("n-build".to_owned());
        vault.loaded(&laptop(), "laptop", &[info("g1", 100.0), info("g2", 100.0)]);
        vault.loaded(&build, "build", &[info("g3", 100.0)]);
        vault.loaded(&laptop(), "laptop", &[info("g2", 100.0)]);
        let ids: Vec<String> = vault
            .grants(50.0)
            .into_iter()
            .map(|g| g.info.grant)
            .collect();
        assert_eq!(ids, ["g2", "g3"]);
        assert_eq!(vault.grant("g3", 50.0).unwrap().node_name, "build");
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
            .answered(&laptop(), "laptop", granted.clone())
            .unwrap();
        assert!(vault.grant("g1", 50.0).is_some());
        assert!(vault.grant("g1", 100.0).is_none(), "past its until_ts");
        assert_eq!(vault.grants(50.0), Vec::new(), "and forgotten");

        vault
            .answered(&laptop(), "laptop", granted.clone())
            .unwrap();
        let other = NodeId("n-other".to_owned());
        let closed = VaultResultBody {
            request: None,
            answer: VaultAnswer::Closed {
                grant: "g1".to_owned(),
                why: ClosedWhy::Expired,
            },
        };
        vault.answered(&other, "other", closed.clone()).unwrap();
        assert!(
            vault.grant("g1", 50.0).is_some(),
            "another node closes nothing of laptop's"
        );
        vault.answered(&laptop(), "laptop", closed).unwrap();
        assert!(vault.grant("g1", 50.0).is_none());

        vault.answered(&laptop(), "laptop", granted).unwrap();
        vault
            .answered(
                &laptop(),
                "laptop",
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
        assert!(vault.answered(&other, "other", refused.clone()).is_err());
        vault
            .answered(&laptop(), "laptop", refused.clone())
            .unwrap();
        assert!(matches!(rx.await.unwrap(), VaultAnswer::Refused { .. }));
        assert!(vault.answered(&laptop(), "laptop", refused).is_err());
    }

    #[test]
    fn forgetting_a_node_drops_its_waits_and_grants() {
        let vault = CentralVault::new();
        vault.loaded(&laptop(), "laptop", &[info("g1", 100.0)]);
        let mut rx = vault.wait(&laptop(), "r1");
        vault.forget_node(&laptop());
        assert_eq!(vault.grants(0.0), Vec::new());
        assert!(rx.try_recv().is_err());
    }
}
