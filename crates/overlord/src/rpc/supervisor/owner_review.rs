//! Native owner review admission and receipt verification on the exact child that ran it.
//! Captured commands and transcript records can reproduce the wake text, never the runtime cache.
//! The lookup uses a private correlation ID on the managed RPC pipe; arbitrary code in the native
//! OMP process itself is inside that trust boundary.

use overlord_core::Error;
use overlord_node_proto::session::{OwnerReviewReceipt, OwnerReviewRequest};
use serde_json::{Map, Value, json};

use super::{COMMAND_TIMEOUT, Entry, ReplyKind, State, Supervisor, ready_entry, spawn};
use crate::daemon::events::DaemonEvent;
use crate::rpc::owner_review::{ReviewSink, matches_target};

#[derive(Debug)]
pub(super) struct Admission {
    run_id: String,
    omp_session: String,
    request: OwnerReviewRequest,
    reading: bool,
}

fn current_child<'a>(
    state: &'a mut State,
    owner: &str,
    entry_id: u64,
    child_id: u64,
) -> Option<&'a mut Entry> {
    state.entries.get_mut(owner).filter(|entry| {
        entry.id == entry_id
            && !entry.stopping
            && entry.child.as_ref().is_some_and(|child| {
                child.child_id == child_id && !child.reaped && !child.protocol_interrupted
            })
    })
}

fn admitted<'a>(entry: &'a mut Entry, run_id: &str) -> Option<&'a mut Admission> {
    entry
        .child
        .as_mut()?
        .owner_review
        .as_mut()
        .filter(|admission| admission.run_id == run_id)
}

fn session_id(state: &Value) -> Option<&str> {
    state.get("sessionId")?.as_str().filter(|id| !id.is_empty())
}

impl Supervisor {
    pub(crate) fn set_review_sink(&self, sink: ReviewSink) -> Result<(), Error> {
        self.0
            .review_sink
            .set(sink)
            .map_err(|_| Error::internal("owner review sink already installed"))
    }

    pub(super) async fn start_owner_review(
        &self,
        owner: &str,
        request: &OwnerReviewRequest,
        run_id: String,
    ) -> Result<String, Error> {
        self.awake(owner, "an owner review").await?;
        let (entry_id, child_id, state_query) = {
            let mut state = self.lock();
            let entry_id = ready_entry(&state, owner)?.id;
            let entry = state
                .entries
                .get_mut(owner)
                .ok_or_else(|| Error::refused(format!("rpc {owner}: no managed owner session")))?;
            let child = entry
                .child
                .as_ref()
                .filter(|child| !child.reaped && !child.protocol_interrupted && !entry.stopping)
                .ok_or_else(|| Error::refused(format!("rpc {owner}: no current owner child")))?;
            if entry.ephemeral()
                || entry.spec.env.get("OVERLORD_SESSION").map(String::as_str) != Some(owner)
                || entry.spec.env.get("OVERLORD_KEY") != Some(&request.workspace)
            {
                return Err(Error::refused(format!(
                    "rpc {owner}: not the managed owner session"
                )));
            }
            if self.0.review_sink.get().is_none()
                || !entry
                    .offered
                    .as_ref()
                    .is_some_and(|offer| offer.owner_review_receipt_v1)
            {
                return Err(Error::refused(format!(
                    "rpc {owner}: managed OMP owner reviews are unavailable"
                )));
            }
            let child_id = child.child_id;
            let pending = self.begin(
                entry,
                owner,
                json!({"type": "get_state"}),
                ReplyKind::OwnerReview("get_state"),
            )?;
            (entry_id, child_id, pending)
        };
        let state_reply = self.finish(owner, state_query, COMMAND_TIMEOUT).await?;
        let omp_session = session_id(&state_reply)
            .ok_or_else(|| Error::refused(format!("rpc {owner}: no registered OMP session ID")))?;
        let pending = {
            let mut state = self.lock();
            let entry = current_child(&mut state, owner, entry_id, child_id)
                .ok_or_else(|| Error::refused(format!("rpc {owner}: its owner child changed")))?;
            let pending = self.begin(
                entry,
                owner,
                json!({
                    "type": "owner_review", "runId": run_id,
                    "repository": request.repository, "pullRequest": request.pull_request,
                    "head": request.head, "mergeBase": request.merge_base, "method": request.method,
                }),
                ReplyKind::OwnerReview("owner_review"),
            )?;
            if let Some(child) = entry.child.as_mut() {
                child.owner_review = Some(Admission {
                    run_id: run_id.clone(),
                    omp_session: omp_session.to_owned(),
                    request: request.clone(),
                    reading: false,
                });
            }
            pending
        };
        let result = self
            .finish(owner, pending, COMMAND_TIMEOUT)
            .await
            .and_then(|data| {
                if data.get("runId").and_then(Value::as_str) == Some(run_id.as_str()) {
                    Ok(())
                } else {
                    Err(Error::refused(format!(
                        "rpc {owner}: the owner review was not acknowledged"
                    )))
                }
            });
        if result.is_err() {
            let mut state = self.lock();
            if let Some(child) = current_child(&mut state, owner, entry_id, child_id)
                .and_then(|entry| entry.child.as_mut())
                && child
                    .owner_review
                    .as_ref()
                    .is_some_and(|admission| admission.run_id == run_id)
            {
                child.owner_review = None;
            }
        }
        result.map(|()| run_id)
    }

