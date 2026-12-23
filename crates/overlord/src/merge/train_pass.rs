//! The slots pass's train step (`settle_trains`): each round, each train with carried slots is read off GitHub once, and
//! each slot it carries is read and settled against it.
//!
//! - The train merged (its own slot `merged`, or its call ended and its pull request merged anyway): a carried slot
//!   whose changes the merged train's commit holds is `merged` (`merged-in-train`) and its pull request is closed on
//!   GitHub with "Merged in #<train>"; its row remembers the commit that landed it (`landed_sha`), so a carriage whose
//!   own pull request stays open still reads as landed. One the merge does not hold is never closed: it goes back to
//!   `ready` on its own head. Whether a merge holds a carriage's changes is [`gh::holds_changes`]'s answer, never a bare
//!   head-sha comparison: a train merged by squash or rebase rewrites the commit GitHub compares against, so its
//!   carriages would read as left behind (the incident of train PR #322).
//! - The train's call ended and its pull request closed unmerged: what it carried goes back on its own.
//! - A train declared and never attached whose driver retired: ended, what it carried back on its own (`end_abandoned`).
//! - The train still open: a carried pull request that gained commits is told once to the train's session and the
//!   orchestrator, unless the train's head already holds them (then its row records the new head); one merged or
//!   closed outside its train settles as any outside merge or close.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::PrState;

use super::execution::legacy::{LegacyPermit, LegacyWrite};
use super::gh::{PrView, holds_changes, holds_commit};
use super::pass::pr_now;
use super::slots::{
    Slot, SlotState, count_events, event, event_logged, slot_of_no, tell_orchestrator, tell_worker,
};
use super::train::{
    Member, TrainState, active_members, carried_left_behind, carried_merged,
    carried_settled_outside, dissolve_in, driver_retired, end_member, end_train, merged_in,
    open_trains_of, pr_list, refresh_head,
};
use crate::github_app::daemon::GhAuth;
use crate::sha::short;
use crate::swarm::Swarm;

async fn told_orchestrator(s: &Swarm, train: &Slot, what: &str, body: &str) {
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), train, None, body).await {
        tracing::warn!(
            "overlordd: trains {}: {}: {what}: orchestrator not told: {}",
            train.workspace,
            train.label(),
            e.message()
        );
    }
}

async fn told_worker(s: &Swarm, slot: &Slot, what: &str, body: &str) {
    if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), slot, None, body).await {
        tracing::warn!(
            "overlordd: trains {}: {}: {what}: its session not told: {}",
            slot.workspace,
            slot.label(),
            e.message()
        );
    }
}

/// Whether the merged train holds the carried pull request `m` (its current head `carried_head`): see
/// [`holds_changes`]. `None` (logged) when GitHub cannot say.
async fn train_holds(
    exec: &Arc<dyn Exec>,
    m: &Member,
    merge_sha: &str,
    carried_head: &str,
    train_head: &str,
    auth: &GhAuth,
    pr: i64,
) -> Option<bool> {
    let (reader, repo, pr, sha, head, train_head, auth) = (
        Arc::clone(exec),
        m.repo.clone(),
        pr,
        merge_sha.to_owned(),
        carried_head.to_owned(),
        train_head.to_owned(),
        auth.clone(),
    );
    let answer = tokio::task::spawn_blocking(move || {
        holds_changes(reader.as_ref(), &repo, pr, &head, &train_head, &sha, &auth)
    })
    .await
    .map_err(Error::internal)
    .and_then(|r| r);
    match answer {
        Ok(holds) => Some(holds),
        Err(e) => {
            tracing::warn!(
                "overlordd: trains: {}: compared next round: {}",
                m.name(),
                e.message()
            );
            None
        }
    }
}

