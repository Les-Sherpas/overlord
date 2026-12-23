//! Native owner review admission and receipt verification on the exact child that ran it.
//! Captured commands and transcript records can reproduce the wake text, never the runtime cache.
//! The lookup uses a private correlation ID on the managed RPC pipe; arbitrary code in the native
//! OMP process itself is inside that trust boundary.

use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_node_proto::session::{OwnerReviewReceipt, OwnerReviewRequest};
use serde_json::{Map, Value, json};

use super::{
    COMMAND_TIMEOUT, Entry, ReplyKind, ReviewStart, State, Supervisor, ready_entry, spawn,
};
use crate::daemon::events::DaemonEvent;
use crate::rpc::owner_review::{ReviewSink, matches_target, validate_review_method};

/// Retry the save of a verified native completion, never the review itself.
const SAVE_RETRY: Duration = Duration::from_secs(1);

pub(super) fn remaining_before(clock: &dyn Clock, expires_at_ms: u64) -> Option<Duration> {
    let now = Duration::try_from_secs_f64(clock.now()).ok()?;
    Duration::from_millis(expires_at_ms)
        .checked_sub(now)
        .filter(|remaining| !remaining.is_zero())
}

fn expired(owner: &str) -> Error {
    Error::refused(format!(
        "rpc {owner}: the owner review start expired before dispatch"
    ))
}

fn clear_admission(entry: &mut Entry, run_id: &str) {
    if let Some(child) = entry.child.as_mut()
        && child
            .owner_review
            .as_ref()
            .is_some_and(|admission| admission.run_id == run_id)
    {
        child.owner_review = None;
    }
}