    pub(super) fn review_wake(
        &self,
        owner: &str,
        entry_id: u64,
        child_id: u64,
        frame: &Map<String, Value>,
    ) {
        if frame.get("version").and_then(Value::as_u64) != Some(1) {
            return;
        }
        let Some(run_id) = frame.get("runId").and_then(Value::as_str) else {
            return;
        };
        let pending = {
            let mut state = self.lock();
            let Some(entry) = current_child(&mut state, owner, entry_id, child_id) else {
                return;
            };
            if admitted(entry, run_id).is_none_or(|admission| admission.reading) {
                return;
            }
            let pending = self.begin(
                entry,
                owner,
                json!({"type": "take_owner_review_receipt", "runId": run_id}),
                ReplyKind::OwnerReview("take_owner_review_receipt"),
            );
            match pending {
                Ok(pending) => {
                    if let Some(admission) = admitted(entry, run_id) {
                        admission.reading = true;
                    }
                    pending
                }
                Err(error) => {
                    drop(state);
                    self.log(&format!("rpc {owner}: owner review lookup: {error}"));
                    return;
                }
            }
        };
        let (sup, owner, run_id) = (self.clone(), owner.to_owned(), run_id.to_owned());
        spawn(async move {
            let verified = async {
                let mut reply = sup.finish(&owner, pending, COMMAND_TIMEOUT).await?;
                let Some(receipt) = reply
                    .get_mut("receipt")
                    .map(Value::take)
                    .filter(|r| !r.is_null())
                else {
                    return Ok(());
                };
                if receipt.get("type").and_then(Value::as_str) != Some("owner_review_receipt") {
                    return Err(Error::refused("invalid native owner review receipt type"));
                }
                let receipt: OwnerReviewReceipt = serde_json::from_value(receipt)?;
                sup.confirm_receipt(&owner, entry_id, child_id, &run_id, receipt)
                    .await
            }
            .await;
            if let Err(error) = verified {
                sup.log(&format!(
                    "rpc {owner}: owner review receipt not accepted: {error}"
                ));
            }
            if let Some(admission) = current_child(&mut sup.lock(), &owner, entry_id, child_id)
                .and_then(|entry| admitted(entry, &run_id))
            {
                admission.reading = false;
            }
        });
    }

    async fn confirm_receipt(
        &self,
        owner: &str,
        entry_id: u64,
        child_id: u64,
        run_id: &str,
        receipt: OwnerReviewReceipt,
    ) -> Result<(), Error> {
        let changed = || Error::refused("owner review child or admission changed");
        let pending = {
            let mut state = self.lock();
            let entry = current_child(&mut state, owner, entry_id, child_id).ok_or_else(changed)?;
            let admission = admitted(entry, run_id).ok_or_else(changed)?;
            if receipt.run_id != run_id
                || receipt.session_id != admission.omp_session
                || !matches_target(&admission.request, &receipt)
            {
                return Err(Error::refused(
                    "native owner review receipt does not match its admission",
                ));
            }
            self.begin(
                entry,
                owner,
                json!({"type": "get_state"}),
                ReplyKind::OwnerReview("get_state"),
            )?
        };
        let state_reply = self.finish(owner, pending, COMMAND_TIMEOUT).await?;
        if session_id(&state_reply) != Some(receipt.session_id.as_str()) {
            return Err(Error::refused(
                "owner review's OMP session is no longer current",
            ));
        }
        let mut state = self.lock();
        let entry = current_child(&mut state, owner, entry_id, child_id).ok_or_else(changed)?;
        let admission = admitted(entry, run_id).ok_or_else(changed)?;
        let sink = self
            .0
            .review_sink
            .get()
            .ok_or_else(|| Error::internal("owner review sink missing"))?;
        sink.receive(owner, &admission.request, receipt, self.0.opts.clock.now())?;
        if let Some(child) = entry.child.as_mut() {
            child.owner_review = None;
        }
        drop(state);
        self.published(DaemonEvent::SlotMoved);
        Ok(())
    }
}