/// Close a legacy member after proving inclusion. A lost acknowledgement is not replayed; repeated unresolved
/// observations produce one escalation. Fenced or strict lanes never take this compatibility path.
async fn close_carried(
    context: &Carriage<'_>,
    carried: &Slot,
    permit: LegacyPermit,
    view: &PrView,
    train_view: &PrView,
    auth: &GhAuth,
) -> bool {
    let Carriage {
        s,
        exec,
        key,
        m,
        train,
        now,
    } = *context;
    if view.state != PrState::Open {
        return true;
    }
    let Some(number) = m.pr.and_then(|pr| u64::try_from(pr).ok()) else {
        tracing::warn!("overlordd: trains: {}: no pull request to close", m.name());
        return false;
    };
    // Closing is a write: it never runs as whichever account happens to be active.
    if auth.is_active() {
        tracing::warn!(
            "overlordd: trains: {}: no gh account to close it with: install overlordd's GitHub App or set github.accounts",
            m.name()
        );
        return false;
    }
    if permit.verify_read(train_view.identity.as_ref()).is_err() {
        tracing::warn!(
            "overlordd: trains: {}: merged train repository is not bound to the member's lane",
            m.name()
        );
        return false;
    }
    let (reader, repo, auth) = (Arc::clone(exec), m.repo.clone(), auth.clone());
    let comment = format!("Merged in #{}", m.train_pr.unwrap_or_default());
    let closed = tokio::task::spawn_blocking({
        let db = Arc::clone(&s.db);
        let carried = carried.clone();
        let member = m.clone();
        let current_head = view.head.clone();
        let identity = view.identity.clone();
        move || -> Result<_, Error> {
            let write = LegacyWrite::CloseMember {
                repo: &repo,
                pr: number,
                comment: &comment,
            };
            let mut observed = carried.clone();
            observed.head_sha.clone_from(&current_head);
            let prepared = write.prepare(&permit, &observed, reader.as_ref(), &auth)?;
            prepared.verify_read(identity.as_ref())?;
            let reservation = {
                let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                db.atomically(|| -> Result<_, Error> {
                    if permit.comparison() {
                        return prepared.reserve(&db, &carried, now);
                    }
                    let observed = super::train::observe_landed_member_head(
                        &db,
                        &carried,
                        &member,
                        &current_head,
                        now,
                    )?;
                    prepared.reserve(&db, &observed, now)
                })?
            };
            prepared
                .dispatch(reservation, reader.as_ref(), &auth)
                .record(&db.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?
                .map_err(Error::from)
        }
    })
    .await
    .map_err(Error::internal)
    .and_then(std::convert::identity);
    let Err(e) = closed else {
        return true;
    };
    tracing::warn!(
        "overlordd: trains: {}: close not confirmed: {}",
        m.name(),
        e.message()
    );
    let failures = {
        let db = s.db();
        event(
            &db,
            key,
            m.slot_no,
            s.now(),
            "carried-close-failed",
            e.message(),
        )
        .and_then(|()| count_events(&db, key, m.slot_no, "carried-close-failed"))
    };
    if failures.is_ok_and(|n| n == CLOSE_FAILURES_TOLD) {
        told_orchestrator(
            s,
            train,
            "close failed",
            &format!(
                "`{}` merged without GitHub letting overlord close `{}` ({}): close it by hand with the comment \
                 \"Merged in #{}\"; Overlord will not replay an uncertain write.",
                m.train_name(),
                m.name(),
                e.message(),
                m.train_pr.unwrap_or_default()
            ),
        )
        .await;
    }
    false
}

/// How many failed closes of one carried pull request are told to the orchestrator.
const CLOSE_FAILURES_TOLD: i64 = 3;

/// `m` stays open: its current head is not in the merged train. Its slot returns on its own; both sides are told.
async fn leave_behind(s: &Swarm, key: &str, train: &Slot, m: &Member, head: &str, now: f64) {
    let name = m.name();
    let train_name = m.train_name();
    let left = carried_left_behind(&s.db(), key, m, head, now);
    match left {
        Ok(Some(back)) => {
            let head = short(head);
            told_worker(
                s,
                &back,
                "left behind",
                &format!(
                    "`{train_name}` merged without `{name}`'s head ({head}), so `{name}` stays open. Its slot is \
                     {state} on its own head; its own readiness gate applies.",
                    state = back.state.as_str()
                ),
            )
            .await;
            told_orchestrator(
                s,
                train,
                "left behind",
                &format!(
                    "`{train_name}` merged without `{name}`'s head ({head}): `{name}` stays open and its slot is {}.",
                    back.state.as_str()
                ),
            )
            .await;
        }
        Ok(None) => {}
        Err(e) => tracing::warn!("overlordd: trains {key}: {name}: {}", e.message()),
    }
}

/// The carried pull request `m` was merged (`merged`) or closed unmerged on GitHub, not by its train: its slot settles
/// as any outside merge or close, its row ends, and the train's session and the orchestrator are told.
async fn settle_outside(s: &Swarm, key: &str, train: &Slot, m: &Member, merged: bool, now: f64) {
    let name = m.name();
    let train_name = m.train_name();
    let settled = carried_settled_outside(&s.db(), key, m, merged, now);
    match settled {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => {
            tracing::warn!("overlordd: trains {key}: {name}: {}", e.message());
            return;
        }
    }
    let how = if merged { "merged" } else { "closed unmerged" };
    let then = if merged {
        "its commits are in the base already"
    } else {
        "the train branch may hold its commits: remove them from the branch if they must not merge, or `merge_train_drop` leaves it as it is"
    };
    let body = format!("`{name}` was {how} outside its train `{train_name}`: {then}.");
    if !merged {
        told_worker(s, train, "carried outside", &body).await;
    }
    told_orchestrator(s, train, "carried outside", &body).await;
}

/// One carried slot as a train round settles it: the train's slot it rides and the round's clock.
struct Carriage<'a> {
    s: &'a Swarm,
    exec: &'a Arc<dyn Exec>,
    key: &'a str,
    m: &'a Member,
    train: &'a Slot,
    now: f64,
}

