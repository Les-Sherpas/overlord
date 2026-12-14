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
//!    that head first.
//!
//! Before any of these, a head that changes a sequenced path its base changed since the branch point
//! (`super::sequenced`, checked this round) is renumbered, never sent back: the land asks the orchestrator once per
//! head ([`RENUMBER_ASKED`]) to rebase the branch on its base, renumber the pull request's own entries after the base's
//! last one, run the repository's check and push one fix-up commit, the one push the guard lets the orchestrator make
//! (`guard::facts`, `renumber_push`). The head that push makes is adopted as the landing head ([`adopt_renumber`],
//! [`RENUMBERED`]); its review is asked (a delta review of what changed since the approved head) and the land merges
//! it only once that review approved it and its checks are green.
//!
//! What only the slot's session can fix sends the slot back to `preparing`, its session told what to do and the
//! orchestrator told it came back ([`SendBack`]): a draft, a conflict with the base, a mass deletion, a title that is
//! no Conventional Commit. A red check on the landing head settles as `ci-red` (`slots::settle`), whose notices
//! `ci_red` sends. A merge GitHub's base branch policy blocks (a required code-owner review) goes back to `ready` and
//! is the orchestrator's to raise, unless `merge.admin` lets overlord land past it for the slot's session
//! (`admin_grants::allowed`), when the merge runs and is recorded as an admin merge. The step a land is at is the
//! slot's `note` (`landing: …`), what `merge_status` and the board show.
//!
//! A repository `merge.github-queue` lists lands through GitHub's merge queue instead ([`QueueView`]): no update and
//! no merge, the land enqueues the green, approved head (`enqueuePullRequest`, pinned to it) and GitHub tests it on
//! top of its base and of the pull requests queued ahead of it, then merges it; the settle sees it merged. While it is
//! queued the call's deadline keeps restarting. One GitHub removes from its queue goes back to its session with
//! GitHub's reason ([`SendBack::Dequeued`]); one whose call ends while it is queued is taken out ([`dequeue_ended`]).
//! The queue takes no commit message: a squash takes the repository's default, which must be the pull request's title
//! and description, so the nested commits the squash message would carry are written into the pull request's body
//! first (`conventional::queue_body`).

use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::Error;
use overlord_core::conventional::{
    MergedPr, SquashMessage, nested_commits, queue_body, squash_message,
};
use overlord_core::exec::Exec;
use overlord_core::github::{Ci, CiCheck, PrState, RollupItem};
use overlord_core::json::js_trim;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::Deserialize;

use super::attach::{not_conventional, read_now, read_repo_now, squash_subject_required};
use super::ci::{ci_gating, slot_ci, uncovered};
use super::facts::head_facts;
use super::gh::RepoFacts;
use super::gh::{Env, call_with, gh_env};
use super::policy::{MergeMethod, gh_account, github_queue};
use super::sequenced::{Collision, Sequenced};
use super::slots::{
    ReviewState, Settled, Slot, SlotState, event, minutes_to_seconds, review_gate, review_state,
    settle, slot_of_no, tell_orchestrator, tell_worker, ttl_minutes,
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
/// The land asked the orchestrator to renumber the head's sequenced entry: detail, `<head> <branch> <entry>`.
pub const RENUMBER_ASKED: &str = "land-renumber-asked";
/// The orchestrator's renumber fix-up became the slot's head: detail, that head.
pub const RENUMBERED: &str = "land-renumbered";
/// The land put the pull request in GitHub's merge queue: detail, `<head> <when GitHub queued it, in its own time>`.
pub const ENQUEUED: &str = "land-enqueued";
/// The land took the pull request out of GitHub's merge queue, its call over: detail, `<head> <why>`.
pub const DEQUEUED: &str = "land-dequeued";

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
    /// The pull request's head branch: the one branch a renumber may push to.
    #[serde(default, rename = "headRefName")]
    pub branch: String,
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

const LAND_FIELDS: &str = "state,headRefOid,baseRefName,headRefName,isDraft,mergeable,mergeStateStatus,\
                           statusCheckRollup,title,body";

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

/// A pull request as GitHub's merge queue holds it: its node id (what the queue's mutations name), its entry while it
/// is queued, and the last time it was removed from the queue.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QueueView {
    pub id: String,
    pub entry: Option<QueueEntry>,
    pub removed: Option<QueueRemoval>,
}

/// A queued pull request's entry: GitHub's `MergeQueueEntryState` (`QUEUED`, `AWAITING_CHECKS`, `MERGEABLE`,
/// `UNMERGEABLE`, `LOCKED`) and its place, 0 first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct QueueEntry {
    pub state: String,
    #[serde(default)]
    pub position: Option<i64>,
}

/// A `RemovedFromMergeQueueEvent`: when, in GitHub's ISO 8601 time, and why, in GitHub's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueRemoval {
    pub at: String,
    pub reason: String,
}

