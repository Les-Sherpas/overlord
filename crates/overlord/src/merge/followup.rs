//! A pull request that merged ahead of its review (`Slot::async_review`): its verdict, once it lands, is acted on.
//! Approving settles it. `changes` opens a follow-up task for the slot's session (the main session's to assign when
//! that session is gone), and `changes` marked severe also opens a revert pull request, which that task carries to its
//! merge. A merged slot whose review was never asked is asked now.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::json::js_trim;
use overlord_db::Db;
use rusqlite::params;
use serde_json::Value;

use super::gh::call_with;
use super::policy::gh_account;
use super::slots::{
    Review, Slot, Verdict, ask_review, async_pending_slots, counted_verdict, event,
    mark_async_settled, review_gate, tell_worker,
};
use crate::github_app::daemon::GhAuth;
use crate::notice::{Notice, OVERLORD, tell_main};
use crate::sha::short;
use crate::store::sessions::read_session;
use crate::store::tickets::{self, NewTicket, record_of};
use crate::swarm::Swarm;

const REVERT_MUTATION: &str = "mutation($id: ID!, $title: String!) { revertPullRequest(input: {pullRequestId: $id, title: $title}) { revertPullRequest { number url } } }";

/// Act on every late verdict of the workspace's tickets merged ahead of their review.
pub async fn act_on_late_verdicts(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    now: f64,
) -> Result<(), Error> {
    let pending = async_pending_slots(&s.db(), key)?;
    for t in pending {
        let verdict = {
            let db = s.db();
            let verdict = counted_verdict(&db, key, &t)?;
            if verdict.is_none() {
                let gate = review_gate(&db, key, &t.repo)?;
                ask_review(&db, key, &t, gate, now)?;
            }
            verdict
        };
        match verdict {
            None => {}
            Some(v) if v.verdict == Verdict::Approved => {
                mark_async_settled(&s.db(), key, &t, "async-approved", &v.reviewer, now)?;
            }
            Some(v) => {
                if let Err(e) = follow_up(s, exec, key, &t, &v, now).await {
                    tracing::warn!(
                        "overlordd: tickets {key}: {}: follow-up on its late verdict: {}",
                        t.name(),
                        e.message()
                    );
                }
            }
        }
    }
    Ok(())
}

/// The follow-up task's slug: stable, so a retry finds the task a failed round already opened.
fn follow_up_slug(slot: &Slot) -> String {
    format!("{}-review-pr{}", slot.slug, slot.pr.unwrap_or(0))
}

/// The revert PR a severe verdict opened earlier, when a failed round left the task unopened.
fn revert_opened(db: &Db, key: &str, slot: &Slot) -> Option<String> {
    db.conn()
        .query_row(
            "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind='revert-opened'
             ORDER BY ts DESC LIMIT 1",
            params![key, slot.slot_no],
            |r| r.get(0),
        )
        .ok()
}