/// Settle one carried slot against its train's slot and the train's pull request as read this round.
async fn settle_member(
    carriage: &Carriage<'_>,
    train_view: Option<&PrView>,
    lanes: &mut super::ecluse::Lanes,
) {
    let Carriage {
        s,
        exec,
        key,
        m,
        train,
        now,
    } = *carriage;
    let Ok(Some(carried)) = slot_of_no(&s.db(), key, m.slot_no) else {
        tracing::warn!("overlordd: trains {key}: {} has no slot", m.name());
        return;
    };
    // A slot that left the train (dropped, dissolved, cancelled) has nothing to settle here.
    let Ok(Some(_)) = super::train::carrying_slot(&s.db(), key, m.slot_no) else {
        return;
    };
    if m.pr.is_none() {
        // Ordered before its pull request exists: nothing to read until the session attaches it.
        return;
    }
    let Some((view, auth)) = pr_now(s, exec, &carried).await else {
        return;
    };
    let ended = matches!(train.state, SlotState::Expired);
    let train_merged = train.state == SlotState::Merged
        || (ended && train_view.is_some_and(|v| v.state == PrState::Merged));
    if train_merged {
        carriage
            .in_merged_train(train_view, &view, &auth, &carried, lanes)
            .await;
        return;
    }
    match view.state {
        PrState::Merged | PrState::Closed => {
            settle_outside(s, key, train, m, view.state == PrState::Merged, now).await;
        }
        PrState::Open => {
            carriage.follow_open_head(train_view, &view, &auth).await;
        }
    }
}

