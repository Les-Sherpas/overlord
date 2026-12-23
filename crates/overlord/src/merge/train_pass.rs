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

use std::borrow::Cow;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::PrState;

use super::attach::repo_auth;
use super::gh::{PrView, close_pr_with_comment, holds_changes, holds_commit, repo_name_of_id};
use super::gh_rest::pull;
use super::pass::pr_now;
use super::repo_moves::fence_repo;
use super::slots::{
    Slot, SlotState, count_events, event, event_logged, slot_of_no, tell_orchestrator, tell_worker,
};
use super::train::{
    Member, TrainState, active_members, carried_left_behind, carried_merged,
    carried_settled_outside, dissolve_in, driver_retired, end_train, member_matches, merged_in,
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

struct SettlementPr {
    repo: String,
    stored_repo_id: Option<i64>,
    view: PrView,
    auth: GhAuth,
}

fn stored_repo_id(
    db: &overlord_db::Db,
    key: &str,
    repo: &str,
    slot_no: i64,
) -> Result<Option<i64>, Error> {
    fence_repo(db, key, repo, Some(slot_no))?
        .strip_prefix("id:")
        .map(|id| id.parse().map_err(Error::internal))
        .transpose()
}

/// A PR number belongs to its base repository, not to the current holder of a recorded name.
async fn settlement_pr(s: &Swarm, exec: &Arc<dyn Exec>, slot: &Slot) -> Option<SettlementPr> {
    let pr = slot.pr?;
    let expected_id = stored_repo_id(&s.db(), &slot.workspace, &slot.repo, slot.slot_no).ok()?;
    let mut target = Cow::Borrowed(slot);
    if let Some(id) = expected_id {
        let auth = repo_auth(&s.db, exec, &s.github, &slot.workspace, &slot.repo)
            .await
            .ok()?;
        let reader = Arc::clone(exec);
        let repo = tokio::task::spawn_blocking(move || repo_name_of_id(reader.as_ref(), id, &auth))
            .await
            .ok()?
            .ok()??;
        if !repo.eq_ignore_ascii_case(&slot.repo) {
            target.to_mut().repo = repo;
        }
    }

    let (view, auth) = pr_now(s, exec, &target).await?;
    if view.number != Some(pr) || expected_id.is_some_and(|id| view.base_repo_id != Some(id)) {
        return None;
    }
    {
        let db = s.db();
        let current = slot_of_no(&db, &slot.workspace, slot.slot_no).ok()??;
        if current.pr != Some(pr)
            || current.repo != slot.repo
            || stored_repo_id(&db, &slot.workspace, &slot.repo, slot.slot_no).ok()? != expected_id
        {
            return None;
        }
    }
    let repo = match target {
        Cow::Borrowed(slot) => slot.repo.clone(),
        Cow::Owned(slot) => slot.repo,
    };
    Some(SettlementPr {
        repo,
        stored_repo_id: expected_id,
        view,
        auth,
    })
}

/// Whether the merged train holds the carried pull request's current head: see [`holds_changes`].
/// `None` (logged) when GitHub cannot say.
async fn train_holds(
    exec: &Arc<dyn Exec>,
    repo: &str,
    merge_sha: &str,
    carried_head: &str,
    train_head: &str,
    auth: &GhAuth,
    pr: i64,
) -> Option<bool> {
    let (reader, target, pr, sha, head, train_head, auth) = (
        Arc::clone(exec),
        repo.to_owned(),
        pr,
        merge_sha.to_owned(),
        carried_head.to_owned(),
        train_head.to_owned(),
        auth.clone(),
    );
    let answer = tokio::task::spawn_blocking(move || {
        holds_changes(
            reader.as_ref(),
            &target,
            pr,
            &head,
            &train_head,
            &sha,
            &auth,
        )
    })
    .await
    .map_err(Error::internal)
    .and_then(|r| r);
    match answer {
        Ok(holds) => Some(holds),
        Err(e) => {
            tracing::warn!(
                "overlordd: trains: {repo}#{pr}: compared next round: {}",
                e.message()
            );
            None
        }
    }
}

enum ComparedCarriage {
    Changed,
    Confirmed,
    CloseFailed(Error),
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
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    m: &Member,
    train: &Slot,
    train_pr: &SettlementPr,
    now: f64,
) {
    let carried = {
        let db = s.db();
        let Ok(Some(carried)) = slot_of_no(&db, key, m.slot_no) else {
            tracing::warn!("overlordd: trains {key}: {} has no slot", m.name());
            return;
        };
        if !m.matches_attachment(&carried) || !matches!(member_matches(&db, key, m), Ok(true)) {
            return;
        }
        carried
    };
    let Some(pr) = m.pr else {
        // Ordered before its pull request exists: nothing to read until the session attaches it.
        return;
    };
    let Some(remote) = settlement_pr(s, exec, &carried).await else {
        return;
    };
    let same_repo = match (train_pr.view.base_repo_id, remote.view.base_repo_id) {
        (Some(train), Some(carried)) => train == carried,
        (None, None) => train_pr.repo.eq_ignore_ascii_case(&remote.repo),
        _ => false,
    };
    if !same_repo {
        return;
    }
    let view = &remote.view;
    let train_view = &train_pr.view;
    let carriage = Carriage {
        s,
        exec,
        key,
        m,
        train,
        now,
    };
    let ended = matches!(train.state, SlotState::Expired);
    let train_merged =
        train.state == SlotState::Merged || (ended && train_view.state == PrState::Merged);
    if train_merged {
        carriage.in_merged_train(train_view, &remote, pr).await;
        return;
    }
    match view.state {
        PrState::Merged | PrState::Closed => {
            settle_outside(s, key, train, m, view.state == PrState::Merged, now).await;
        }
        PrState::Open => {
            carriage.follow_open_head(train_view, &remote).await;
        }
    }
}

impl Carriage<'_> {
    /// Its train merged: counted merged in it once the train's commit holds its changes and its own pull request is
    /// closed; left behind, or settled outside, when the commit does not hold them.
    async fn in_merged_train(&self, train_view: &PrView, remote: &SettlementPr, pr: i64) {
        let view = &remote.view;
        let key = self.key;
        let name = self.m.name();
        let train_name = self.m.train_name();
        let Some(sha) = train_view
            .merge_sha
            .as_deref()
            .filter(|_| train_view.state == PrState::Merged)
        else {
            return;
        };
        // The train's row is `merged` once its pull request is: what a carriage's `landed_sha` hangs off, and what makes
        // the panel draw one whose own pull request stays open as landed.
        if let Err(e) = merged_in(&self.s.db(), self.key, self.train, self.now) {
            tracing::warn!("overlordd: trains {key}: {train_name}: {}", e.message());
            return;
        }
        // Whatever the slot's state and however many rounds the close took: a carried pull request is closed or counted
        // merged only while the merged train's commit holds its changes.
        if view.state != PrState::Merged {
            let Some(holds) = train_holds(
                self.exec,
                &remote.repo,
                sha,
                &view.head,
                &train_view.head,
                &remote.auth,
                pr,
            )
            .await
            else {
                return;
            };
            if !self.confirm_comparison(remote, pr, holds).await {
                return;
            }
            if !holds {
                if view.state == PrState::Open {
                    leave_behind(self.s, self.key, self.train, self.m, &view.head, self.now).await;
                } else {
                    settle_outside(self.s, self.key, self.train, self.m, false, self.now).await;
                }
                return;
            }
        }
        let merged = {
            let db = self.s.db();
            if !matches!(
                stored_repo_id(&db, key, &self.m.repo, self.m.slot_no),
                Ok(id) if id == remote.stored_repo_id
            ) {
                return;
            }
            carried_merged(&db, key, self.m, sha, self.now)
        };
        match merged {
            Ok(true) => tracing::info!("overlordd: trains {key}: {name} merged in {train_name}"),
            Ok(false) => {}
            Err(e) => tracing::warn!("overlordd: trains {key}: {name}: {}", e.message()),
        }
    }

    /// The comparison (including a patch read by PR number) is usable only if GitHub still shows that PR with the
    /// same head and state. Close a still-open PR only after authorizing the original local attachment at dispatch.
    async fn confirm_comparison(&self, remote: &SettlementPr, pr: i64, holds: bool) -> bool {
        let view = &remote.view;
        let close = holds && view.state == PrState::Open;
        if close && remote.auth.is_active() {
            tracing::warn!(
                "overlordd: trains: {}: no gh account to close it with: install overlordd's GitHub App or set github.accounts",
                self.m.name()
            );
            return false;
        }
        let reader = Arc::clone(self.exec);
        let auth = remote.auth.clone();
        let repo = remote.repo.clone();
        let base_repo_id = view.base_repo_id;
        let original_repo_id = remote.stored_repo_id;
        let db = Arc::clone(&self.s.db);
        let key = self.key.to_owned();
        let m = self.m.clone();
        let (head, state) = (view.head.clone(), view.state);
        let checked = tokio::task::spawn_blocking(move || -> Result<_, Error> {
            if close
                && let Some(id) = base_repo_id
                && !repo_name_of_id(reader.as_ref(), id, &auth)?
                    .is_some_and(|name| name.eq_ignore_ascii_case(&repo))
            {
                return Ok(ComparedCarriage::Changed);
            }
            let latest = pull(
                reader.as_ref(),
                &auth,
                &repo,
                pr,
                crate::github_quota::wall_now(),
            )?;
            if !latest.is_some_and(|p| {
                p.number == Some(pr)
                    && p.base.repository_id() == base_repo_id
                    && p.head.sha == head
                    && p.pr_state() == state
            }) {
                return Ok(ComparedCarriage::Changed);
            }
            // Serialize authorization with local writers, but never hold the writer lock over GitHub.
            let authorized = {
                let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                db.tx(|_| {
                    Ok::<_, Error>(
                        stored_repo_id(&db, &key, &m.repo, m.slot_no)? == original_repo_id
                            && member_matches(&db, &key, &m)?,
                    )
                })?
            };
            if !authorized {
                return Ok(ComparedCarriage::Changed);
            }
            if !close {
                return Ok(ComparedCarriage::Confirmed);
            }
            let number = u64::try_from(pr).map_err(Error::internal)?;
            let comment = format!("Merged in #{}", m.train_pr.unwrap_or_default());
            // GitHub's close API has no expected-head precondition; a push after the re-read can still race it.
            Ok(
                match close_pr_with_comment(reader.as_ref(), &repo, number, &comment, &auth) {
                    Ok(()) => ComparedCarriage::Confirmed,
                    Err(e) => ComparedCarriage::CloseFailed(e),
                },
            )
        })
        .await
        .map_err(Error::internal)
        .and_then(|r| r);
        match checked {
            Ok(ComparedCarriage::Confirmed) => true,
            Ok(ComparedCarriage::Changed) => false,
            Ok(ComparedCarriage::CloseFailed(e)) => {
                self.record_close_failure(&e).await;
                false
            }
            Err(e) => {
                tracing::warn!(
                    "overlordd: trains {}: {}: rechecked next round: {}",
                    self.key,
                    self.m.name(),
                    e.message()
                );
                false
            }
        }
    }

    /// Count a failed close only while the matching carriage still rides the train; tell the orchestrator once.
    async fn record_close_failure(&self, error: &Error) {
        let m = self.m;
        tracing::warn!(
            "overlordd: trains: {}: not closed, tried again next round: {}",
            m.name(),
            error.message()
        );
        let failures = {
            let db = self.s.db();
            db.tx(|_| {
                if !member_matches(&db, self.key, m)? {
                    return Ok::<_, Error>(0);
                }
                event(
                    &db,
                    self.key,
                    m.slot_no,
                    self.s.now(),
                    "carried-close-failed",
                    error.message(),
                )?;
                count_events(&db, self.key, m.slot_no, "carried-close-failed")
            })
        };
        if failures.is_ok_and(|n| n == CLOSE_FAILURES_TOLD) {
            told_orchestrator(
                self.s,
                self.train,
                "close failed",
                &format!(
                    "`{}` merged without GitHub letting overlord close `{}` ({}): close it by hand with the comment \
                     \"Merged in #{}\"; overlord keeps trying.",
                    m.train_name(),
                    m.name(),
                    error.message(),
                    m.train_pr.unwrap_or_default()
                ),
            )
            .await;
        }
    }

    /// Its own pull request is open and its train has not merged: a new head the train branch already holds moves the
    /// row; one it does not is told once to the train's session and the orchestrator.
    async fn follow_open_head(&self, train_view: &PrView, remote: &SettlementPr) {
        let view = &remote.view;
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
        if holds_commit(
            self.exec.as_ref(),
            &remote.repo,
            &view.head,
            &train_view.head,
            &remote.auth,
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
pub(super) async fn settle_trains(s: &Swarm, exec: &Arc<dyn Exec>, key: &str, now: f64) {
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
        if train.pr != first.train_pr {
            continue;
        }
        let Some(train_pr) = settlement_pr(s, exec, &train).await else {
            continue;
        };
        let ended = train.state == SlotState::Expired;
        if ended && train_pr.view.state == PrState::Closed {
            dissolve_closed(s, key, &train, &group, now).await;
            continue;
        }
        for m in &group {
            settle_member(s, exec, key, m, &train, &train_pr, now).await;
        }
    }
}