async fn follow_up(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slot: &Slot,
    v: &Review,
    now: f64,
) -> Result<(), Error> {
    let revert = if v.severe {
        Some(revert_pr(s, exec, key, slot, now).await)
    } else {
        None
    };
    let live = !slot.session.is_empty()
        && read_session(&s.db(), key, &slot.session)?
            .is_some_and(|row| row.retired_ts.is_none() && row.gone_ts.is_none());
    let slug = follow_up_slug(slot);
    let revert_line = match &revert {
        Some(Ok(url)) => format!(
            "\n\nThe reviewer marked it severe, so overlord opened a revert pull request: {url}. Carry it to its merge \
             (`merge_order`, then `merge_attach`) unless a fix is faster and safe."
        ),
        Some(Err(e)) => format!(
            "\n\nThe reviewer marked it severe, but overlord could not open the revert pull request ({}): revert \
             `{}` yourself.",
            e.message(),
            slot.name()
        ),
        None => String::new(),
    };
    let body = format!(
        "{}'s review of `{}` ({}) found changes after it merged:\n\n{}{revert_line}\n\nFix them in a new pull request.",
        v.reviewer,
        slot.name(),
        short(&slot.head_sha),
        v.note
    );
    {
        let db = s.db();
        if record_of(&db, key, &slug).is_err() {
            let new = NewTicket {
                slug: &slug,
                title: &format!("Review findings on {}", slot.name()),
                body: &body,
                session: live.then_some(slot.session.as_str()),
                ..NewTicket::default()
            };
            tickets::add(&db, key, &new, now)?;
        }
        mark_async_settled(&db, key, slot, "async-changes", &slug, now)?;
    }
    let said = format!(
        "{}'s review of `{}`, which merged before it, found changes{}: task `{slug}` holds them.",
        v.reviewer,
        slot.name(),
        if v.severe { " (severe)" } else { "" }
    );
    if live {
        let to_session = format!(
            "{said}\n\nIt is queued behind your open task: close that one (`subject_close`) to start it.\n\n{body}"
        );
        if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), slot, None, &to_session).await {
            tracing::info!(
                "overlordd: tickets {key}: {}: its session not told: {}",
                slot.name(),
                e.message()
            );
        }
    } else {
        let to_main = format!(
            "{said} Its session is gone, so the task waits for you to assign it.\n\n{body}"
        );
        tell_main(
            s.notify.as_ref(),
            &s.db,
            key,
            &Notice {
                tag: "overlord-merge",
                subject: &format!("{} needs a follow-up", slot.name()),
                from: OVERLORD,
                body: &to_main,
            },
        )
        .await?;
    }
    Ok(())
}

/// Open the revert pull request of a merged ticket, once: the url an earlier round opened, else a new one.
async fn revert_pr(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slot: &Slot,
    now: f64,
) -> Result<String, Error> {
    let account = {
        let db = s.db();
        if let Some(url) = revert_opened(&db, key, slot) {
            return Ok(url);
        }
        gh_account(&db, key, &slot.repo)?
    };
    let auth = s.github.auth(exec, &slot.repo, account).await?;
    let reader = Arc::clone(exec);
    let (repo, pr) = (slot.repo.clone(), slot.pr.unwrap_or(0));
    let url =
        tokio::task::spawn_blocking(move || open_revert_pr(reader.as_ref(), &auth, &repo, pr))
            .await
            .map_err(Error::internal)??;
    event(&s.db(), key, slot.slot_no, now, "revert-opened", &url)?;
    Ok(url)
}

fn open_revert_pr(exec: &dyn Exec, auth: &GhAuth, repo: &str, pr: i64) -> Result<String, Error> {
    let env = auth.env();
    let number = pr.to_string();
    let id = exec.run(&call_with(
        &[
            "gh", "pr", "view", &number, "--repo", repo, "--json", "id", "--jq", ".id",
        ],
        env,
    ));
    let id = js_trim(&id.out).to_owned();
    if id.is_empty() {
        return Err(Error::internal(format!(
            "gh pr view {repo}#{pr}: no node id"
        )));
    }
    let title = format!("Revert {repo}#{pr}");
    let id_field = format!("id={id}");
    let title_field = format!("title={title}");
    let query = format!("query={REVERT_MUTATION}");
    let reply = exec.run(&call_with(
        &[
            "gh",
            "api",
            "graphql",
            "-f",
            &query,
            "-f",
            &id_field,
            "-f",
            &title_field,
        ],
        env,
    ));
    if reply.code != 0 {
        return Err(Error::internal(format!(
            "revertPullRequest {repo}#{pr}: {}",
            js_trim(&reply.err)
        )));
    }
    let parsed: Value = serde_json::from_str(&reply.out)
        .map_err(|e| Error::internal(format!("revertPullRequest {repo}#{pr}: {e}")))?;
    parsed
        .pointer("/data/revertPullRequest/revertPullRequest/url")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            Error::internal(format!(
                "revertPullRequest {repo}#{pr}: no pull request in the reply: {}",
                js_trim(&reply.out)
            ))
        })
}