impl Carriage<'_> {
    /// Its train merged: counted merged in it once the train's commit holds its changes and its own pull request is
    /// closed; left behind, or settled outside, when the commit does not hold them.
    async fn in_merged_train(
        &self,
        train_view: Option<&PrView>,
        view: &PrView,
        auth: &GhAuth,
        carried: &Slot,
        lanes: &mut super::ecluse::Lanes,
    ) {
        let Some(pr) = carried.pr else { return };
        let key = self.key;
        let name = self.m.name();
        let train_name = self.m.train_name();
        let Some(train_view) =
            train_view.filter(|v| v.state == PrState::Merged && v.base == self.train.base)
        else {
            return;
        };
        let Some(sha) = train_view.merge_sha.as_deref() else {
            return;
        };
        let train_head = train_view.head.as_str();
        // The train's row is `merged` once its pull request is: what a carriage's `landed_sha` hangs off, and what makes
        // the panel draw one whose own pull request stays open as landed.
        if let Err(e) = merged_in(&self.s.db(), self.key, self.train, self.now) {
            tracing::warn!("overlordd: trains {key}: {train_name}: {}", e.message());
            return;
        }
        // Whatever the slot's state and however many rounds the close took: a carried pull request is closed or counted
        // merged only while the merged train's commit holds its changes.
        if view.state == PrState::Merged {
            settle_outside(self.s, self.key, self.train, self.m, true, self.now).await;
            return;
        }
        match train_holds(self.exec, self.m, sha, &view.head, train_head, auth, pr).await {
            Some(true) => {}
            Some(false) if view.state == PrState::Open => {
                leave_behind(self.s, self.key, self.train, self.m, &view.head, self.now).await;
                return;
            }
            Some(false) => {
                settle_outside(self.s, self.key, self.train, self.m, false, self.now).await;
                return;
            }
            None => return,
        }
        // Historical inclusion can be settled read-only. Only the unchanged compatibility route may close.
        if view.state == PrState::Open
            && view.base == carried.base
            && let Ok((_, permit)) = lanes
                .of(
                    &self.s.db,
                    self.exec,
                    &self.s.github,
                    key,
                    carried,
                    self.now,
                )
                .await
            && !close_carried(self, carried, permit, view, train_view, auth).await
        {
            return;
        }
        if let Err(e) = carried_merged(&self.s.db(), self.key, self.m, sha, self.now) {
            tracing::warn!("overlordd: trains {key}: {name}: {}", e.message());
            return;
        }
        tracing::info!("overlordd: trains {key}: {name} merged in {train_name}");
        if let Err(e) = end_member(&self.s.db(), self.key, self.m, "merged", self.now) {
            tracing::warn!("overlordd: trains {key}: {name}: {}", e.message());
        }
    }

    /// Its own pull request is open and its train has not merged: a new head the train branch already holds moves the
    /// row; one it does not is told once to the train's session and the orchestrator.
    async fn follow_open_head(&self, train_view: Option<&PrView>, view: &PrView, auth: &GhAuth) {
        let key = self.key;
        let name = self.m.name();
        let train_name = self.m.train_name();
        if view.head == self.m.head_sha
            || event_logged(
                &self.s.db(),
                self.key,
                self.m.slot_no,
                "carried-head-moved",
                &view.head,
            )
            .unwrap_or(true)
        {
            return;
        }
        if let Some(train_view) = train_view
            && holds_commit(
                self.exec.as_ref(),
                &self.m.repo,
                &view.head,
                &train_view.head,
                auth,
            )
            .unwrap_or(false)
        {
            // The train's session already merged the new commits in: the row follows.
            if let Err(e) = refresh_head(
                &self.s.db(),
                self.key,
                self.train,
                self.m.slot_no,
                &view.head,
                self.now,
            ) {
                tracing::warn!("overlordd: trains {key}: {name}: {}", e.message());
            }
            return;
        }
        if let Err(e) = event(
            &self.s.db(),
            self.key,
            self.m.slot_no,
            self.now,
            "carried-head-moved",
            &view.head,
        ) {
            tracing::warn!("overlordd: trains {key}: {name}: {}", e.message());
            return;
        }
        let head = short(&view.head);
        let body = format!(
            "`{name}`, carried by `{train_name}`, has new commits ({head}) the train branch does not hold. Merge \
             them into the train branch and push; or `merge_train_drop` it. If the train merges without them, \
             `{name}` stays open on its own slot."
        );
        told_worker(self.s, self.train, "carried head moved", &body).await;
        told_orchestrator(self.s, self.train, "carried head moved", &body).await;
    }
}

/// A train whose call ended and whose pull request then closed unmerged: what it carried is `ready` again.
async fn dissolve_closed(s: &Swarm, key: &str, train: &Slot, members: &[Member], now: f64) {
    let dissolved = {
        let db = s.db();
        db.tx(|_| dissolve_in(&db, key, train, "its train's pull request was closed", now))
    };
    if let Err(e) = dissolved {
        tracing::warn!(
            "overlordd: trains {key}: {}: {}",
            train.label(),
            e.message()
        );
        return;
    }
    let slots: Vec<i64> = members.iter().map(|m| m.slot_no).collect();
    told_orchestrator(
        s,
        train,
        "dissolved",
        &format!(
            "slot {}'s pull request was closed unmerged: what it carried ({}) is back on its own heads.",
            train.label(),
            pr_list(&slots)
        ),
    )
    .await;
    for m in members {
        let back = slot_of_no(&s.db(), key, m.slot_no).ok().flatten();
        if let Some(back) = back.filter(|slot| slot.state.is_live()) {
            let body = format!(
                "slot {} (`{}`) was carried by slot {}, which closed unmerged: your slot is {} on its own head; \
                 its own readiness gate applies.",
                back.label(),
                back.name(),
                train.label(),
                back.state.as_str()
            );
            told_worker(s, &back, "dissolved", &body).await;
        }
    }
}