const QUEUE_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { \
     repository(owner:$owner,name:$name) { pullRequest(number: $number) { id mergeQueueEntry { state position } \
     timelineItems(last: 1, itemTypes: [REMOVED_FROM_MERGE_QUEUE_EVENT]) { nodes { \
     ... on RemovedFromMergeQueueEvent { createdAt reason } } } } } }";

const ENQUEUE_MUTATION: &str = "mutation($id: ID!, $head: GitObjectID!) { \
     enqueuePullRequest(input: {pullRequestId: $id, expectedHeadOid: $head}) { mergeQueueEntry { enqueuedAt } } }";

const DEQUEUE_MUTATION: &str =
    "mutation($id: ID!) { dequeuePullRequest(input: {id: $id}) { mergeQueueEntry { state } } }";

/// `repo#pr` as GitHub's merge queue holds it.
fn read_queue(exec: &dyn Exec, env: &Env, repo: &str, pr: i64) -> Result<QueueView, Error> {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let (query, owner, name, number) = (
        format!("query={QUEUE_QUERY}"),
        format!("owner={owner}"),
        format!("name={name}"),
        format!("number={pr}"),
    );
    let read = exec.run(&call_with(
        &[
            "gh", "api", "graphql", "-f", &query, "-f", &owner, "-f", &name, "-F", &number,
        ],
        env,
    ));
    if read.code != 0 {
        return Err(Error::internal(format!(
            "merge queue of {repo}#{pr}: {}",
            js_trim(&read.err)
        )));
    }
    let malformed = |what: &str| Error::internal(format!("merge queue of {repo}#{pr}: {what}"));
    let reply: serde_json::Value =
        serde_json::from_str(&read.out).map_err(|e| malformed(&format!("malformed reply: {e}")))?;
    let node = reply
        .pointer("/data/repository/pullRequest")
        .filter(|n| n.is_object())
        .ok_or_else(|| malformed("no pull request in the reply"))?;
    let id = node
        .get("id")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| malformed("the pull request has no id"))?
        .to_owned();
    let entry = match node.get("mergeQueueEntry") {
        None | Some(serde_json::Value::Null) => None,
        Some(e) => Some(
            serde_json::from_value::<QueueEntry>(e.clone())
                .map_err(|e| malformed(&format!("malformed queue entry: {e}")))?,
        ),
    };
    let removed = node.pointer("/timelineItems/nodes/0").and_then(|n| {
        Some(QueueRemoval {
            at: n.get("createdAt")?.as_str()?.to_owned(),
            reason: n
                .get("reason")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("no reason given")
                .to_owned(),
        })
    });
    Ok(QueueView { id, entry, removed })
}

/// `enqueuePullRequest` of pull request `id`, pinned to `head`: done with when GitHub queued it.
fn enqueue_pr(exec: &dyn Exec, env: &Env, id: &str, head: &str) -> Asked {
    let (query, id, head) = (
        format!("query={ENQUEUE_MUTATION}"),
        format!("id={id}"),
        format!("head={head}"),
    );
    let ran = exec.run(&call_with(
        &["gh", "api", "graphql", "-f", &query, "-f", &id, "-f", &head],
        env,
    ));
    if ran.code != 0 {
        let why = refused_text(&ran.err);
        return if why.to_ascii_lowercase().contains("conflict") {
            Asked::Conflict(why)
        } else {
            Asked::Refused(why)
        };
    }
    let at = serde_json::from_str::<serde_json::Value>(&ran.out)
        .ok()
        .and_then(|v| {
            v.pointer("/data/enqueuePullRequest/mergeQueueEntry/enqueuedAt")?
                .as_str()
                .map(str::to_owned)
        });
    match at {
        Some(at) => Asked::Done(at),
        None => Asked::Refused(format!(
            "enqueued, but its reply names no queue entry: {}",
            js_trim(&ran.out)
        )),
    }
}

/// `PATCH /repos/<repo>/pulls/<pr>` with `body`.
fn write_body(exec: &dyn Exec, env: &Env, repo: &str, pr: i64, body: &str) -> Result<(), String> {
    let path = format!("repos/{repo}/pulls/{pr}");
    let field = format!("body={body}");
    let ran = exec.run(&call_with(
        &["gh", "api", "-X", "PATCH", &path, "-f", &field],
        env,
    ));
    if ran.code == 0 {
        Ok(())
    } else {
        Err(refused_text(&ran.err))
    }
}

