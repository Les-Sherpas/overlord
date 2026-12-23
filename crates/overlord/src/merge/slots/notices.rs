//! Async notices about slots to the orchestrator, the main session and slot holders.

use super::rows::Slot;
use super::transitions::MovedSlot;
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell, tell_main};
use crate::store::sessions::{orchestrator_name, read_session};
use overlord_core::Error;
use overlord_db::Db;

/// Tell the workspace's orchestrator `body` about `slot` as `[merge] #452 owner/repo#n`, from `sender` (overlord when
/// none). When it cannot be told (none runs, or its agent refuses the notice), the main session hears
/// `[overlord-merge] #452 needs you` from overlord instead. True when the orchestrator was told.
pub async fn tell_orchestrator(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    slot: &Slot,
    sender: Option<&str>,
    body: &str,
) -> Result<bool, Error> {
    tell_orchestrator_on(db, notify, &slot.workspace, &slot.subject(), sender, body).await
}

/// [`tell_orchestrator`] in workspace `key` under a `subject` of its own: `[merge] <subject>`, and the main session's
/// `[overlord-merge] <subject> needs you` when the orchestrator cannot be told.
pub async fn tell_orchestrator_on(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    key: &str,
    subject: &str,
    sender: Option<&str>,
    body: &str,
) -> Result<bool, Error> {
    let orchestrator = orchestrator_name(&lock(db), key)?;
    let why = match orchestrator.as_deref() {
        Some(o) => {
            let notice = Notice {
                tag: "merge",
                subject,
                from: sender.unwrap_or(OVERLORD),
                body,
            };
            match tell(notify, o, &notice).await {
                Ok(()) => return Ok(true),
                Err(e) => e.message().to_owned(),
            }
        }
        None => "none runs".to_owned(),
    };
    let who = orchestrator.as_deref().unwrap_or("No orchestrator");
    let needs = format!(
        "{who} could not be told ({why}): overlord starts or restarts it on its next pass. Check `status` once; once it \
         runs, message it these facts; still none, ask the user with a `done` `question` that the orchestrator is \
         down. Never call it yourself.\n\n{body}"
    );
    tell_main(
        notify,
        db,
        key,
        &Notice {
            tag: "overlord-merge",
            subject: &format!("{subject} needs you"),
            from: OVERLORD,
            body: &needs,
        },
    )
    .await?;
    Ok(false)
}

/// Tell the orchestrator, from `sender`, each slot that followed its ticket to a new session ([`move_live_slots`]): a
/// called one's call was revoked, so it calls it again once the new session marks it ready.
pub async fn tell_slots_moved(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    moved: &[MovedSlot],
    sender: Option<&str>,
) {
    for MovedSlot { from, slot, trains } in moved {
        let to = &slot.session;
        let from = if from.is_empty() { "nobody" } else { from };
        let driven = if trains.is_empty() {
            String::new()
        } else {
            let ids: Vec<String> = trains.iter().map(i64::to_string).collect();
            format!(" {to} now drives merge train {} too.", ids.join(", "))
        };
        let body = format!(
            "Slot {} of `{}` moved from {from} to {to} with its ticket: {to} now updates it and fixes what comes back.{driven}",
            slot.label(),
            slot.slug,
        );
        if let Err(e) = tell_orchestrator(db, notify, slot, sender, &body).await {
            tracing::info!(
                "merge {}: slot {} moved: orchestrator not told: {}",
                slot.workspace,
                slot.label(),
                e.message()
            );
        }
    }
}

/// Tell each moved slot's new session that the slot is now its own, and its old session that it no longer is
/// ([`move_live_slots`]): what `subject assign` sends, whose old session goes on running. A session no live row holds
/// is told nothing ([`tell_holder`]).
pub async fn tell_moved_holders(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    moved: &[MovedSlot],
) {
    for MovedSlot { from, slot, trains } in moved {
        let to = &slot.session;
        let ids: Vec<String> = trains.iter().map(i64::to_string).collect();
        let (yours, theirs) = if ids.is_empty() {
            (String::new(), String::new())
        } else {
            (
                format!(" You now drive merge train {} too.", ids.join(", ")),
                format!(" {to} now drives merge train {} too.", ids.join(", ")),
            )
        };
        let shown_from = if from.is_empty() { "nobody" } else { from };
        let new = format!(
            "Slot {} of `{}` is yours now: it came from {shown_from} with its ticket. You update it and fix what comes \
             back. Use `merge_review_start` for OMP's `/review` or `ocr delegate`, then record the verified result with `merge_review`; \
             overlord marks it ready once the review is clean and the head is green, then lands it once called.{yours}",
            slot.label(),
            slot.slug,
        );
        let old = format!(
            "Slot {} of `{}` moved to {to} with its ticket: {to} now updates it and fixes what comes back, not you.{theirs}",
            slot.label(),
            slot.slug,
        );
        let left = Slot {
            session: from.clone(),
            ..slot.clone()
        };
        for (holder, body) in [(slot, new), (&left, old)] {
            if let Err(e) = tell_worker(db, notify, holder, None, &body).await {
                tracing::info!(
                    "merge {}: slot {} moved: {} not told: {}",
                    holder.workspace,
                    holder.label(),
                    holder.session,
                    e.message()
                );
            }
        }
    }
}