/// A train declared and never attached whose driver's session retired (its task closed): nothing will finish it, so
/// overlord ends it, what it carried returns to its own head, and the orchestrator and each carried session are
/// told. A driver only gone for now (a crash being restarted) keeps its train: the panel flags it stale.
async fn end_abandoned(s: &Swarm, key: &str, now: f64) {
    let trains = match open_trains_of(&s.db(), key) {
        Ok(trains) => trains,
        Err(e) => {
            tracing::warn!("overlordd: trains {key}: {}", e.message());
            return;
        }
    };
    for train in trains
        .into_iter()
        .filter(|train| train.state == TrainState::Assembling)
    {
        match driver_retired(&s.db(), key, &train.driver) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => {
                tracing::warn!("overlordd: trains {key}: {}: {}", train.name(), e.message());
                continue;
            }
        }
        let note = format!(
            "its driver {} retired before it attached the train's pull request",
            train.driver
        );
        let (ended, back) = match end_train(&s.db(), key, train.id, &note, now) {
            Ok(done) => done,
            Err(e) => {
                tracing::warn!("overlordd: trains {key}: {}: {}", train.name(), e.message());
                continue;
            }
        };
        tracing::info!("overlordd: trains {key}: {} ended: {note}", ended.name());
        let slots: Vec<i64> = back.iter().map(|slot| slot.slot_no).collect();
        let carried = if slots.is_empty() {
            "nothing".to_owned()
        } else {
            pr_list(&slots)
        };
        let named = ended.driver_slot();
        told_orchestrator(
            s,
            &named,
            "abandoned",
            &format!(
                "The merge train `{}` declared by {} was ended: {note}. What it carried ({carried}) is back on its \
                 own heads.",
                ended.name(),
                ended.driver,
            ),
        )
        .await;
        for slot in &back {
            let body = format!(
                "slot {} (`{}`) was carried by the merge train `{}`, which overlord ended: {note}. Your slot is {} \
                 on its own head; its own readiness gate applies.",
                slot.label(),
                slot.name(),
                ended.name(),
                slot.state.as_str()
            );
            told_worker(s, slot, "abandoned", &body).await;
        }
    }
}

/// Settle every carried slot of `key`'s trains against GitHub and its train's slot, after ending the declared trains
/// nothing will finish.
pub(super) async fn settle_trains(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    now: f64,
    lanes: &mut super::ecluse::Lanes,
) {
    end_abandoned(s, key, now).await;
    let members = match active_members(&s.db(), key) {
        Ok(members) => members,
        Err(e) => {
            tracing::warn!("overlordd: trains {key}: {}", e.message());
            return;
        }
    };
    let mut trains: Vec<Vec<Member>> = Vec::new();
    for m in members {
        // A carriage of a declared train (no pull request yet) has nothing to settle against: it waits for its train's
        // pull request, and the panel reads it through its train's row.
        if m.train_pr.is_none() {
            continue;
        }
        match trains.last_mut() {
            Some(last)
                if last
                    .first()
                    .is_some_and(|f| f.repo == m.repo && f.train_id == m.train_id) =>
            {
                last.push(m);
            }
            _ => trains.push(vec![m]),
        }
    }
    for group in trains {
        let Some(first) = group.first() else {
            continue;
        };
        // The train's own slot by its id, whatever its state: a merged one is exactly what its carriages settle on.
        let train = {
            let db = s.db();
            super::train::train_of_id(&db, key, first.train_id).and_then(|found| match found {
                Some(found) => super::train::train_slot(&db, key, &found),
                None => Ok(None),
            })
        };
        let Ok(Some(train)) = train else {
            tracing::warn!(
                "overlordd: trains {key}: {} has no slot",
                first.train_name()
            );
            continue;
        };
        let train_view = pr_now(s, exec, &train).await.map(|(view, _)| view);
        let ended = train.state == SlotState::Expired;
        if ended
            && train_view
                .as_ref()
                .is_some_and(|v| v.state == PrState::Closed)
        {
            dissolve_closed(s, key, &train, &group, now).await;
            continue;
        }
        for m in &group {
            settle_member(
                &Carriage {
                    s,
                    exec,
                    key,
                    m,
                    train: &train,
                    now,
                },
                train_view.as_ref(),
                lanes,
            )
            .await;
        }
    }
}