/// Why `repo` cannot squash through GitHub's merge queue as a Conventional Commit: the queue squashes with the
/// repository's default message, which must be the pull request's title and description; `None` when it is.
fn queue_squash_unset(repo: &RepoFacts) -> Option<String> {
    let (title, message) = (
        repo.squash_title.as_deref().unwrap_or("unknown"),
        repo.squash_message.as_deref().unwrap_or("unknown"),
    );
    (title != "PR_TITLE" || message != "PR_BODY").then(|| {
        format!(
            "{name} squash-merges with the default title {title} and message {message}, and GitHub's merge queue takes \
             no other: set them to the pull request's title and description (`gh api -X PATCH repos/{name} -f \
             squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=PR_BODY`)",
            name = repo.repo
        )
    })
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
    /// What this round's check of its sequenced paths found on the head.
    pub sequenced: &'a Sequenced,
    /// When the orchestrator was asked, during this call, to renumber this head; `None` when it was not.
    pub renumber_asked_at: Option<f64>,
    /// The head is the orchestrator's renumber fix-up: its review on that head, `None` for any other head.
    pub renumber_review: Option<ReviewState>,
    /// The repository lands through GitHub's merge queue: the pull request as that queue holds it now. `None`: the
    /// land updates and merges it itself.
    pub queue: Option<&'a QueueView>,
    /// When the land enqueued this head during this call, in GitHub's time; `None` when it has not.
    pub enqueued_at: Option<&'a str>,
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
    /// The review of the orchestrator's renumber fix-up asked for changes.
    RenumberChanges,
    /// GitHub removed it from its merge queue, in GitHub's words.
    Dequeued(String),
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
            SendBack::RenumberChanges => {
                "the review of the orchestrator's renumber asked for changes".to_owned()
            }
            SendBack::Dequeued(why) => format!("GitHub removed it from its merge queue: {why}"),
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
            SendBack::RenumberChanges => format!(
                "the orchestrator renumbered its sequenced entries onto {base} as {head}, and that head's review asked \
                 for changes. `git fetch origin` and `git reset --hard origin/<your branch>` onto that head, read the \
                 verdict, fix it, rerun your gate, push, give the slot its new `head` (`merge_update`) and mark it \
                 ready again once every check on it is green.",
                base = t.base,
                head = short(&t.head_sha)
            ),
            SendBack::Dequeued(why) => format!(
                "GitHub removed its pull request from its merge queue ({why}). The queue tested {head} on top of {base} \
                 and of the pull requests queued ahead of it: read the failed check of that merge group (`gh pr checks \
                 {pr} --repo {repo}` and the queue's `gh-readonly-queue/{base}/…` run) or the conflict, fix it, rerun \
                 your gate, push, give the slot its new `head` (`merge_update`) and mark it ready again once every \
                 check on it is green.",
                base = t.base,
                head = short(&t.head_sha),
                repo = t.repo
            ),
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
    /// Ask the orchestrator to renumber this sequenced entry onto the base.
    Renumber(Collision),
    /// Its checks are red: it settles `ci-red`.
    Red(Vec<CiCheck>),
    /// Back to the slot's session.
    SendBack(SendBack),
    /// GitHub's base branch policy blocks the merge and `merge.admin` does not let the land past it.
    Blocked,
    /// Merge it now.
    Merge,
    /// Put it in GitHub's merge queue.
    Enqueue,
    /// It waits in GitHub's merge queue: why, as the slot's note says it. Its call's deadline restarts.
    Queued(String),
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
    // Queued, GitHub owns it: it tests the head against the newest base and merges it or removes it.
    if let Some(entry) = f.queue.and_then(|q| q.entry.as_ref()) {
        let place = entry
            .position
            .map_or_else(String::new, |p| format!(" at position {}", p + 1));
        return LandStep::Queued(format!(
            "{} is in GitHub's merge queue{place}: {}",
            short(&v.head),
            entry.state.to_ascii_lowercase().replace('_', " ")
        ));
    }
    // Before the conflict and the update: a renumber is what resolves the conflict a sequenced entry makes.
    match f.sequenced {
        Sequenced::Collides(c) if f.renumber_asked_at.is_some() => {
            return LandStep::Wait(format!(
                "waiting for the orchestrator to renumber `{}` onto {}",
                c.entry, v.base
            ));
        }
        Sequenced::Collides(c) => return LandStep::Renumber(c.clone()),
        Sequenced::Unread if f.head_facts_read => {
            return LandStep::Wait(format!(
                "reading which sequenced paths {} changes",
                short(&v.head)
            ));
        }
        Sequenced::Unread | Sequenced::Clear => {}
    }
    if let (Some(q), Some(at)) = (f.queue, f.enqueued_at) {
        return match &q.removed {
            // ISO 8601 UTC times as GitHub writes them compare as text.
            Some(r) if r.at.as_str() >= at => {
                LandStep::SendBack(SendBack::Dequeued(r.reason.clone()))
            }
            _ => LandStep::Wait(format!(
                "{} was enqueued; waiting for GitHub's merge queue to show it",
                short(&v.head)
            )),
        };
    }
    if v.mergeable == "CONFLICTING" || v.merge_state_status == "DIRTY" {
        return LandStep::SendBack(SendBack::Conflict(String::new()));
    }
    // GitHub's merge queue tests the head on top of the newest base itself: never updated.
    let behind = f.behind_by.is_some_and(|n| n > 0);
    if f.queue.is_none() && (v.merge_state_status == "BEHIND" || (!f.updated_this_call && behind)) {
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
    match f.renumber_review {
        Some(ReviewState::Changes) => return LandStep::SendBack(SendBack::RenumberChanges),
        Some(ReviewState::Pending) => {
            return LandStep::Wait(format!(
                "waiting for the review of the renumber {}",
                short(&v.head)
            ));
        }
        Some(ReviewState::Approved | ReviewState::None) | None => {}
    }
    // A pull request the queue rule requires is `BLOCKED` until it is queued; GitHub's enqueue answers whether it may be.
    if f.queue.is_some() {
        return LandStep::Enqueue;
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

/// When the orchestrator was asked during `t`'s current call to renumber `head`; `None` when it was not.
fn renumber_asked_on(db: &Db, t: &Slot, head: &str) -> Result<Option<f64>, Error> {
    let since = t.called_ts.unwrap_or(f64::MAX);
    Ok(db
        .conn()
        .query_row(
            "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND ts>=?4
               AND substr(detail, 1, length(?5)) = ?5",
            params![t.workspace, t.slot_no, RENUMBER_ASKED, since, format!("{head} ")],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
}

/// Whether `session` may push to `branch` of `repo` (the guard's `renumber_push`): it is the workspace's orchestrator,
/// and a called slot of `repo` has its renumber asked on its current head during its current call, its pull request's
/// head branch being `branch`.
pub fn renumber_push_allowed(
    db: &Db,
    key: &str,
    repo: &str,
    branch: &str,
    session: Option<&str>,
) -> Result<bool, Error> {
    let Some(session) = session else {
        return Ok(false);
    };
    if super::slots::orchestrator_name(db, key)?.as_deref() != Some(session) {
        return Ok(false);
    }
    let found = db
        .conn()
        .query_row(
            "SELECT 1 FROM merge_slot s JOIN merge_event e
                 ON e.workspace=s.workspace AND e.slot_no=s.slot_no AND e.kind=?4
              WHERE s.workspace=?1 AND lower(s.repo)=lower(?2) AND s.state='called'
                AND e.ts >= s.called_ts
                AND substr(e.detail, 1, length(s.head_sha) + length(?3) + 2) = s.head_sha || ' ' || ?3 || ' '
              LIMIT 1",
            params![key, repo, branch, RENUMBER_ASKED],
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Whether called slot `t`'s head is the orchestrator's renumber fix-up, adopted during its current call.
pub fn renumbered_head(db: &Db, t: &Slot) -> Result<bool, Error> {
    Ok(t.state == SlotState::Called
        && event_since(
            db,
            &t.workspace,
            t.slot_no,
            RENUMBERED,
            Some(&t.head_sha),
            t.called_ts.unwrap_or(f64::MAX),
        )?
        .is_some())
}

/// The head of `t`'s branch as its session or the orchestrator's renumber pushed it: its head with every merge commit
/// the land's own update made ([`adopt_update`], logged [`ADOPTED`]) walked back to the head that update started from.
/// Its merge base with the base branch is the branch point a sequenced path is compared from.
pub fn branch_head(db: &Db, t: &Slot) -> Result<String, Error> {
    let mut head = t.head_sha.clone();
    // Each step follows one logged update back; a call holds at most a few, so the bound only ends a corrupt chain.
    for _ in 0..64 {
        let adopted_ts: Option<f64> = db
            .conn()
            .query_row(
                "SELECT MAX(ts) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail=?4",
                params![t.workspace, t.slot_no, ADOPTED, head],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let Some(adopted_ts) = adopted_ts else {
            break;
        };
        let updated: Option<String> = db
            .conn()
            .query_row(
                "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND ts<=?4
                 ORDER BY ts DESC, id DESC LIMIT 1",
                params![t.workspace, t.slot_no, UPDATED, adopted_ts],
                |r| r.get(0),
            )
            .optional()?;
        match updated {
            Some(from) if from != head => head = from,
            _ => break,
        }
    }
    Ok(head)
}

/// Adopt `github_head` as called slot `t`'s head when it is the orchestrator's renumber fix-up: the orchestrator was
/// asked during this call to renumber `t`'s head, and the branch moved. The call's deadline restarts, the old head's
/// reviewer goes (the fix-up's review is asked anew: a delta review once an earlier head was approved), and the land
/// waits for that review ([`decide`]). True when adopted.
pub fn adopt_renumber(db: &Db, t: &Slot, github_head: &str, now: f64) -> Result<bool, Error> {
    if t.state != SlotState::Called
        || github_head == t.head_sha
        || !crate::sha::is_sha40(github_head)
        || renumber_asked_on(db, t, &t.head_sha)?.is_none()
    {
        return Ok(false);
    }
    let ttl = ttl_minutes(db, &t.workspace)?;
    let expires = now + minutes_to_seconds(ttl)?;
    db.tx(|_| -> Result<bool, Error> {
        let written = db.conn().execute(
            "UPDATE merge_slot SET head_sha=?1, reviewer=NULL, expires_ts=?2, updated_ts=?3, note=?7
              WHERE workspace=?4 AND slot_no=?5 AND state='called' AND head_sha=?6",
            params![
                github_head,
                expires,
                now,
                t.workspace,
                t.slot_no,
                t.head_sha,
                format!(
                    "landing: renumbered onto {} as {}, waiting for its review",
                    t.base,
                    short(github_head)
                )
            ],
        )?;
        if written == 0 {
            return Ok(false);
        }
        event(db, &t.workspace, t.slot_no, now, RENUMBERED, github_head)?;
        Ok(true)
    })
}

/// What the orchestrator is told to do for a renumber: the steps, the one push the guard lets it make, and what
/// happens next.
pub fn renumber_body(t: &Slot, branch: &str, c: &Collision) -> String {
    let base = &t.base;
    let head = &t.head_sha;
    format!(
        "slot {label} (`{name}`) is called, but its head {short} changes `{entry}`, a sequenced path, and {base} \
         changed it since the branch point: renumber it before it lands. In a scratch clone under $TMPDIR (`gh repo \
         clone {repo}`): `git fetch origin {base} {branch}`, `git checkout -B {branch} {head}`, `git rebase \
         origin/{base}`, and resolve every conflict by keeping everything {base} has and moving the pull request's own \
         entries after {base}'s last one, in whatever numbering that path uses. Run the repository's check for it \
         (through `run_process`), commit the renumber as one commit, and push it with `git push \
         --force-with-lease={branch}:{head} origin HEAD:{branch}`: while this renumber is asked, the guard lets you push \
         to `{branch}` of {repo} and nowhere else, never a plain `--force`. Overlord adopts the new head, asks its \
         review and lands it once that review approves it and its checks are green. A renumber you cannot make: \
         `merge_revoke` (`slot` {slot_no}, `reason` what blocks it); its session then fixes it.",
        label = t.label(),
        name = t.name(),
        short = short(head),
        entry = c.entry,
        repo = t.repo,
        slot_no = t.slot_no,
    )
}

/// Ask the orchestrator to renumber called slot `t`'s head: the call's deadline restarts, the note says what it waits
/// for, and [`RENUMBER_ASKED`] is logged once the notice reached it (a notice nobody took is sent again next round).
async fn ask_renumber(
    s: &Swarm,
    t: &Slot,
    branch: &str,
    c: &Collision,
    now: f64,
) -> Result<(), Error> {
    {
        let db = s.db();
        let ttl = ttl_minutes(&db, &t.workspace)?;
        let expires = now + minutes_to_seconds(ttl)?;
        db.conn().execute(
            "UPDATE merge_slot SET expires_ts=?1, note=?2
              WHERE workspace=?3 AND slot_no=?4 AND state='called' AND head_sha=?5",
            params![
                expires,
                format!(
                    "landing: waiting for the orchestrator to renumber `{}` onto {}",
                    c.entry, t.base
                ),
                t.workspace,
                t.slot_no,
                t.head_sha
            ],
        )?;
    }
    tell_orchestrator(
        &s.db,
        s.notify.as_ref(),
        t,
        None,
        &renumber_body(t, branch, c),
    )
    .await?;
    let db = s.db();
    event(
        &db,
        &t.workspace,
        t.slot_no,
        now,
        RENUMBER_ASKED,
        &format!("{} {branch} {}", t.head_sha, c.entry),
    )?;
    tracing::info!(
        "overlordd: slots {}: {}: renumber of `{}` asked",
        t.workspace,
        t.label(),
        c.entry
    );
    Ok(())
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

/// Take called slot `slot_no` one step on its land, given what this round's check of its sequenced paths found; every
/// failure is logged and the next round tries again.
pub async fn land_slot(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slot_no: i64,
    sequenced: &Sequenced,
    now: f64,
) {
    if let Err(e) = land(s, exec, key, slot_no, sequenced, now).await {
        tracing::info!("overlordd: slots {key}: #{slot_no}: land: {}", e.message());
    }
}

async fn land(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    slot_no: i64,
    sequenced: &Sequenced,
    now: f64,
) -> Result<(), Error> {
    let (t, pr, account, ignored, covered, updated_this_call, adopted_ago, queue_lane, enqueued_at) = {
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
        let queue_lane = github_queue(&db, key, &t.repo)?;
        let enqueued_at = enqueued_on(&db, &t)?;
        (
            t,
            pr,
            account,
            ignored,
            covered,
            updated,
            adopted,
            queue_lane,
            enqueued_at,
        )
    };
    let (reader, repo, head, who) = (
        Arc::clone(exec),
        t.repo.clone(),
        t.head_sha.clone(),
        account.clone(),
    );
    let (view, behind, queue) = tokio::task::spawn_blocking(move || -> Result<LandRead, Error> {
        let env = gh_env(reader.as_ref(), who.as_deref())?;
        let view = read_view(reader.as_ref(), &env, &repo, pr)?;
        if view.head != head || view.state != PrState::Open {
            return Ok((view, None, None));
        }
        if queue_lane {
            let queue = read_queue(reader.as_ref(), &env, &repo, pr)?;
            return Ok((view, None, Some(queue)));
        }
        let behind = if updated_this_call {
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
        Ok((view, behind, None))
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
    let (facts_read, admin_allowed, renumber_asked_at, renumber_review) = {
        let db = s.db();
        let renumber_review = if renumbered_head(&db, &t)? {
            let gate = review_gate(&db, key, &t.repo)?;
            Some(review_state(&db, key, &t, gate)?)
        } else {
            None
        };
        (
            head_facts(&db, key, &t.repo, pr, &t.head_sha)?.is_some(),
            super::admin_grants::allowed(&db, key, &t.repo, pr, Some(&t.session), now)?,
            renumber_asked_on(&db, &t, &t.head_sha)?,
            renumber_review,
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
        sequenced,
        renumber_asked_at,
        renumber_review,
        queue: queue.as_ref(),
        enqueued_at: enqueued_at.as_deref(),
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
        LandStep::Renumber(c) => ask_renumber(s, &t, &view.branch, &c, now).await,
        LandStep::Merge => merge(s, exec, &t, pr, &view, account, now).await,
        LandStep::Queued(text) => queued(s, &t, &text, now),
        LandStep::Enqueue => match queue {
            Some(queue) => enqueue(s, exec, &t, pr, &view, &queue.id, account, now).await,
            None => Ok(()),
        },
    }
}

/// What a land round reads off GitHub: the pull request, how far behind its base it is (the land's own lane), and how
/// GitHub's merge queue holds it (the queue lane).
type LandRead = (LandView, Option<i64>, Option<QueueView>);

/// When the land enqueued called slot `t`'s head during its current call, in GitHub's time; `None` when it has not.
fn enqueued_on(db: &Db, t: &Slot) -> Result<Option<String>, Error> {
    let prefix = format!("{} ", t.head_sha);
    let detail: Option<String> = db
        .conn()
        .query_row(
            "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND ts>=?4
               AND substr(detail, 1, length(?5)) = ?5
             ORDER BY ts DESC, id DESC LIMIT 1",
            params![t.workspace, t.slot_no, ENQUEUED, t.called_ts.unwrap_or(f64::MAX), prefix],
            |r| r.get(0),
        )
        .optional()?;
    Ok(detail.and_then(|d| d.strip_prefix(&prefix).map(str::to_owned)))
}

/// Called slot `t` waits in GitHub's merge queue: its note says where, and its call's deadline restarts, since GitHub,
/// not a session, decides when it lands.
fn queued(s: &Swarm, t: &Slot, text: &str, now: f64) -> Result<(), Error> {
    let db = s.db();
    let expires = now + minutes_to_seconds(ttl_minutes(&db, &t.workspace)?)?;
    db.conn().execute(
        "UPDATE merge_slot SET note=?1, expires_ts=?2
          WHERE workspace=?3 AND slot_no=?4 AND state='called' AND head_sha=?5",
        params![
            format!("landing: {text}"),
            expires,
            t.workspace,
            t.slot_no,
            t.head_sha
        ],
    )?;
    Ok(())
}

/// Put called slot `t`'s pull request in GitHub's merge queue, pinned to its head. The mass-deletion gate runs first;
/// under Conventional Commit owners the repository must squash with the pull request's title and description (the
/// queue takes no message), and the nested commits the squash message carries are written into the body first.
#[allow(
    clippy::too_many_arguments,
    reason = "the slot, its pull request as read now, its node id and the account: one enqueue"
)]
async fn enqueue(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    t: &Slot,
    pr: i64,
    view: &LandView,
    pr_id: &str,
    account: Option<String>,
    now: f64,
) -> Result<(), Error> {
    let key = t.workspace.as_str();
    if let Some(refusal) =
        super::mass_deletion::gate(&s.db, exec, key, t, Some(&t.head_sha), "cannot merge").await?
    {
        return send_back(s, t, &SendBack::MassDeletion(refusal), now).await;
    }
    let repo_facts = read_repo_now(&s.db, exec, key, &t.repo).await?;
    let body = if squash_subject_required(&s.db(), key, &t.repo, repo_facts.method)? {
        if let Some(why) = queue_squash_unset(&repo_facts) {
            return refused(s, t, "enqueue it", &why, now).await;
        }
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
        match squash_message(&own, &carried).and_then(|_| nested_commits(&own, &carried)) {
            Ok(nested) => queue_body(&view.body, &nested),
            Err(e) => {
                let why = SendBack::NotConventional(not_conventional(&t.repo, &e));
                return send_back(s, t, &why, now).await;
            }
        }
    } else {
        None
    };
    let (reader, repo, head, id) = (
        Arc::clone(exec),
        t.repo.clone(),
        t.head_sha.clone(),
        pr_id.to_owned(),
    );
    let asked = tokio::task::spawn_blocking(move || -> Result<Asked, Error> {
        let env = gh_env(reader.as_ref(), account.as_deref())?;
        if let Some(body) = body
            && let Err(why) = write_body(reader.as_ref(), &env, &repo, pr, &body)
        {
            return Ok(Asked::Refused(format!(
                "its body could not carry the squash's changelog entries: {why}"
            )));
        }
        Ok(enqueue_pr(reader.as_ref(), &env, &id, &head))
    })
    .await
    .map_err(Error::internal)??;
    match asked {
        Asked::Done(at) => {
            let db = s.db();
            note_step(
                &db,
                t,
                &format!("{} put in GitHub's merge queue", short(&t.head_sha)),
            )?;
            event(
                &db,
                key,
                t.slot_no,
                now,
                ENQUEUED,
                &format!("{} {at}", t.head_sha),
            )?;
            tracing::info!(
                "overlordd: slots {key}: {} enqueued {} in GitHub's merge queue",
                t.label(),
                t.name()
            );
            Ok(())
        }
        Asked::Conflict(why) => send_back(s, t, &SendBack::Conflict(why), now).await,
        Asked::Refused(why) => refused(s, t, "enqueue it", &why, now).await,
    }
}

/// Take slot `t`'s pull request out of GitHub's merge queue when its call ended (revoked, cancelled) while it was
/// queued, so nothing lands that overlord no longer lands; logged [`DEQUEUED`] with `why`. Nothing for a repository
/// that does not land through the queue, or a pull request not queued. True when it took it out.
pub async fn dequeue_ended(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    t: &Slot,
    why: &str,
    now: f64,
) -> Result<bool, Error> {
    let Some(pr) = t.pr else {
        return Ok(false);
    };
    let account = {
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
        if !github_queue(&db, &t.workspace, &t.repo)? {
            return Ok(false);
        }
        gh_account(&db, &t.workspace, &t.repo)?
    };
    let (reader, repo) = (Arc::clone(exec), t.repo.clone());
    let taken = tokio::task::spawn_blocking(move || -> Result<bool, Error> {
        let env = gh_env(reader.as_ref(), account.as_deref())?;
        let queue = read_queue(reader.as_ref(), &env, &repo, pr)?;
        if queue.entry.is_none() {
            return Ok(false);
        }
        let (query, id) = (
            format!("query={DEQUEUE_MUTATION}"),
            format!("id={}", queue.id),
        );
        let ran = reader.run(&call_with(
            &["gh", "api", "graphql", "-f", &query, "-f", &id],
            &env,
        ));
        if ran.code != 0 {
            return Err(Error::internal(format!(
                "take {repo}#{pr} out of GitHub's merge queue: {}",
                refused_text(&ran.err)
            )));
        }
        Ok(true)
    })
    .await
    .map_err(Error::internal)??;
    if taken {
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
        event(
            &db,
            &t.workspace,
            t.slot_no,
            now,
            DEQUEUED,
            &format!("{} {why}", t.head_sha),
        )?;
    }
    Ok(taken)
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
            branch: "fix".to_owned(),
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
            sequenced: &Sequenced::Clear,
            renumber_asked_at: None,
            renumber_review: None,
            queue: None,
            enqueued_at: None,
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
    fn a_colliding_sequenced_path_asks_its_renumber_once_before_any_conflict_or_update_then_waits()
    {
        let ci = green();
        let collides = Sequenced::Collides(Collision {
            entry: "db/migrations.rs".to_owned(),
        });
        let conflicting = view("CONFLICTING", "DIRTY");
        let asking = LandFacts {
            behind_by: Some(2),
            sequenced: &collides,
            ..facts(&conflicting, &ci)
        };
        assert_eq!(
            decide(&asking),
            LandStep::Renumber(Collision {
                entry: "db/migrations.rs".to_owned()
            }),
            "never sent back to its session for the conflict the sequenced path makes"
        );
        let asked = LandFacts {
            renumber_asked_at: Some(1.0),
            ..asking
        };
        assert_eq!(
            decide(&asked),
            LandStep::Wait(
                "waiting for the orchestrator to renumber `db/migrations.rs` onto main".to_owned()
            )
        );
    }

    #[test]
    fn a_renumbered_head_merges_only_once_its_review_approved_it_and_changes_go_back_to_the_session()
     {
        let (v, ci) = (view("MERGEABLE", "CLEAN"), green());
        let pending = LandFacts {
            renumber_review: Some(ReviewState::Pending),
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&pending),
            LandStep::Wait("waiting for the review of the renumber aaaaaaa".to_owned())
        );
        let approved = LandFacts {
            renumber_review: Some(ReviewState::Approved),
            ..facts(&v, &ci)
        };
        assert_eq!(decide(&approved), LandStep::Merge);
        let changes = LandFacts {
            renumber_review: Some(ReviewState::Changes),
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&changes),
            LandStep::SendBack(SendBack::RenumberChanges)
        );
        let red = Ci {
            red: vec![check("rust")],
            ..green()
        };
        assert_eq!(
            decide(&LandFacts {
                renumber_review: Some(ReviewState::Pending),
                ..facts(&v, &red)
            }),
            LandStep::Red(vec![check("rust")]),
            "a red renumber settles red before its review"
        );
    }

    #[test]
    fn an_unread_sequenced_check_waits_once_the_heads_files_are_read() {
        let (v, ci) = (view("MERGEABLE", "CLEAN"), green());
        let unread = LandFacts {
            sequenced: &Sequenced::Unread,
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&unread),
            LandStep::Wait("reading which sequenced paths aaaaaaa changes".to_owned())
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

    fn queue_view(entry: Option<(&str, i64)>, removed: Option<(&str, &str)>) -> QueueView {
        QueueView {
            id: "PR_node".to_owned(),
            entry: entry.map(|(state, position)| QueueEntry {
                state: state.to_owned(),
                position: Some(position),
            }),
            removed: removed.map(|(at, reason)| QueueRemoval {
                at: at.to_owned(),
                reason: reason.to_owned(),
            }),
        }
    }

    #[test]
    fn a_queue_lane_enqueues_a_green_head_even_behind_or_blocked_and_never_updates_it() {
        let ci = green();
        let q = queue_view(None, None);
        for status in ["BEHIND", "BLOCKED", "CLEAN"] {
            let v = view("MERGEABLE", status);
            let f = LandFacts {
                behind_by: Some(3),
                queue: Some(&q),
                ..facts(&v, &ci)
            };
            assert_eq!(decide(&f), LandStep::Enqueue, "{status}");
        }
        let v = view("MERGEABLE", "CLEAN");
        let red = Ci {
            red: vec![check("rust")],
            ..green()
        };
        let f = LandFacts {
            queue: Some(&q),
            ..facts(&v, &red)
        };
        assert_eq!(decide(&f), LandStep::Red(vec![check("rust")]));
        let conflicting = view("CONFLICTING", "DIRTY");
        let f = LandFacts {
            queue: Some(&q),
            ..facts(&conflicting, &ci)
        };
        assert_eq!(
            decide(&f),
            LandStep::SendBack(SendBack::Conflict(String::new()))
        );
    }

    #[test]
    fn a_queued_head_waits_on_github_and_one_removed_after_its_enqueue_goes_back_with_githubs_reason()
     {
        let (v, ci) = (view("MERGEABLE", "BLOCKED"), green());
        let queued = queue_view(Some(("AWAITING_CHECKS", 1)), None);
        let f = LandFacts {
            queue: Some(&queued),
            enqueued_at: Some("2026-12-14T10:00:00Z"),
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&f),
            LandStep::Queued(
                "aaaaaaa is in GitHub's merge queue at position 2: awaiting checks".to_owned()
            )
        );
        let ejected = queue_view(None, Some(("2026-12-14T10:07:00Z", "CI failed")));
        let f = LandFacts {
            queue: Some(&ejected),
            enqueued_at: Some("2026-12-14T10:00:00Z"),
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&f),
            LandStep::SendBack(SendBack::Dequeued("CI failed".to_owned()))
        );
        let earlier = queue_view(None, Some(("2026-12-14T09:00:00Z", "CI failed")));
        let f = LandFacts {
            queue: Some(&earlier),
            enqueued_at: Some("2026-12-14T10:00:00Z"),
            ..facts(&v, &ci)
        };
        assert_eq!(
            decide(&f),
            LandStep::Wait(
                "aaaaaaa was enqueued; waiting for GitHub's merge queue to show it".to_owned()
            ),
            "a removal from before this enqueue is an older call's, and enqueueing twice is never asked"
        );
        let f = LandFacts {
            queue: Some(&earlier),
            ..facts(&v, &ci)
        };
        assert_eq!(decide(&f), LandStep::Enqueue, "a new call enqueues again");
    }
}