/// Tell each merge train a main session's rename ended ([`crate::merge::train::end_trains_shadowed_in`]) to the session of
/// every slot it carried, ready again on its own head, and to the orchestrator.
pub async fn tell_trains_ended_by_rename(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    key: &str,
    main: &str,
    ended: &[(crate::merge::train::Train, Vec<Slot>)],
) {
    for (train, carried) in ended {
        for s in carried {
            let body = format!(
                "Slot {} (`{}`) was carried by the merge train `{}`, which ended: {} became the main session {main}, \
                 who already declares a train on {} {}.\n\nIt is ready again on its own head and merges on its own call.",
                s.label(),
                s.name(),
                train.name(),
                train.driver,
                train.repo,
                train.base,
            );
            if let Err(e) = tell_worker(db, notify, s, None, &body).await {
                tracing::info!(
                    "merge {key}: train {} ended by the main rename: {} not told: {}",
                    train.id,
                    s.session,
                    e.message()
                );
            }
        }
        let back = if carried.is_empty() {
            "It carried no slot.".to_owned()
        } else {
            let labels: Vec<String> = carried.iter().map(Slot::label).collect();
            format!(
                "Back in the queue on their own heads: {}.",
                labels.join(", ")
            )
        };
        let body = format!(
            "The main session {old} is now {main}, who already declares a merge train on {repo} {base}: {old}'s train {id} \
             there could not follow the name, so it ended. {back}",
            old = train.driver,
            repo = train.repo,
            base = train.base,
            id = train.id,
        );
        let subject = format!("merge train {}", train.name());
        if let Err(e) = tell_orchestrator_on(db, notify, key, &subject, None, &body).await {
            tracing::info!(
                "merge {key}: train {} ended by the main rename: orchestrator not told: {}",
                train.id,
                e.message()
            );
        }
    }
}

/// Tell the slot's session `body` about it as `[<slug>] merge slot: #452 owner/repo#n`, from `sender` (overlord when
/// none): [`tell_holder`]. True when told.
pub async fn tell_worker(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    slot: &Slot,
    sender: Option<&str>,
    body: &str,
) -> Result<bool, Error> {
    let subject = format!("merge slot: {}", slot.subject());
    tell_holder(db, notify, slot, &subject, sender, body).await
}

/// Tell the slot's session `body` as `[<slug>] <subject>`, from `sender` (overlord when none). A slot with no session,
/// or whose session is retired or gone, is told nothing (logged): no session acts on it. True when told.
pub async fn tell_holder(
    db: &std::sync::Mutex<Db>,
    notify: &dyn Notify,
    slot: &Slot,
    subject: &str,
    sender: Option<&str>,
    body: &str,
) -> Result<bool, Error> {
    let live = !slot.session.is_empty()
        && read_session(&lock(db), &slot.workspace, &slot.session)?
            .is_some_and(|r| r.retired_ts.is_none() && r.gone_ts.is_none());
    if !live {
        tracing::info!(
            "merge {}: slot {}: {} not told, no live session holds it: [{}] {subject}",
            slot.workspace,
            slot.label(),
            slot.session,
            slot.slug
        );
        return Ok(false);
    }
    let notice = Notice {
        tag: &slot.slug,
        subject,
        from: sender.unwrap_or(OVERLORD),
        body,
    };
    tell(notify, &slot.session, &notice).await?;
    Ok(true)
}

/// How a slot's session reaches `orchestrator` by message.
pub fn message_orchestrator(orchestrator: Option<&str>) -> String {
    orchestrator.map_or_else(
        || "message the orchestrator (`write` to its `agent://<pid>`)".to_owned(),
        |o| format!("message the orchestrator {o} (`write` to its `agent://<pid>`)"),
    )
}
