//! The land: what overlordd does with a called slot, so no merge waits on a model's turn. Each round of the slots pass
//! ([`super::pass`]) takes every called slot one step on, reading its pull request off GitHub as the repository's `gh`
//! account ([`decide`] picks the step from what it read):
//!
//! 1. A branch behind its base is brought up to date through GitHub's update-branch API, once per call when it is
//!    behind, and again whenever GitHub's branch protection says it must be (`BEHIND`). The merge commit GitHub makes
//!    is adopted as the slot's head ([`adopt_update`]): its first parent is the head the land updated, so it is the
//!    reviewed patch on a newer base, never a push. Each update restarts the call's deadline.
//! 2. It waits for every check on that head that gates it (`merge.ignored-checks` left out) to finish green.
//! 3. It merges through the GitHub API with the repository's method, pinned to that head: a squash's subject and body
//!    are the Conventional Commit message `merge call` checked, read again now. The mass-deletion gate runs again on
//!    that head first, and the migration steps were checked against the base this round (`migration_steps`, which
//!    sends a colliding slot back).
//!
//! What only the slot's session can fix sends the slot back to `preparing`, its session told what to do and the
//! orchestrator told it came back ([`SendBack`]): a draft, a conflict with the base, a mass deletion, a title that is
//! no Conventional Commit. A red check on the landing head settles as `ci-red` (`slots::settle`), whose notices
//! `ci_red` sends. A merge GitHub's base branch policy blocks (a required code-owner review) goes back to `ready` and
//! is the orchestrator's to raise, unless `merge.admin` lets overlord land past it for the slot's session
//! (`admin_grants::allowed`), when the merge runs and is recorded as an admin merge. The step a land is at is the
//! slot's `note` (`landing: …`), what `merge_status` and the board show.

use std::sync::Arc;

use overlord_core::Error;
use overlord_core::conventional::{MergedPr, SquashMessage, squash_message};
use overlord_core::exec::Exec;
use overlord_core::github::{Ci, CiCheck, PrState, RollupItem};
use overlord_core::json::js_trim;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::Deserialize;

use super::attach::{not_conventional, read_now, read_repo_now, squash_subject_required};
use super::ci::{ci_gating, slot_ci, uncovered};
use super::facts::head_facts;
use super::gh::{Env, call_with, gh_env};
use super::policy::{MergeMethod, gh_account};
use super::slots::{
    Settled, Slot, SlotState, event, minutes_to_seconds, settle, slot_of_no, tell_orchestrator,
    tell_worker, ttl_minutes,
};
use super::train::carried_prs;
use crate::sha::short;
use crate::swarm::Swarm;

/// The land brought the slot's branch up to date with its base: detail, the head it updated.
pub const UPDATED: &str = "land-updated";
/// The merge commit an update made became the slot's head: detail, that head.
pub const ADOPTED: &str = "land-adopted";
/// The land merged the pull request: detail, the merge commit GitHub made.
pub const MERGED: &str = "land-merged";
/// The land sent the slot back to its session: detail, `<head> <why>`.
pub const SENT_BACK: &str = "land-sent-back";
/// GitHub's base branch policy blocks the merge and `merge.admin` does not let the land past it: detail, the head.
pub const BLOCKED: &str = "land-blocked";
/// GitHub refused a merge or an update the land asked for: detail, `<head> <GitHub's words>`.
pub const REFUSED: &str = "land-refused";

/// How long a head the land's own update made may show no check at all before the land takes it for a head that has
/// none: GitHub registers the checks of a new commit a few seconds after it, CI hooks later still.
pub const CHECKS_GRACE_SECONDS: f64 = 120.0;