fn overlapping(owner: &str) -> Error {
    Error::refused(format!("rpc {owner}: an owner review is already admitted"))
}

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
        expires_at_ms: Option<u64>,
    ) -> Result<String, Error> {
        validate_review_method(request.method)?;
        let clock = self.0.opts.clock.as_ref();
        let remaining = |expires| remaining_before(clock, expires).ok_or_else(|| expired(owner));
        if let Some(expires_at_ms) = expires_at_ms {
            tokio::select! {
                () = clock.sleep(remaining(expires_at_ms)?) => return Err(expired(owner)),
                result = self.awake(owner, "an owner review") => result?,
            }
        } else {
            self.awake(owner, "an owner review").await?;
        }
        let (entry_id, child_id, state_query, timeout) = {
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
            if child.owner_review.is_some() {
                return Err(overlapping(owner));
            }
            let child_id = child.child_id;
            let timeout = expires_at_ms
                .map(remaining)
                .transpose()?
                .unwrap_or(COMMAND_TIMEOUT)
                .min(COMMAND_TIMEOUT);
            let pending = self.begin(
                entry,
                owner,
                json!({"type": "get_state"}),
                ReplyKind::OwnerReview("get_state"),
            )?;
            (entry_id, child_id, pending, timeout)
        };
        let state_reply = self
            .finish(owner, state_query, timeout)
            .await
            .map_err(|error| {
                // The state query may have crossed the pipe, but the review definitely has not.
                match error {
                    Error::Unanswered(detail) => Error::refused(detail),
                    error => error,
                }
            })?;
        let omp_session = session_id(&state_reply)
            .ok_or_else(|| Error::refused(format!("rpc {owner}: no registered OMP session ID")))?;
        let pending = {
            let mut state = self.lock();
            let entry = current_child(&mut state, owner, entry_id, child_id)
                .ok_or_else(|| Error::refused(format!("rpc {owner}: its owner child changed")))?;
            let child = entry
                .child
                .as_ref()
                .ok_or_else(|| Error::refused(format!("rpc {owner}: its owner child changed")))?;
            if child.owner_review.is_some() {
                return Err(overlapping(owner));
            }
            if let Some(expires_at_ms) = expires_at_ms {
                remaining(expires_at_ms)?;
            }
            let pending = self.begin_queued(
                entry,
                owner,
                json!({
                    "type": "owner_review", "runId": run_id,
                    "repository": request.repository, "pullRequest": request.pull_request,
                    "head": request.head, "mergeBase": request.merge_base, "method": request.method,
                }),
                ReplyKind::OwnerReview("owner_review"),
                expires_at_ms.map(|expires| (run_id.as_str(), expires)),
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
                    Err(Error::Unanswered(format!(
                        "rpc {owner}: the owner review was not acknowledged"
                    )))
                }
            });
        if matches!(result, Err(Error::Refused { .. }))
            && let Some(entry) = current_child(&mut self.lock(), owner, entry_id, child_id)
        {
            clear_admission(entry, &run_id);
        }
        result.map(|()| run_id)
    }

    pub(super) fn expired_review_start(
        &self,
        owner: &str,
        entry_id: u64,
        child_id: u64,
        start: &ReviewStart,
    ) {
        let reply = {
            let mut state = self.lock();
            current_child(&mut state, owner, entry_id, child_id).and_then(|entry| {
                clear_admission(entry, &start.run_id);
                entry.pending.remove(&start.request_id)
            })
        };
        if let Some(reply) = reply
            && reply.tx.send(Err(expired(owner))).is_err()
        {
            self.log(&format!(
                "rpc {owner}: expired owner review start was not dispatched"
            ));
        }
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
            let lookup = sup.finish(&owner, pending, COMMAND_TIMEOUT).await;
            let receipt = match lookup {
                Ok(mut reply) => reply
                    .get_mut("receipt")
                    .map(Value::take)
                    .filter(|receipt| !receipt.is_null()),
                Err(error) => {
                    sup.log(&format!("rpc {owner}: owner review lookup: {error}"));
                    None
                }
            };
            let Some(receipt) = receipt else {
                if let Some(admission) = current_child(&mut sup.lock(), &owner, entry_id, child_id)
                    .and_then(|entry| admitted(entry, &run_id))
                {
                    admission.reading = false;
                }
                return;
            };

            // The native lookup consumes its cache entry; retain that exact object until its
            // delivery succeeds or the child, session or review target no longer matches.
            let result = async {
                if receipt.get("type").and_then(Value::as_str) != Some("owner_review_receipt") {
                    return Err(Error::refused("invalid native owner review receipt type"));
                }
                let receipt: OwnerReviewReceipt = serde_json::from_value(receipt)?;
                loop {
                    match sup
                        .confirm_receipt(&owner, entry_id, child_id, &run_id, &receipt)
                        .await
                    {
                        Err(error @ (Error::Internal(_) | Error::Unanswered(_))) => {
                            let retry = sup.0.opts.clock.sleep(SAVE_RETRY);
                            sup.log(&format!(
                                "rpc {owner}: retrying owner review receipt delivery: {error}"
                            ));
                            retry.await;
                        }
                        result => return result,
                    }
                }
            }
            .await;
            if let Some(entry) = current_child(&mut sup.lock(), &owner, entry_id, child_id) {
                clear_admission(entry, &run_id);
            }
            match result {
                Ok(()) => sup.published(DaemonEvent::SlotMoved),
                Err(error) => sup.log(&format!(
                    "rpc {owner}: owner review receipt not accepted: {error}"
                )),
            }
        });
    }

    async fn confirm_receipt(
        &self,
        owner: &str,
        entry_id: u64,
        child_id: u64,
        run_id: &str,
        receipt: &OwnerReviewReceipt,
    ) -> Result<(), Error> {
        let changed = || Error::refused("owner review child or admission changed");
        let pending = {
            let mut state = self.lock();
            let entry = current_child(&mut state, owner, entry_id, child_id).ok_or_else(changed)?;
            let admission = admitted(entry, run_id).ok_or_else(changed)?;
            if receipt.run_id != run_id
                || receipt.session_id != admission.omp_session
                || !matches_target(&admission.request, receipt)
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
            .ok_or_else(|| Error::refused("owner review sink is not installed"))?;
        sink.receive(owner, &admission.request, receipt, self.0.opts.clock.now())
    }
}