/// A pull request as the land reads it: `gh pr view --json` with what the merge depends on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LandView {
    pub state: PrState,
    #[serde(rename = "headRefOid")]
    pub head: String,
    #[serde(rename = "baseRefName")]
    pub base: String,
    #[serde(default)]
    pub is_draft: bool,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN` (GitHub still computing).
    #[serde(default)]
    pub mergeable: String,
    /// GitHub's `mergeStateStatus`: `BEHIND`, `BLOCKED`, `CLEAN`, `DIRTY`, `DRAFT`, `HAS_HOOKS`, `UNKNOWN`, `UNSTABLE`.
    #[serde(default)]
    pub merge_state_status: String,
    #[serde(default, rename = "statusCheckRollup")]
    pub rollup: Vec<RollupItem>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
}

const LAND_FIELDS: &str =
    "state,headRefOid,baseRefName,isDraft,mergeable,mergeStateStatus,statusCheckRollup,title,body";

fn read_view(exec: &dyn Exec, env: &Env, repo: &str, pr: i64) -> Result<LandView, Error> {
    let number = pr.to_string();
    let read = exec.run(&call_with(
        &[
            "gh",
            "pr",
            "view",
            &number,
            "--repo",
            repo,
            "--json",
            LAND_FIELDS,
        ],
        env,
    ));
    if read.code != 0 {
        return Err(Error::internal(format!(
            "gh pr view {repo}#{pr}: {}",
            js_trim(&read.err)
        )));
    }
    serde_json::from_str(&read.out)
        .map_err(|e| Error::internal(format!("gh pr view {repo}#{pr}: malformed reply: {e}")))
}

/// How many commits `base` has that `head` lacks.
fn behind_by(exec: &dyn Exec, env: &Env, repo: &str, base: &str, head: &str) -> Result<i64, Error> {
    let path = format!("repos/{repo}/compare/{base}...{head}");
    let read = exec.run(&call_with(&["gh", "api", &path, "--jq", ".behind_by"], env));
    if read.code != 0 {
        return Err(Error::internal(format!(
            "gh api {path}: {}",
            js_trim(&read.err)
        )));
    }
    js_trim(&read.out).parse().map_err(|_| {
        Error::internal(format!(
            "gh api {path}: behind_by is no number: {:?}",
            read.out
        ))
    })
}

/// The parents of commit `sha`, first parent first.
fn parents(exec: &dyn Exec, env: &Env, repo: &str, sha: &str) -> Result<Vec<String>, Error> {
    let path = format!("repos/{repo}/commits/{sha}");
    let read = exec.run(&call_with(
        &["gh", "api", &path, "--jq", "[.parents[].sha] | join(\" \")"],
        env,
    ));
    if read.code != 0 {
        return Err(Error::internal(format!(
            "gh api {path}: {}",
            js_trim(&read.err)
        )));
    }
    Ok(js_trim(&read.out)
        .split_whitespace()
        .map(str::to_owned)
        .collect())
}

/// What GitHub answered an update-branch or a merge the land asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    /// Done: for a merge, the commit it made.
    Done(String),
    /// The branch conflicts with its base.
    Conflict(String),
    /// Refused for another reason, in GitHub's words.
    Refused(String),
}

fn refused_text(err: &str) -> String {
    let text = js_trim(err);
    if text.is_empty() {
        "no reason given".to_owned()
    } else {
        text.to_owned()
    }
}

/// `PUT /repos/<repo>/pulls/<pr>/update-branch`, pinned to `head`: GitHub merges the base into the branch.
fn update_branch(exec: &dyn Exec, env: &Env, repo: &str, pr: i64, head: &str) -> Asked {
    let path = format!("repos/{repo}/pulls/{pr}/update-branch");
    let expected = format!("expected_head_sha={head}");
    let ran = exec.run(&call_with(
        &["gh", "api", "-X", "PUT", &path, "-f", &expected],
        env,
    ));
    if ran.code == 0 {
        return Asked::Done(String::new());
    }
    let why = refused_text(&ran.err);
    if why.to_ascii_lowercase().contains("conflict") {
        Asked::Conflict(why)
    } else {
        Asked::Refused(why)
    }
}

#[derive(Deserialize)]
struct MergeReply {
    sha: String,
}

/// `PUT /repos/<repo>/pulls/<pr>/merge` by `method`, pinned to `head`, with `message` for a squash.
fn merge_pr(
    exec: &dyn Exec,
    env: &Env,
    repo: &str,
    pr: i64,
    head: &str,
    method: MergeMethod,
    message: Option<&SquashMessage>,
) -> Asked {
    let path = format!("repos/{repo}/pulls/{pr}/merge");
    let mut fields = vec![
        format!("merge_method={}", method.as_str()),
        format!("sha={head}"),
    ];
    if let Some(m) = message {
        fields.push(format!("commit_title={}", m.subject));
        if !m.body.is_empty() {
            fields.push(format!("commit_message={}", m.body));
        }
    }
    let mut argv: Vec<&str> = vec!["gh", "api", "-X", "PUT", &path];
    for f in &fields {
        argv.push("-f");
        argv.push(f);
    }
    let ran = exec.run(&call_with(&argv, env));
    if ran.code != 0 {
        let why = refused_text(&ran.err);
        return if why.to_ascii_lowercase().contains("conflict") {
            Asked::Conflict(why)
        } else {
            Asked::Refused(why)
        };
    }
    match serde_json::from_str::<MergeReply>(&ran.out) {
        Ok(reply) => Asked::Done(reply.sha),
        Err(e) => Asked::Refused(format!("merged, but its reply is malformed: {e}")),
    }
}

/// What the land knows of a called slot this round, the input of [`decide`].
#[derive(Debug, Clone, PartialEq)]
pub struct LandFacts<'a> {
    pub view: &'a LandView,
    /// The gating checks on the head, the red ones an override on that head covers left out.
    pub ci: &'a Ci,
    /// How many commits the base has that the head lacks; `None` when not read (an update already ran this call).
    pub behind_by: Option<i64>,
    /// The land already brought the branch up to date during this call.
    pub updated_this_call: bool,
    /// The files the head changes were read (`merge_head_facts`): the migration check ran on it.
    pub head_facts_read: bool,
    /// Seconds since the land adopted this head from its own update; `None` for a head the session pushed.
    pub adopted_ago: Option<f64>,
    /// `merge.admin` lets the land merge past a blocking base branch policy for this slot.
    pub admin_allowed: bool,
}

/// What only the slot's session can fix: the slot goes back to `preparing`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendBack {
    Draft,
    /// The branch conflicts with its base, in GitHub's words when it gave them.
    Conflict(String),
    /// The mass-deletion gate's refusal.
    MassDeletion(String),
    /// Why the title or a `Changelog:` line is no Conventional Commit, and its fix.
    NotConventional(String),
}

impl SendBack {
    /// The short reason, as the slot's note, its event and the orchestrator's notice say it.
    fn reason(&self, base: &str) -> String {
        match self {
            SendBack::Draft => "its pull request is a draft".to_owned(),
            SendBack::Conflict(_) => format!("it conflicts with {base}"),
            SendBack::MassDeletion(_) => "its head deletes the repository".to_owned(),
            SendBack::NotConventional(_) => {
                "its squash message is no Conventional Commit".to_owned()
            }
        }
    }

    /// What the slot's session is told to do.
    fn worker_body(&self, t: &Slot) -> String {
        let label = t.label();
        let pr = t.pr.unwrap_or(0);
        let fix = match self {
            SendBack::Draft => format!(
                "its pull request is a draft, which overlord never lands. Mark it ready for review (`gh pr ready {pr} \
                 --repo {}`), then mark the slot ready again (`merge_update` with `ready: true`).",
                t.repo
            ),
            SendBack::Conflict(why) => format!(
                "it conflicts with {base} ({why}). `git fetch origin` and `git rebase origin/{base}`, resolve every \
                 conflict, rerun your gate, `git push --force-with-lease`, give the slot its new `head` (`merge_update`) \
                 and mark it ready again once every check on it is green.",
                base = t.base
            ),
            SendBack::MassDeletion(refusal) => format!("{refusal} Then mark it ready again."),
            SendBack::NotConventional(why) => {
                format!("{why}; then mark it ready again (`merge_update` with `ready: true`).")
            }
        };
        format!("slot {label} came back from its land: {fix}")
    }
}

/// The land's next step for a called slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LandStep {
    /// Nothing to do this round: why, as the slot's note says it.
    Wait(String),
    /// Bring the branch up to date with its base.
    Update,
    /// Its checks are red: it settles `ci-red`.
    Red(Vec<CiCheck>),
    /// Back to the slot's session.
    SendBack(SendBack),
    /// GitHub's base branch policy blocks the merge and `merge.admin` does not let the land past it.
    Blocked,
    /// Merge it now.
    Merge,
}

/// The land's next step from what it read. Pure: the order of the checks is the land's contract.
pub fn decide(f: &LandFacts<'_>) -> LandStep {
    let v = f.view;
    if v.state != PrState::Open {
        return LandStep::Wait(format!(
            "its pull request is {}",
            v.state.as_str().to_ascii_lowercase()
        ));
    }
    if v.is_draft || v.merge_state_status == "DRAFT" {
        return LandStep::SendBack(SendBack::Draft);
    }
    if v.mergeable == "CONFLICTING" || v.merge_state_status == "DIRTY" {
        return LandStep::SendBack(SendBack::Conflict(String::new()));
    }
    let behind = f.behind_by.is_some_and(|n| n > 0);
    if v.merge_state_status == "BEHIND" || (!f.updated_this_call && behind) {
        return LandStep::Update;
    }
    if f.ci.is_red() {
        return LandStep::Red(f.ci.red.clone());
    }
    if !f.ci.pending.is_empty() {
        return LandStep::Wait(format!(
            "waiting for {} on {}",
            plural(f.ci.pending.len(), "check"),
            short(&v.head)
        ));
    }
    if f.ci.total == 0 && f.adopted_ago.is_some_and(|ago| ago < CHECKS_GRACE_SECONDS) {
        return LandStep::Wait(format!("waiting for checks to start on {}", short(&v.head)));
    }
    if v.mergeable == "UNKNOWN" || v.merge_state_status == "UNKNOWN" {
        return LandStep::Wait("GitHub is still working out whether it merges".to_owned());
    }
    if !f.head_facts_read {
        return LandStep::Wait(format!("reading what {} changes", short(&v.head)));
    }
    if v.merge_state_status == "BLOCKED" && !f.admin_allowed {
        return LandStep::Blocked;
    }
    LandStep::Merge
}

fn plural(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

/// When the newest event `kind` with `detail` was logged on slot `slot_no` at or after `since`; `None` when none was.
fn event_since(
    db: &Db,
    key: &str,
    slot_no: i64,
    kind: &str,
    detail: Option<&str>,
    since: f64,
) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND ts>=?4
               AND (?5 IS NULL OR detail=?5)",
            params![key, slot_no, kind, since, detail],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
}

/// Adopt `github_head` as called slot `t`'s head when the land's own update made it: an update of `t`'s head was asked
/// during this call, and `github_head` is a merge commit whose first parent is that head. The call's deadline restarts,
/// and an override of red checks on the old head carries over. True when adopted; any other move of a called slot's
/// head is a push, which `slots::settlement` sends back to `preparing`.
pub async fn adopt_update(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    t: &Slot,
    github_head: &str,
    now: f64,
) -> Result<bool, Error> {
    if t.state != SlotState::Called
        || github_head == t.head_sha
        || !crate::sha::is_sha40(github_head)
    {
        return Ok(false);
    }
    let account = {
        let db = s.db();
        let since = t.called_ts.unwrap_or(f64::MAX);
        if event_since(
            &db,
            &t.workspace,
            t.slot_no,
            UPDATED,
            Some(&t.head_sha),
            since,
        )?
        .is_none()
        {
            return Ok(false);
        }
        gh_account(&db, &t.workspace, &t.repo)?
    };
    let (reader, repo, head) = (Arc::clone(exec), t.repo.clone(), github_head.to_owned());
    let read = tokio::task::spawn_blocking(move || {
        let env = gh_env(reader.as_ref(), account.as_deref())?;
        parents(reader.as_ref(), &env, &repo, &head)
    })
    .await
    .map_err(Error::internal)??;
    if read.len() != 2 || read.first() != Some(&t.head_sha) {
        return Ok(false);
    }
    let db = s.db();
    let ttl = ttl_minutes(&db, &t.workspace)?;
    let expires = now + minutes_to_seconds(ttl)?;
    db.tx(|_| -> Result<bool, Error> {
        let written = db.conn().execute(
            "UPDATE merge_slot SET head_sha=?1, expires_ts=?2, updated_ts=?3,
                    ci_override_head=CASE WHEN ci_override_head=?4 THEN ?1 ELSE ci_override_head END,
                    note=?7
              WHERE workspace=?5 AND slot_no=?6 AND state='called' AND head_sha=?4",
            params![
                github_head,
                expires,
                now,
                t.head_sha,
                t.workspace,
                t.slot_no,
                format!("landing: {} is up to date with {}", short(github_head), t.base)
            ],
        )?;
        if written == 0 {
            return Ok(false);
        }
        event(&db, &t.workspace, t.slot_no, now, ADOPTED, github_head)?;
        Ok(true)
    })
}

/// Set a called slot's note to `landing: <text>` while it still lands `head`; never touches `updated_ts`, so a settle
/// that read the row before still applies.
fn note_step(db: &Db, t: &Slot, text: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE merge_slot SET note=?1 WHERE workspace=?2 AND slot_no=?3 AND state='called' AND head_sha=?4",
        params![format!("landing: {text}"), t.workspace, t.slot_no, t.head_sha],
    )?;
    Ok(())
}

/// Take called slot `slot_no` one step on its land; every failure is logged and the next round tries again.
pub async fn land_slot(s: &Swarm, exec: &Arc<dyn Exec>, key: &str, slot_no: i64, now: f64) {
    if let Err(e) = land(s, exec, key, slot_no, now).await {
        tracing::info!("overlordd: slots {key}: #{slot_no}: land: {}", e.message());
    }
}

async fn land(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slot_no: i64,
    now: f64,
) -> Result<(), Error> {
    let (t, pr, account, ignored, covered, updated_this_call, adopted_ago) = {
        let db = s.db();
        let Some(t) = slot_of_no(&db, key, slot_no)?.filter(|t| t.state == SlotState::Called)
        else {
            return Ok(());
        };
        let Some(pr) = t.pr else {
            return Ok(());
        };
        let since = t.called_ts.unwrap_or(f64::MAX);
        let updated = event_since(&db, key, slot_no, UPDATED, None, since)?.is_some();
        let adopted =
            event_since(&db, key, slot_no, ADOPTED, Some(&t.head_sha), since)?.map(|ts| now - ts);
        let covered =
            slot_ci(&db, key, slot_no)?.map_or_default(|c| c.covered_on(&t.head_sha).to_vec());
        let account = gh_account(&db, key, &t.repo)?;
        let ignored = super::gh::ignored_checks(&db, key)?;
        (t, pr, account, ignored, covered, updated, adopted)
    };
    let (reader, repo, head, who) = (
        Arc::clone(exec),
        t.repo.clone(),
        t.head_sha.clone(),
        account.clone(),
    );
    let (view, behind) =
        tokio::task::spawn_blocking(move || -> Result<(LandView, Option<i64>), Error> {
            let env = gh_env(reader.as_ref(), who.as_deref())?;
            let view = read_view(reader.as_ref(), &env, &repo, pr)?;
            let behind = if updated_this_call || view.head != head || view.state != PrState::Open {
                None
            } else {
                Some(behind_by(
                    reader.as_ref(),
                    &env,
                    &repo,
                    &view.base,
                    &view.head,
                )?)
            };
            Ok((view, behind))
        })
        .await
        .map_err(Error::internal)??;
    // A head that moved is the settle's (`adopt_update`, else back to preparing), never merged here.
    if view.head != t.head_sha {
        return Ok(());
    }
    let gating = ci_gating(&view.rollup, &ignored);
    let ci = Ci {
        red: uncovered(&gating.red, &covered),
        ..gating
    };
    let (facts_read, admin_allowed) = {
        let db = s.db();
        (
            head_facts(&db, key, &t.repo, pr, &t.head_sha)?.is_some(),
            super::admin_grants::allowed(&db, key, &t.repo, pr, Some(&t.session), now)?,
        )
    };
    let step = decide(&LandFacts {
        view: &view,
        ci: &ci,
        behind_by: behind,
        updated_this_call,
        head_facts_read: facts_read,
        adopted_ago,
        admin_allowed,
    });
    match step {
        LandStep::Wait(text) => note_step(&s.db(), &t, &text),
        LandStep::Red(checks) => {
            settle(
                &s.db(),
                key,
                &t,
                &Settled::CiRed {
                    head: t.head_sha.clone(),
                    checks,
                },
                now,
            )?;
            Ok(())
        }
        LandStep::SendBack(why) => send_back(s, &t, &why, now).await,
        LandStep::Blocked => blocked(s, &t, now).await,
        LandStep::Update => update(s, exec, &t, pr, account, now).await,
        LandStep::Merge => merge(s, exec, &t, pr, &view, account, now).await,
    }
}

async fn update(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    t: &Slot,
    pr: i64,
    account: Option<String>,
    now: f64,
) -> Result<(), Error> {
    let (reader, repo, head) = (Arc::clone(exec), t.repo.clone(), t.head_sha.clone());
    let asked = tokio::task::spawn_blocking(move || -> Result<Asked, Error> {
        let env = gh_env(reader.as_ref(), account.as_deref())?;
        Ok(update_branch(reader.as_ref(), &env, &repo, pr, &head))
    })
    .await
    .map_err(Error::internal)??;
    match asked {
        Asked::Done(_) => {
            let db = s.db();
            let ttl = ttl_minutes(&db, &t.workspace)?;
            let expires = now + minutes_to_seconds(ttl)?;
            db.tx(|_| -> Result<(), Error> {
                db.conn().execute(
                    "UPDATE merge_slot SET expires_ts=?1, updated_ts=?2, note=?3
                      WHERE workspace=?4 AND slot_no=?5 AND state='called' AND head_sha=?6",
                    params![
                        expires,
                        now,
                        format!(
                            "landing: bringing {} up to date with {}",
                            short(&t.head_sha),
                            t.base
                        ),
                        t.workspace,
                        t.slot_no,
                        t.head_sha
                    ],
                )?;
                event(&db, &t.workspace, t.slot_no, now, UPDATED, &t.head_sha)
            })
        }
        Asked::Conflict(why) => send_back(s, t, &SendBack::Conflict(why), now).await,
        Asked::Refused(why) => refused(s, t, "update its branch", &why, now).await,
    }
}

async fn merge(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    t: &Slot,
    pr: i64,
    view: &LandView,
    account: Option<String>,
    now: f64,
) -> Result<(), Error> {
    let key = t.workspace.as_str();
    if let Some(refusal) =
        super::mass_deletion::gate(&s.db, exec, key, t, Some(&t.head_sha), "cannot merge").await?
    {
        return send_back(s, t, &SendBack::MassDeletion(refusal), now).await;
    }
    let method = read_repo_now(&s.db, exec, key, &t.repo).await?.method;
    let message = if squash_subject_required(&s.db(), key, &t.repo, method)? {
        let carried = carried_prs(&s.db(), key, &t.repo, pr)?;
        let mut views = Vec::with_capacity(carried.len());
        for c in carried {
            views.push((c, read_now(&s.db, exec, key, &t.repo, c).await?));
        }
        let carried: Vec<MergedPr<'_>> = views.iter().map(|(c, v)| v.merged_as(*c)).collect();
        let own = MergedPr {
            number: pr,
            title: &view.title,
            body: &view.body,
        };
        match squash_message(&own, &carried) {
            Ok(m) => Some(m),
            Err(e) => {
                let why = SendBack::NotConventional(not_conventional(&t.repo, &e));
                return send_back(s, t, &why, now).await;
            }
        }
    } else {
        None
    };
    let admin = view.merge_state_status == "BLOCKED";
    let (reader, repo, head) = (Arc::clone(exec), t.repo.clone(), t.head_sha.clone());
    let asked = tokio::task::spawn_blocking(move || -> Result<Asked, Error> {
        let env = gh_env(reader.as_ref(), account.as_deref())?;
        Ok(merge_pr(
            reader.as_ref(),
            &env,
            &repo,
            pr,
            &head,
            method,
            message.as_ref(),
        ))
    })
    .await
    .map_err(Error::internal)??;
    match asked {
        Asked::Done(sha) => {
            let db = s.db();
            note_step(&db, t, &format!("merged as {}", short(&sha)))?;
            event(&db, key, t.slot_no, now, MERGED, &sha)?;
            if admin {
                super::admin_grants::record_merge(&db, key, &t.session, &t.repo, pr, now)?;
            }
            tracing::info!(
                "overlordd: slots {key}: {} landed {} as {sha}",
                t.label(),
                t.name()
            );
            Ok(())
        }
        Asked::Conflict(why) => send_back(s, t, &SendBack::Conflict(why), now).await,
        Asked::Refused(why) => refused(s, t, "merge it", &why, now).await,
    }
}

/// Send called slot `t` back to its session: `preparing` on its head, its session told what to fix, the orchestrator
/// that it came back. Nothing when the row changed since it was read.
async fn send_back(s: &Swarm, t: &Slot, why: &SendBack, now: f64) -> Result<(), Error> {
    let reason = why.reason(&t.base);
    let written = {
        let db = s.db();
        db.tx(|_| -> Result<bool, Error> {
            let written = db.conn().execute(
                "UPDATE merge_slot SET state='preparing', note=?1, phase_ts=?2, updated_ts=?2
                  WHERE workspace=?3 AND slot_no=?4 AND state='called' AND head_sha=?5",
                params![
                    format!("sent back from its land: {reason}"),
                    now,
                    t.workspace,
                    t.slot_no,
                    t.head_sha
                ],
            )?;
            if written > 0 {
                event(
                    &db,
                    &t.workspace,
                    t.slot_no,
                    now,
                    SENT_BACK,
                    &format!("{} {reason}", t.head_sha),
                )?;
            }
            Ok(written > 0)
        })?
    };
    if !written {
        return Ok(());
    }
    if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), t, None, &why.worker_body(t)).await {
        tracing::warn!(
            "overlordd: slots {}: {}: sent back: its session not told: {}",
            t.workspace,
            t.label(),
            e.message()
        );
    }
    let body = format!(
        "slot {} (`{}`) came back from its land to its session: {reason}. It is preparing until its session fixes it \
         and marks it ready again; call it then.",
        t.label(),
        t.name()
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), t, None, &body).await {
        tracing::warn!(
            "overlordd: slots {}: {}: sent back: nobody told: {}",
            t.workspace,
            t.label(),
            e.message()
        );
    }
    Ok(())
}

/// Called slot `t`'s merge is blocked by its base's branch policy: back to `ready`, the orchestrator told to raise it.
async fn blocked(s: &Swarm, t: &Slot, now: f64) -> Result<(), Error> {
    let level = {
        let db = s.db();
        let level = super::admin_grants::level(&db, &t.workspace)?;
        let written = db.tx(|_| -> Result<usize, Error> {
            let written = db.conn().execute(
                "UPDATE merge_slot SET state='ready', called_ts=NULL, expires_ts=NULL, note=?1, phase_ts=?2, updated_ts=?2
                  WHERE workspace=?3 AND slot_no=?4 AND state='called' AND head_sha=?5",
                params![
                    format!("blocked by {}'s branch policy", t.base),
                    now,
                    t.workspace,
                    t.slot_no,
                    t.head_sha
                ],
            )?;
            if written > 0 {
                event(&db, &t.workspace, t.slot_no, now, BLOCKED, &t.head_sha)?;
            }
            Ok(written)
        })?;
        if written == 0 {
            return Ok(());
        }
        level
    };
    let body = format!(
        "slot {} (`{}`) is ready again, unmerged: GitHub's branch policy on {} blocks its merge (a required review or \
         check it does not meet), and `merge.admin` (`{level}`) does not let overlord land it past that for {}. Tell \
         the main session (`BLOCKED:`) the slot and its pull request: it lands once the user gives {} that yes \
         (`merge admin ask`) or the policy is met. Call it again then.",
        t.label(),
        t.name(),
        t.base,
        t.session,
        t.session
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), t, None, &body).await {
        tracing::warn!(
            "overlordd: slots {}: {}: blocked: nobody told: {}",
            t.workspace,
            t.label(),
            e.message()
        );
    }
    Ok(())
}

/// GitHub refused what the land asked (`doing`): the slot stays called and the next round asks again; the orchestrator
/// is told once per head and refusal.
async fn refused(s: &Swarm, t: &Slot, doing: &str, why: &str, now: f64) -> Result<(), Error> {
    let detail = format!("{} {why}", t.head_sha);
    let first = {
        let db = s.db();
        note_step(&db, t, &format!("GitHub refused to {doing}: {why}"))?;
        let first = !super::slots::event_logged(&db, &t.workspace, t.slot_no, REFUSED, &detail)?;
        if first {
            event(&db, &t.workspace, t.slot_no, now, REFUSED, &detail)?;
        }
        first
    };
    if first {
        let body = format!(
            "slot {} (`{}`): GitHub refused to {doing} on {}: {why}. Overlord asks again each round until its call runs \
             out; `merge_revoke` it if it cannot land.",
            t.label(),
            t.name(),
            short(&t.head_sha)
        );
        if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), t, None, &body).await {
            tracing::warn!(
                "overlordd: slots {}: {}: refused: nobody told: {}",
                t.workspace,
                t.label(),
                e.message()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn view(mergeable: &str, status: &str) -> LandView {
        LandView {
            state: PrState::Open,
            head: HEAD.to_owned(),
            base: "main".to_owned(),
            is_draft: false,
            mergeable: mergeable.to_owned(),
            merge_state_status: status.to_owned(),
            rollup: Vec::new(),
            title: "fix: x".to_owned(),
            body: String::new(),
        }
    }

    fn green() -> Ci {
        Ci {
            total: 2,
            ..Ci::default()
        }
    }

    fn facts<'a>(view: &'a LandView, ci: &'a Ci) -> LandFacts<'a> {
        LandFacts {
            view,
            ci,
            behind_by: Some(0),
            updated_this_call: false,
            head_facts_read: true,
            adopted_ago: None,
            admin_allowed: false,
        }
    }

    fn check(name: &str) -> CiCheck {
        CiCheck {
            name: name.to_owned(),
            url: String::new(),
        }
    }

    #[test]
    fn an_up_to_date_green_clean_head_merges() {
        let (v, ci) = (view("MERGEABLE", "CLEAN"), green());
        assert_eq!(decide(&facts(&v, &ci)), LandStep::Merge);
    }

    #[test]
    fn a_head_behind_its_base_is_updated_once_per_call_and_again_only_when_github_demands_it() {
        let (v, ci) = (view("MERGEABLE", "CLEAN"), green());
        let behind = LandFacts {
            behind_by: Some(3),
            ..facts(&v, &ci)
        };
        assert_eq!(decide(&behind), LandStep::Update);
        let after = LandFacts {
            behind_by: None,
            updated_this_call: true,
            ..facts(&v, &ci)
        };
        assert_eq!(decide(&after), LandStep::Merge);
        let strict = view("MERGEABLE", "BEHIND");
        let demanded = LandFacts {
            updated_this_call: true,
            ..facts(&strict, &ci)
        };
        assert_eq!(decide(&demanded), LandStep::Update);
    }

    #[test]
    fn a_conflict_or_a_draft_goes_back_to_the_session_before_anything_else() {
        let ci = Ci {
            red: vec![check("rust")],
            ..green()
        };
        let conflicting = view("CONFLICTING", "DIRTY");
        assert_eq!(
            decide(&LandFacts {
                behind_by: Some(4),
                ..facts(&conflicting, &ci)
            }),
            LandStep::SendBack(SendBack::Conflict(String::new()))
        );
        let draft = LandView {
            is_draft: true,
            ..view("MERGEABLE", "DRAFT")
        };
        assert_eq!(
            decide(&facts(&draft, &ci)),
            LandStep::SendBack(SendBack::Draft)
        );
    }

    #[test]
    fn red_checks_settle_red_and_running_ones_wait() {
        let v = view("MERGEABLE", "UNSTABLE");
        let red = Ci {
            red: vec![check("rust")],
            pending: vec![check("web")],
            total: 2,
        };
        assert_eq!(decide(&facts(&v, &red)), LandStep::Red(vec![check("rust")]));
        let running = Ci {
            pending: vec![check("web"), check("rust")],
            ..green()
        };
        assert_eq!(
            decide(&facts(&v, &running)),
            LandStep::Wait("waiting for 2 checks on aaaaaaa".to_owned())
        );
    }

    #[test]
    fn a_fresh_updated_head_with_no_check_yet_waits_for_its_checks_to_register() {
        let v = view("MERGEABLE", "CLEAN");
        let none = Ci::default();
        let fresh = LandFacts {
            adopted_ago: Some(10.0),
            ..facts(&v, &none)
        };
        assert_eq!(
            decide(&fresh),
            LandStep::Wait("waiting for checks to start on aaaaaaa".to_owned())
        );
        let later = LandFacts {
            adopted_ago: Some(CHECKS_GRACE_SECONDS),
            ..facts(&v, &none)
        };
        assert_eq!(
            decide(&later),
            LandStep::Merge,
            "a repository with no CI lands"
        );
    }

    #[test]
    fn unknown_mergeability_and_unread_files_wait() {
        let ci = green();
        let unknown = view("UNKNOWN", "UNKNOWN");
        assert!(matches!(decide(&facts(&unknown, &ci)), LandStep::Wait(_)));
        let v = view("MERGEABLE", "CLEAN");
        let unread = LandFacts {
            head_facts_read: false,
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&unread),
            LandStep::Wait("reading what aaaaaaa changes".to_owned())
        );
    }

    #[test]
    fn a_policy_block_holds_the_land_unless_merge_admin_lets_it_past() {
        let (v, ci) = (view("MERGEABLE", "BLOCKED"), green());
        assert_eq!(decide(&facts(&v, &ci)), LandStep::Blocked);
        let allowed = LandFacts {
            admin_allowed: true,
            ..facts(&v, &ci)
        };
        assert_eq!(decide(&allowed), LandStep::Merge);
    }
}
