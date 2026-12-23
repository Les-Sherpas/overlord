//! The écluse lane: a repository écluse, the merge queue (Les-Sherpas/ecluse), lands is never landed by a call.
//! Everything up to `ready` is unchanged (order, attach, checks, self-review). Its lane is decided per slot, each slots
//! pass reading it once per repository ([`Lanes`]):
//!
//! - **label lane**: [`LANE_FILE`] exists on the repository's default branch and the slot's base is that branch. The
//!   round a slot is callable (ready, green; [`super::callable`]), overlordd runs the mass-deletion gate and the ready
//!   gate (`super::ready_gate`; a head that fails it goes back to `preparing`, [`NOT_READY`], one whose checks still
//!   run waits a round) and adds the file's label as its own GitHub App ([`label`]); écluse admits the labelled, green
//!   pull request and merges it. Whether the head is green is judged as écluse admits it: on the file's
//!   `admission_checks` ([`LaneFile`], `ci::admission_ci`), never on écluse's own check run, a red one left by an
//!   ejection or a queue-run outage included;
//! - else Overlord's own land.
//!
//! Overlord posts no GitHub review. `merge_call` refuses a slot of the label lane, and the land does nothing for one (a
//! call made before the repository joined the lane waits for its call to end): only écluse merges there. When
//! [`LANE_FILE`] cannot be read the lane is unknown and nothing is called, landed or labelled for the repository that
//! pass. The slot settles `merged` from GitHub as any merged pull request does, and an ejection (écluse's check run
//! `écluse` on the head turning red) settles `ci-red` as any red check: its session pushes a fix, or marks it ready
//! again on the same head with a `ci_override` covering `écluse`, and it is labelled again, since the lane does not
//! read écluse's check. A `ci_override` on the head covers, there too, only the checks it names.
//!
//! écluse's API answers at `merge.ecluse-url` ([`URL_DEFAULT`], the shared GKE cluster), with the bearer token in the
//! state dir's `ecluse-token` (0600): the value Secret Manager holds as `gke-apps-ecluse-api-token`.
//!
//! [`queues`] reads écluse's queues back (`GET /v1/queues`) for plugins (`ecluse.queues`, `api::routes::plugin_v1`): the
//! browser never talks to écluse, which sits behind an IP allowlist and this token.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::exec::Ran;
use overlord_core::github::{CheckRead, CheckState, CiCheck};
use overlord_core::http::HttpClient;
use overlord_core::{Env, Error, Exec};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::attach::repo_auth;
use super::ci::slot_ci;
use super::gh::{call_with, file_at, ignored_checks};
use super::ready_gate::{Checkless, NotReady, ReadyFacts, ReadyRead, not_ready, read_ready};
use super::renumber::{ask_renumber, renumber_asked_on};
use super::sequenced::{Claim, Sequenced, logged_claims};
use super::slots::{
    Slot, SlotState, event, event_logged, set_state, slot_of_no, tell_orchestrator, tell_worker,
};
use crate::github_app::daemon::{DaemonGithub, GhAuth};
use crate::sha::short;
use crate::store::stored::stored_text;
use crate::store::task_link_checks::TrunkCiKind;
use crate::swarm::Swarm;

/// `merge.ecluse-url`: where écluse's API answers.
pub const URL: &str = "merge.ecluse-url";
pub const URL_DEFAULT: &str = "https://ecluse.sherpas.com";
/// The gates before écluse, or overlordd's App, refused the slot's head: detail, the head. Labelled again only on a
/// new head.
pub const REFUSED: &str = "ecluse-refused";
/// The slot's head failed the ready gate as écluse would admit it, so the slot went back to `preparing`: detail,
/// `<head> <why>`. Labelled once its session marks it ready again, on that head too.
pub const NOT_READY: &str = "ecluse-not-ready";

/// The file whose presence on a repository's default branch puts the repository in the label lane: écluse reads its
/// queue's settings there.
pub const LANE_FILE: &str = ".github/ecluse.toml";
/// The label écluse admits pull requests by when [`LANE_FILE`] names none.
pub const DEFAULT_LABEL: &str = "queue";

/// What overlordd reads of a [`LANE_FILE`]: the label écluse admits pull requests by, and the checks it admits them on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneFile {
    /// Its `label`, [`DEFAULT_LABEL`] without one.
    pub label: String,
    /// Its `admission_checks`: check names, `*` any run of characters; empty (none named) means every check but
    /// écluse's own (`ci::admission_ci`).
    pub admission_checks: Vec<String>,
}

/// How a slot's pull request lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lane {
    /// écluse admits it once it carries the file's label, on the file's admission checks ([`label`]).
    Label(LaneFile),
    /// Overlord's own land, after the orchestrator's call.
    Land,
}

impl Lane {
    /// Whether écluse merges it: no call, no land.
    pub fn is_ecluse(&self) -> bool {
        !matches!(self, Lane::Land)
    }

    /// The check names écluse admits a head on in this lane (`ci::admission_ci`): the label lane's file's; `None` for
    /// Overlord's own land, which reads every check.
    pub fn admission(&self) -> Option<&[String]> {
        match self {
            Lane::Label(file) => Some(&file.admission_checks),
            Lane::Land => None,
        }
    }
}

/// The lanes one slots pass read: [`LANE_FILE`] read once per repository and default branch, an unreadable one kept
/// unreadable until the next pass.
#[derive(Debug, Default)]
pub struct Lanes {
    files: HashMap<(String, String), Result<Option<LaneFile>, String>>,
}

impl Lanes {
    /// The lane of `slot`. An unreadable [`LANE_FILE`] is [`Error::Unavailable`]: the caller calls, lands and labels
    /// nothing for the slot.
    pub async fn of(
        &mut self,
        db: &Arc<Mutex<Db>>,
        exec: &Arc<dyn Exec>,
        github: &DaemonGithub,
        key: &str,
        slot: &Slot,
    ) -> Result<Lane, Error> {
        let default = if slot.default_base.is_empty() {
            &slot.base
        } else {
            &slot.default_base
        };
        if slot.base == *default {
            let at = (slot.repo.to_ascii_lowercase(), default.clone());
            if !self.files.contains_key(&at) {
                let read = read_lane_file(db, exec, github, key, &slot.repo, default)
                    .await
                    .map_err(|e| e.message().to_owned());
                self.files.insert(at.clone(), read);
            }
            match self.files.get(&at) {
                Some(Ok(Some(file))) => return Ok(Lane::Label(file.clone())),
                Some(Err(why)) => {
                    return Err(Error::Unavailable(format!(
                        "{}: {LANE_FILE} on {default} could not be read, so whether écluse lands it is unknown: \
                         nothing is called, landed or labelled for it until it is read: {why}",
                        slot.repo
                    )));
                }
                Some(Ok(None)) | None => {}
            }
        }
        Ok(Lane::Land)
    }
}

/// What [`LANE_FILE`] on `branch` of `repo` says ([`lane_file`]); `None` when the file does not exist there. Read as
/// overlordd's App where it is installed.
async fn read_lane_file(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    repo: &str,
    branch: &str,
) -> Result<Option<LaneFile>, Error> {
    let auth = repo_auth(db, exec, github, key, repo).await?;
    let (reader, repo, branch) = (Arc::clone(exec), repo.to_owned(), branch.to_owned());
    let text = tokio::task::spawn_blocking(move || {
        file_at(reader.as_ref(), &auth, &repo, LANE_FILE, &branch)
    })
    .await
    .map_err(Error::internal)??;
    text.as_deref().map(lane_file).transpose()
}

/// What a [`LANE_FILE`]'s `text` says: its `label` key ([`DEFAULT_LABEL`] without one) and its `admission_checks` (none
/// without one). écluse checks the other keys.
pub fn lane_file(text: &str) -> Result<LaneFile, Error> {
    let table: toml::Table = toml::from_str(text)
        .map_err(|e| Error::internal(format!("{LANE_FILE}: {}", e.message())))?;
    let label = match table.get("label") {
        None => DEFAULT_LABEL.to_owned(),
        Some(toml::Value::String(label)) if !label.trim().is_empty() => label.clone(),
        Some(other) => {
            return Err(Error::internal(format!(
                "{LANE_FILE}: `label` is {other}, expected a label name"
            )));
        }
    };
    let admission_checks = match table.get("admission_checks") {
        None => Vec::new(),
        Some(toml::Value::Array(names)) => names
            .iter()
            .map(|name| match name {
                toml::Value::String(name) if !name.trim().is_empty() => Ok(name.clone()),
                other => Err(Error::internal(format!(
                    "{LANE_FILE}: `admission_checks` holds {other}, expected check names"
                ))),
            })
            .collect::<Result<_, _>>()?,
        Some(other) => {
            return Err(Error::internal(format!(
                "{LANE_FILE}: `admission_checks` is {other}, expected a list of check names"
            )));
        }
    };
    Ok(LaneFile {
        label,
        admission_checks,
    })
}

/// Run `gh` with `argv` as `auth`.
async fn gh(exec: &Arc<dyn Exec>, auth: &GhAuth, argv: &[&str]) -> Ran {
    exec.run_async(&call_with(argv, auth.env())).await
}

fn gh_error(what: &str, ran: &Ran) -> Error {
    Error::internal(format!("{what}: {}", ran.err.trim()))
}

/// overlordd's App on `repo`, or why it cannot act there.
async fn app_of(
    github: &DaemonGithub,
    repo: &str,
    does: &str,
) -> Result<Result<GhAuth, String>, Error> {
    Ok(github.app_auth(repo).await?.ok_or_else(|| {
        format!("overlordd's GitHub App is not installed on {repo}, so it cannot {does}: install it there")
    }))
}

enum LabelAttempt {
    Applied,
    Rejected(Error),
    Unknown(Error),
}

#[derive(Deserialize)]
struct LabelRejection<'a> {
    #[serde(borrow)]
    message: Cow<'a, str>,
}

fn definitely_rejected(ran: &Ran) -> bool {
    // GitHub documents these authentication, permission, endpoint and rate-limit rejections.
    // A proxy status, incomplete body or interrupted gh invocation does not prove non-mutation.
    ran.code == 1
        && !ran.timed_out
        && !ran.aborted
        && !ran.output_exceeded
        && super::gh::http_reply(&ran.out).is_some_and(|reply| {
            matches!(reply.status, 401 | 403 | 404 | 410 | 422 | 429)
                && reply
                    .header("x-github-request-id")
                    .is_some_and(|id| !id.is_empty())
                && serde_json::from_str::<LabelRejection<'_>>(reply.body)
                    .is_ok_and(|error| !error.message.trim().is_empty())
        })
}

/// Distinguish an origin refusal that did not mutate the PR from a response that might have been lost.
async fn add_label(
    exec: &Arc<dyn Exec>,
    auth: &GhAuth,
    repo: &str,
    pr: i64,
    label: &str,
) -> LabelAttempt {
    let path = format!("repos/{repo}/issues/{pr}/labels");
    let field = format!("labels[]={label}");
    let ran = gh(
        exec,
        auth,
        &["gh", "api", "--include", "-X", "POST", &path, "-f", &field],
    )
    .await;
    if ran.code == 0 {
        return LabelAttempt::Applied;
    }
    let error = gh_error(&format!("gh api {path} (add `{label}`)"), &ran);
    if definitely_rejected(&ran) {
        LabelAttempt::Rejected(error)
    } else {
        LabelAttempt::Unknown(error)
    }
}

/// Remove `label` from `repo#pr`; false if no label was there to remove.
async fn remove_label(
    exec: &Arc<dyn Exec>,
    auth: &GhAuth,
    repo: &str,
    pr: i64,
    label: &str,
) -> Result<bool, Error> {
    let name = percent_encoding::utf8_percent_encode(label, percent_encoding::NON_ALPHANUMERIC);
    let path = format!("repos/{repo}/issues/{pr}/labels/{name}");
    let ran = gh(exec, auth, &["gh", "api", "-X", "DELETE", &path]).await;
    if ran.code == 0 {
        return Ok(true);
    }
    if ran.err.contains("HTTP 404") {
        return Ok(false);
    }
    Err(gh_error(&format!("gh api {path} (remove `{label}`)"), &ran))
}

/// Who writes labels on `repo`: overlordd's App.
pub(super) async fn label_auth(
    github: &DaemonGithub,
    repo: &str,
) -> Result<Result<GhAuth, String>, Error> {
    app_of(github, repo, "label its pull requests").await
}

/// What the label lane does with a slot's head, in its notes and notices.
const DONE: &str = "labelled for écluse";

/// What runs before écluse gets a slot's head, as the land runs it before a merge: the mass-deletion gate, then the
/// ready gate, its checks judged on `admission` as écluse admits the head (`Lane::admission`). `Some` with the pull
/// request as read once both pass; `None` when the slot was refused, sent back to `preparing`, or waits on GitHub a
/// round.
async fn gates(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    pr: i64,
    admission: &[String],
    now: f64,
) -> Result<Option<ReadyRead>, Error> {
    let key = slot.workspace.as_str();
    let head = slot.head_sha.as_str();
    if let Some(refusal) = super::mass_deletion::gate(
        &s.db,
        exec,
        &s.github,
        key,
        slot,
        Some(head),
        "cannot be labelled",
    )
    .await?
    {
        refuse(s, slot, &refusal, now).await?;
        return Ok(None);
    }
    let read = read_ready(&s.db, exec, &s.github, key, &slot.repo, pr).await?;
    if read.view.head != head {
        return Ok(None);
    }
    let ignored = ignored_checks(&s.db(), key)?;
    let slot_ci = slot_ci(&s.db(), key, slot.slot_no)?;
    let covered = slot_ci
        .as_ref()
        .map_or_default(|c| c.covered_on(head).to_vec());
    let overridden = slot_ci.is_some_and(|c| c.covers_no_checks_on(head));
    if let Some(problem) = not_ready(&ReadyFacts {
        mergeable: &read.view.mergeable,
        rollup: &read.view.rollup,
        ignored: &ignored,
        required: &read.required,
        covered: &covered,
        admission: Some(admission),
        checkless: Checkless::of(read.no_ci, overridden),
    }) {
        // Still settling on GitHub: the next round reads it again.
        if !matches!(problem, NotReady::Running(_) | NotReady::MergeableUnknown) {
            unready(s, slot, &problem, now).await?;
        }
        return Ok(None);
    }
    Ok(Some(read))
}

/// GitHub confirmed the label POST: detail, `<head> <label>`.
pub const LABELLED: &str = "ecluse-labelled";
/// overlordd took the label off the slot's pull request again (or found it gone with the merge): detail, as
/// [`LABELLED`]'s.
pub const UNLABELLED: &str = "ecluse-unlabelled";

/// A POST can be in flight or have failed without a definitive response. Reconcile the label without retrying it.
const LABEL_REQUESTED: &str = "ecluse-label-requested";
const ADMISSION_ATTEMPT: &str = "ecluse-admission-attempt";
const ADMISSION_REJECTED: &str = "ecluse-admission-rejected";
const AMBIGUOUS_WITHDRAWN: &str = "ecluse-ambiguous-admission-withdrawn";
// The identity of a deleted slot's PR: `<repo-fence-key>#<pr> <last-known-repo-name>`.
const DETACHED_LABEL_PR: &str = "ecluse-detached-label-pr";
const DETACHED_PR_KEY: &str = "substr(p.detail,1,instr(p.detail,' ')-1)";

/// Preserve both historical admissions and labels that still need withdrawal when deleting a ticket. The label
/// events retain their sequence on the old slot number; the PR they address must no longer depend on its rows.
/// A surviving slot can also lose repository identity if one of the ticket's links supplied it.
pub(crate) fn preserve_label_prs_before_delete_in(
    db: &Db,
    key: &str,
    slug: &str,
    now: f64,
) -> Result<(), Error> {
    let repo = super::repo_moves::fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
    db.conn().execute(
        &format!(
            "WITH affected AS (
                 SELECT workspace,slot_no FROM merge_slot WHERE workspace=?1 AND slug=?2
                 UNION SELECT s.workspace,s.slot_no
                 FROM (SELECT DISTINCT repo FROM task_links WHERE workspace=?1 AND slug=?2
                       AND repo_id IS NOT NULL) l JOIN merge_slot s USING (repo)
             )
             INSERT INTO merge_event (workspace,slot_no,ts,kind,detail)
             SELECT s.workspace,s.slot_no,?3,?4,{repo} || '#' || s.pr || ' ' || s.repo
             FROM affected a JOIN merge_slot s USING (workspace,slot_no) WHERE s.pr IS NOT NULL
               AND EXISTS(SELECT 1 FROM merge_event e WHERE e.workspace=s.workspace
                          AND e.slot_no=s.slot_no AND e.kind IN (?5,?6))
               AND NOT EXISTS(SELECT 1 FROM merge_event p WHERE p.workspace=s.workspace
                              AND p.slot_no=s.slot_no AND p.kind=?4)"
        ),
        rusqlite::params![key, slug, now, DETACHED_LABEL_PR, LABELLED, LABEL_REQUESTED],
    )?;
    Ok(())
}

fn detached_pr(db: &Db, key: &str, slot_no: i64) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3",
            rusqlite::params![key, slot_no, DETACHED_LABEL_PR],
            |r| r.get(0),
        )
        .optional()?)
}

/// Admission may be in flight or have happened already. Label withdrawal is neither proof of rejection nor
/// cancellation, and a definite rejection closes only the corresponding attempt.
pub(super) fn admission_dispatched(db: &Db, repo: &str, pr: i64) -> Result<bool, Error> {
    let slot_repo = super::repo_moves::fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
    Ok(db.conn().query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM merge_event e WHERE kind=?3 AND detail=?1 || '#' || ?2
          AND NOT EXISTS(SELECT 1 FROM merge_event r WHERE r.kind=?4 AND r.detail=CAST(e.id AS TEXT))
          UNION ALL SELECT 1 FROM merge_slot s JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
          WHERE s.pr=?2 AND {slot_repo}=?1 AND e.kind=?5
          UNION ALL SELECT 1 FROM merge_event p JOIN merge_event e USING (workspace,slot_no)
          WHERE p.kind=?6 AND {DETACHED_PR_KEY}=?1 || '#' || ?2 AND e.kind=?5)"),
        rusqlite::params![repo, pr, ADMISSION_ATTEMPT, ADMISSION_REJECTED, LABELLED, DETACHED_LABEL_PR],
        |r| r.get(0),
    )?)
}

fn admission_identity(db: &Db, slot: &Slot, pr: i64) -> Result<String, Error> {
    let repo = super::repo_moves::fence_repo(db, &slot.workspace, &slot.repo, Some(slot.slot_no))?;
    Ok(format!("{repo}#{pr}"))
}

const LATEST_LABEL_EVENT: &str = "e.id=(SELECT max(last.id) FROM merge_event last
    WHERE last.workspace=e.workspace AND last.slot_no=e.slot_no AND last.detail=e.detail
      AND last.kind IN (:labelled,:requested,:unlabelled))";

/// A label applies to the whole PR, not the recorded head or workspace. An outstanding label must come off first.
fn label_on_pr(db: &Db, slot: &Slot) -> Result<bool, Error> {
    let Some(pr) = slot.pr else { return Ok(false) };
    let repo = super::repo_moves::fence_repo(db, &slot.workspace, &slot.repo, Some(slot.slot_no))?;
    let slot_repo = super::repo_moves::fence_repo_expr("s.workspace", "s.repo", "s.slot_no");
    let pr_key = format!("{repo}#{pr}");
    let previous = format!("{pr_key} {}", slot.head_sha);
    Ok(db.conn().query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM merge_event WHERE kind=:ambiguous AND detail=:identity
          UNION ALL SELECT 1 FROM merge_slot s
          JOIN merge_event e ON e.workspace=s.workspace AND e.slot_no=s.slot_no
          WHERE s.pr=:pr AND {slot_repo}=:repo
            AND e.kind IN (:labelled,:requested) AND {LATEST_LABEL_EVENT}
          UNION ALL SELECT 1 FROM merge_event p JOIN merge_event e USING (workspace,slot_no)
          WHERE p.kind=:detached AND {DETACHED_PR_KEY}=:pr_key
            AND e.kind IN (:labelled,:requested) AND {LATEST_LABEL_EVENT})"
        ),
        rusqlite::named_params! {
            ":labelled": LABELLED,
            ":requested": LABEL_REQUESTED,
            ":unlabelled": UNLABELLED,
            ":repo": repo,
            ":pr": slot.pr,
            ":ambiguous": AMBIGUOUS_WITHDRAWN,
            ":identity": previous,
            ":detached": DETACHED_LABEL_PR,
            ":pr_key": pr_key,
        },
        |r| r.get(0),
    )?)
}

/// Labels confirmed or requested in workspace `key` and not taken off: slot, `<head> <label>`, and confirmation.
fn labels_on(db: &Db, key: &str) -> Result<Vec<(i64, String, bool)>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT e.slot_no, e.detail, e.kind=:labelled FROM merge_event e
         WHERE e.workspace=:workspace AND e.kind IN (:labelled,:requested) AND {LATEST_LABEL_EVENT}"
    ))?;
    let rows = stmt
        .query_map(
            rusqlite::named_params! {
                ":workspace": key,
                ":labelled": LABELLED,
                ":requested": LABEL_REQUESTED,
                ":unlabelled": UNLABELLED,
            },
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Label callable `slot`'s head for écluse, once per head: what the land runs before a merge runs first (a sequenced
/// entry that collides is renumbered by the orchestrator, one another labelled slot claims waits for it to land, then
/// the mass-deletion and ready gates, on `lane`'s admission checks), then overlordd's App adds `lane`'s label. The
/// caller checked the plan lists it callable, its admission checks pass and `merge.auto-merge` lets it go.
pub async fn label(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    lane: &LaneFile,
    branch: &str,
    sequenced: &Sequenced,
    now: f64,
) -> Result<(), Error> {
    let label = lane.label.as_str();
    let key = slot.workspace.as_str();
    let head = slot.head_sha.as_str();
    let Some(pr) = slot.pr else { return Ok(()) };
    let detail = format!("{head} {label}");
    {
        let db = s.db();
        if !still_ready(&db, slot)?
            || label_on_pr(&db, slot)?
            || event_logged(&db, key, slot.slot_no, REFUSED, head)?
        {
            return Ok(());
        }
    }
    match sequenced {
        Sequenced::Clear => {}
        // Its head's files or its repository's declaration are not read yet: the next round knows.
        Sequenced::Unread => return Ok(()),
        Sequenced::Collides(c) => {
            if renumber_asked_on(&s.db(), slot, head)?.is_none() {
                ask_renumber(s, slot, branch, c, now).await?;
            }
            return Ok(());
        }
    }
    if let Some(claim) = labelled_claim(&s.db(), slot)? {
        tracing::info!(
            "overlordd: slots {key}: {}: not labelled while #{} carries écluse's label and also changes `{}`",
            slot.label(),
            claim.slot_no,
            claim.entry
        );
        return Ok(());
    }
    let Some(read) = gates(s, exec, slot, pr, &lane.admission_checks, now).await? else {
        return Ok(());
    };
    let auth = match label_auth(&s.github, &slot.repo).await? {
        Ok(auth) => auth,
        Err(why) => return refuse(s, slot, &why, now).await,
    };
    // A review or member hold can send the slot back while the GitHub reads are in flight. Once dispatch
    // wins, a member's hold cannot be acknowledged on a head that Écluse may already be landing.
    let attempt = {
        let db = s.db();
        db.tx(|_| {
            if !still_ready(&db, slot)? || label_on_pr(&db, slot)? {
                return Ok::<_, Error>(None);
            }
            let view = &read.view;
            if view.base != slot.base {
                super::train::pause_in(
                    &db,
                    slot,
                    "GitHub's base branch changed; attach the pull request again",
                    now,
                )?;
                return Ok(None);
            }
            if let Some(reason) = super::train::dispatch_blocker(
                &db,
                slot,
                view.number,
                view.base_repo_id,
                view.head_repo_id,
                &view.branch,
                now,
            )? {
                super::train::pause_in(&db, slot, &reason, now)?;
                return Ok(None);
            }
            event(&db, key, slot.slot_no, now, LABEL_REQUESTED, &detail)?;
            let identity = admission_identity(&db, slot, pr)?;
            event(&db, key, slot.slot_no, now, ADMISSION_ATTEMPT, &identity)?;
            Ok(Some(db.conn().last_insert_rowid()))
        })?
    };
    let Some(attempt) = attempt else {
        return Ok(());
    };
    match add_label(exec, &auth, &slot.repo, pr, label).await {
        LabelAttempt::Applied => {}
        LabelAttempt::Unknown(error) => return Err(error),
        LabelAttempt::Rejected(error) => {
            let db = s.db();
            db.tx(|_| {
                event(
                    &db,
                    key,
                    slot.slot_no,
                    now,
                    ADMISSION_REJECTED,
                    &attempt.to_string(),
                )?;
                event(&db, key, slot.slot_no, now, UNLABELLED, &detail)
            })?;
            return Err(error);
        }
    }
    let keep_label = {
        let db = s.db();
        event(&db, key, slot.slot_no, now, LABELLED, &detail)?;
        still_ready(&db, slot)?
    };
    if !keep_label {
        // Record the label first so a failed withdrawal is retried. Reuse the withdrawal path:
        // the repository may have moved while the POST was in flight.
        return withdraw(
            s,
            exec,
            &mut Lanes::default(),
            key,
            slot.slot_no,
            &detail,
            true,
            now,
        )
        .await;
    }
    tracing::info!(
        "overlordd: slots {key}: {} labelled `{label}` for écluse on {}",
        slot.label(),
        short(head)
    );
    Ok(())
}

/// A claim on a sequenced entry `slot`'s head changes by another live slot that carries écluse's label on its head:
/// `slot` waits for it to land, then renumbers.
fn labelled_claim(db: &Db, slot: &Slot) -> Result<Option<Claim>, Error> {
    for claim in logged_claims(db, slot)? {
        let Some(other) = slot_of_no(db, &slot.workspace, claim.slot_no)? else {
            continue;
        };
        let prefix = format!("{} ", other.head_sha);
        if labels_on(db, &slot.workspace)?
            .iter()
            .any(|(no, detail, _)| *no == other.slot_no && detail.starts_with(&prefix))
        {
            return Ok(Some(claim));
        }
    }
    Ok(None)
}

/// Withdraw labels left by ambiguous POSTs and confirmed labels whose slot is no longer independently ready on
/// the labelled head. A mere plan deferral doesn't dequeue a ready slot. Écluse removes merged slots' labels.
/// A failed withdrawal or lane read is retried next round.
pub async fn withdraw_labels(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    now: f64,
) {
    let labels = match labels_on(&s.db(), key) {
        Ok(labels) => labels,
        Err(e) => {
            tracing::info!("overlordd: slots {key}: écluse labels: {}", e.message());
            return;
        }
    };
    for (slot_no, detail, confirmed) in labels {
        if let Err(e) = withdraw(s, exec, lanes, key, slot_no, &detail, confirmed, now).await {
            tracing::info!(
                "overlordd: slots {key}: #{slot_no}: écluse label: {}",
                e.message()
            );
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "one label of the pass's loop, with the pass's state"
)]
async fn withdraw(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    lanes: &mut Lanes,
    key: &str,
    slot_no: i64,
    detail: &str,
    confirmed: bool,
    now: f64,
) -> Result<(), Error> {
    let Some((head, label)) = detail.split_once(' ') else {
        return Ok(());
    };
    let (slot, detached, live_repo_key) = {
        let db = s.db();
        let slot = slot_of_no(&db, key, slot_no)?;
        if let Some(slot) = &slot {
            if slot.state == SlotState::Merged {
                return event(&db, key, slot_no, now, UNLABELLED, detail);
            }
            if confirmed && slot.head_sha == head && independently_ready(&db, slot)? {
                return Ok(());
            }
        }
        let detached = detached_pr(&db, key, slot_no)?;
        let live_repo_key = match (&detached, &slot) {
            (None, Some(slot)) => Some(super::repo_moves::fence_repo(
                &db,
                key,
                &slot.repo,
                Some(slot_no),
            )?),
            _ => None,
        };
        (slot, detached, live_repo_key)
    };
    let (repo_key, recorded_name, pr) = if let Some(detached) = detached.as_deref() {
        parse_detached_pr(detached)?
    } else if let (Some(slot), Some(repo_key)) = (&slot, live_repo_key.as_deref()) {
        let Some(pr) = slot.pr else { return Ok(()) };
        if !repo_key.starts_with("id:") {
            // Legacy slots without a known repository ID keep their existing lane check.
            lanes.of(&s.db, exec, &s.github, key, slot).await?;
        }
        (repo_key, slot.repo.as_str(), pr)
    } else {
        return Ok(());
    };
    // A repository can move or its old name can be reused. A known ID that cannot be resolved
    // must not fall back to the recorded name.
    let repo = if let Some(id) = repo_key.strip_prefix("id:") {
        let id = id.parse().map_err(Error::internal)?;
        let auth = repo_auth(&s.db, exec, &s.github, key, recorded_name).await?;
        let exec = Arc::clone(exec);
        let name = tokio::task::spawn_blocking(move || {
            super::gh::repo_name_of_id(exec.as_ref(), id, &auth)
        })
        .await
        .map_err(Error::internal)??;
        let Some(name) = name else { return Ok(()) };
        Cow::Owned(name)
    } else {
        Cow::Borrowed(recorded_name)
    };
    let auth = label_auth(&s.github, &repo)
        .await?
        .map_err(Error::Unavailable)?;
    let removed = remove_label(exec, &auth, &repo, pr, label).await?;
    if !removed && !confirmed {
        // A 404 can precede a timed-out POST taking effect. Keep reconciling and don't submit another POST.
        return Ok(());
    }
    {
        let db = s.db();
        db.tx(|_| {
            if !confirmed {
                // A positive DELETE removes the label, but cannot settle the possibly accepted queue attempt.
                let identity = if let Some(detached) = detached_pr(&db, key, slot_no)? {
                    let (identity, _) = detached
                        .split_once(' ')
                        .ok_or_else(|| Error::internal("invalid detached Écluse pull request"))?;
                    identity.to_owned()
                } else if let Some(slot) = &slot {
                    admission_identity(&db, slot, pr)?
                } else {
                    return Err(Error::internal("missing detached Écluse pull request"));
                };
                event(
                    &db,
                    key,
                    slot_no,
                    now,
                    AMBIGUOUS_WITHDRAWN,
                    &format!("{identity} {head}"),
                )?;
            }
            event(&db, key, slot_no, now, UNLABELLED, detail)
        })?;
    }
    tracing::info!(
        "overlordd: slots {key}: #{slot_no} unlabelled `{label}` from {repo}#{pr} (head {})",
        short(head)
    );
    Ok(())
}

fn parse_detached_pr(detail: &str) -> Result<(&str, &str, i64), Error> {
    let (identity, name) = detail
        .split_once(' ')
        .ok_or_else(|| Error::internal("invalid detached Écluse pull request"))?;
    let (repo, pr) = identity
        .rsplit_once('#')
        .ok_or_else(|| Error::internal("invalid detached Écluse pull request identity"))?;
    Ok((repo, name, pr.parse().map_err(Error::internal)?))
}

/// Ready `slot`'s head fails the ready gate ([`not_ready`]) as écluse would get it: the slot goes back to `preparing`
/// with `problem` as its note, its session told what to fix and the orchestrator that it came back. Nothing when the
/// row changed since it was read.
async fn unready(s: &Swarm, slot: &Slot, problem: &NotReady, now: f64) -> Result<(), Error> {
    let key = slot.workspace.as_str();
    let head = slot.head_sha.as_str();
    let reason = problem.reason(head, &slot.base);
    let written = {
        let db = s.db();
        db.tx(|_| -> Result<bool, Error> {
            let Some(current) = slot_of_no(&db, key, slot.slot_no)?
                .filter(|t| t.state == SlotState::Ready && t.head_sha == head)
            else {
                return Ok(false);
            };
            let note = format!("not {DONE}: {reason}");
            set_state(&db, &current, SlotState::Preparing, Some(&note), now)?;
            event(
                &db,
                key,
                slot.slot_no,
                now,
                NOT_READY,
                &format!("{head} {reason}"),
            )?;
            Ok(true)
        })?
    };
    if !written {
        return Ok(());
    }
    let label = slot.label();
    let body = format!(
        "slot {label} was not {DONE} and is preparing again: {}",
        problem.refusal(&label, &slot.base, head)
    );
    if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {key}: {label}: not ready for écluse: its session not told: {}",
            e.message()
        );
    }
    let body = format!(
        "slot {label} (`{}`) was ready but not {DONE}: {reason}. It is preparing until its session fixes it and marks \
         it ready again.",
        slot.name()
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {key}: {label}: not ready for écluse: nobody told: {}",
            e.message()
        );
    }
    Ok(())
}

fn independently_ready(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(slot.state == SlotState::Ready
        && slot.hold.is_none()
        && super::train::carrying_slot(db, &slot.workspace, slot.slot_no)?.is_none()
        && super::train::hold_blocker(db, slot)?.is_none())
}

fn still_ready(db: &Db, slot: &Slot) -> Result<bool, Error> {
    let Some(current) =
        slot_of_no(db, &slot.workspace, slot.slot_no)?.filter(|t| t.head_sha == slot.head_sha)
    else {
        return Ok(false);
    };
    independently_ready(db, &current)
}

async fn refuse(s: &Swarm, slot: &Slot, why: &str, now: f64) -> Result<(), Error> {
    {
        let db = s.db();
        if !still_ready(&db, slot)? {
            return Ok(());
        }
        event(
            &db,
            &slot.workspace,
            slot.slot_no,
            now,
            REFUSED,
            &slot.head_sha,
        )?;
    }
    let body = format!(
        "slot {} ({}) is callable but écluse lands {} and it was not {DONE}: {why}. Nothing is retried on this head.",
        slot.label(),
        slot.name(),
        slot.repo
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {}: {}: écluse refusal: {}",
            slot.workspace,
            slot.label(),
            e.message()
        );
    }
    Ok(())
}

/// How long a read of écluse's queues may take before it counts as unreachable.
const QUEUES_TIMEOUT: Duration = Duration::from_secs(10);

/// One queue as `GET /v1/queues` answers it (Les-Sherpas/ecluse `src/api.rs` `queues_json`); fields écluse adds later
/// are ignored, and the batch-mode fields default for an écluse before batch mode. Times are unix seconds.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EcluseQueue {
    pub repo: String,
    pub base: String,
    /// How the queue spends its builds; stack for an écluse before batch mode.
    #[serde(default)]
    pub mode: EcluseQueueMode,
    /// Batch mode: the most entries one build carries (the configured one capped by the run-time depth); absent from
    /// an écluse before batch mode, where it is `depth` (écluse's own default).
    #[serde(default)]
    pub batch_size: Option<u32>,
    /// Batch mode: what the build in flight carries and the bisection's suspects; none in stack mode.
    #[serde(default)]
    pub batch: Option<EcluseBatch>,
    pub depth: u32,
    pub configured_depth: u32,
    pub paused: bool,
    pub halted: Option<String>,
    pub reds: u32,
    #[serde(default)]
    pub queue_checks: Vec<String>,
    /// The engine's last passes over the queue; none before the first.
    pub health: Option<EcluseHealth>,
    /// Queued, building and passed, in queue order.
    pub entries: Vec<EcluseEntry>,
    /// Landed or ejected, oldest first.
    pub recent: Vec<EcluseEntry>,
}

/// How a queue spends its builds (écluse's `mode` in `.github/ecluse.toml`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EcluseQueueMode {
    /// One build per entry, each on the candidates ahead of it, up to `depth` at once.
    #[default]
    Stack,
    /// One build per batch of up to `batch_size` entries: green lands them all, red bisects for the one to eject.
    Batch,
    /// A mode this overlordd does not know yet (a newer écluse).
    #[serde(other)]
    Unknown,
}

impl EcluseQueueMode {
    /// The wire name, as écluse writes it (`unknown` for a mode this overlordd does not know).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stack => "stack",
            Self::Batch => "batch",
            Self::Unknown => "unknown",
        }
    }
}

/// A batch-mode queue's batch, as pull request numbers (écluse's `BatchView`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(default)]
pub struct EcluseBatch {
    /// Tested green, landing in order.
    pub passed: Vec<u64>,
    /// The pull request whose candidate builds now; none between builds.
    #[schema(required = true)]
    pub building: Option<u64>,
    /// What that build tests that no green build tested yet, in order, `building` last.
    pub carries: Vec<u64>,
    /// While a batch is red: the pull requests one of which breaks it, in order; each bisection build halves them.
    pub suspects: Vec<u64>,
    /// Waiting for the next batch.
    pub queued: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EcluseHealth {
    pub last_ok: Option<f64>,
    pub last_error: Option<String>,
}

/// One entry of a queue, as écluse's `entries` table holds it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EcluseEntry {
    pub id: i64,
    pub pr: u64,
    pub head_sha: String,
    pub title: String,
    pub requested_by: String,
    pub state: EcluseEntryState,
    pub candidate: Option<String>,
    pub build_started: Option<f64>,
    pub eject_reason: Option<EcluseEjectReason>,
    pub detail: Option<String>,
    pub created: f64,
    pub updated: f64,
    /// The queue's checks on its candidate, as écluse read them for this answer; absent from an écluse before it sent them.
    #[serde(default)]
    pub checks: Vec<EcluseCheck>,
}

/// Where an entry is. Stack mode: `queued → building → passed → landed`. Batch mode: `queued → batched`, the batch's
/// last entry `building`; green makes it and every `batched` ahead of it `passed`, red makes it `red` until bisection
/// finds the culprit. `ejected` from any active state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EcluseEntryState {
    /// Waiting for a place in the window under test.
    Queued,
    /// Batch mode: its candidate is made but not pushed; the build of an entry behind it decides it.
    Batched,
    /// Its candidate (it, on the entries ahead of it) is pushed and the queue's checks run on it.
    Building,
    /// Batch mode: its build went red; the culprit is it or a `batched` entry ahead of it, which bisection finds.
    Red,
    /// Every queue check is green on its candidate, or on the candidate of a batch entry behind it; it lands once
    /// every entry ahead of it landed.
    Passed,
    /// Merged.
    Landed,
    /// Left the queue without landing.
    Ejected,
    /// A state this overlordd does not know yet (a newer écluse): shown as is, never recorded as a build.
    #[serde(other)]
    Unknown,
}

impl EcluseEntryState {
    /// The wire name, as écluse writes it (`unknown` for a state this overlordd does not know).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Batched => "batched",
            Self::Building => "building",
            Self::Red => "red",
            Self::Passed => "passed",
            Self::Landed => "landed",
            Self::Ejected => "ejected",
            Self::Unknown => "unknown",
        }
    }
}

/// Why an entry left the queue without landing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EcluseEjectReason {
    /// A queue check is red on its candidate.
    ChecksFailed,
    /// A queue check did not finish in time.
    Timeout,
    /// It does not merge onto the entries ahead of it.
    Conflict,
    /// Its pull request's head moved after it was queued.
    HeadMoved,
    /// Its pull request was closed, or merged outside the queue.
    Closed,
    /// Taken out (API, CLI, label removed).
    Dequeued,
    /// GitHub refused the merge (a ruleset, a review it requires).
    NotMergeable,
    /// A reason this overlordd does not know yet (a newer écluse).
    #[serde(other)]
    Unknown,
}

/// One queue check on a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
pub struct EcluseCheck {
    pub name: String,
    pub status: EcluseCheckStatus,
    /// Where the check's run shows, when it has a page.
    #[schema(required = true)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EcluseCheckStatus {
    Pending,
    Success,
    Failure,
}

impl EcluseCheck {
    /// This check as a link's check reads it; `build_started`, when the candidate's build started, is when every
    /// check of it started.
    pub fn read(&self, build_started: Option<f64>) -> CheckRead {
        CheckRead {
            check: CiCheck {
                name: self.name.clone(),
                url: self.url.clone().unwrap_or_default(),
            },
            state: match self.status {
                EcluseCheckStatus::Pending => CheckState::Pending,
                EcluseCheckStatus::Success => CheckState::Pass,
                EcluseCheckStatus::Failure => CheckState::Fail,
            },
            queued: false,
            started: build_started,
            finished: None,
        }
    }
}

/// `GET {url}/v1/queues`, through `env`'s HTTP routes (a test answers it in process). Unreachable, a status other than
/// 200 and an answer that does not fit are [`Error::Unavailable`], in words the user can act on.
pub async fn queues(env: &Env, url: &str, token: &str) -> Result<Vec<EcluseQueue>, Error> {
    let auth = format!("Bearer {token}");
    let endpoint = format!("{}/v1/queues", url.trim_end_matches('/'));
    let reply = HttpClient::new(env)?
        .send(
            "GET",
            &endpoint,
            &[("authorization", auth.as_str())],
            None,
            Some(QUEUES_TIMEOUT),
        )
        .await
        .map_err(|e| Error::Unavailable(format!("écluse at {url}: {e}")))?;
    if reply.status != 200 {
        let said = serde_json::from_str::<Value>(&reply.body)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or(reply.body);
        return Err(Error::Unavailable(format!(
            "écluse answered {}: {said}",
            reply.status
        )));
    }
    serde_json::from_str(&reply.body)
        .map_err(|e| Error::Unavailable(format!("écluse's queues do not fit: {e}")))
}

/// What workspace `key` sees of écluse: nothing when this host holds no écluse token, else every queue that token
/// sees, or why écluse could not be read.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkspaceQueues {
    NotConfigured,
    Unreadable(String),
    Read(Vec<EcluseQueue>),
}

/// Workspace `key`'s écluse queues: every queue écluse's token sees, read at the workspace's `merge.ecluse-url`; not
/// configured when this host holds no écluse token.
pub async fn workspace_queues(
    db: &std::sync::Mutex<Db>,
    env: &Env,
    key: &str,
) -> Result<WorkspaceQueues, Error> {
    let url = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        stored_text(&db, key, URL, URL_DEFAULT)?
    };
    let token_file = overlord_core::state::StateDir::resolve(env)?.ecluse_token_file();
    let Ok(token) = std::fs::read_to_string(&token_file) else {
        return Ok(WorkspaceQueues::NotConfigured);
    };
    Ok(match queues(env, &url, token.trim()).await {
        Ok(all) => WorkspaceQueues::Read(all),
        Err(e) => WorkspaceQueues::Unreadable(e.message().to_owned()),
    })
}

/// How long a queue build still running is read after its slot left: écluse keeps a finished entry in `recent` for a
/// while, and the bar should end on its verdict.
const QUEUE_BUILD_WATCH_SECONDS: f64 = 86_400.0;

/// Whether this round reads écluse for workspace `key`: a pull request overlordd labelled for écluse still carries the
/// label ([`labels_on`]), or a link's queue build recorded within [`QUEUE_BUILD_WATCH_SECONDS`] still runs.
pub fn queue_builds_watched(db: &Db, key: &str, now: f64) -> Result<bool, Error> {
    if !labels_on(db, key)?.is_empty() {
        return Ok(true);
    }
    crate::store::task_link_checks::trunk_running(
        db,
        key,
        TrunkCiKind::Queue,
        now - QUEUE_BUILD_WATCH_SECONDS,
    )
}

/// Read workspace `key`'s écluse queues once and record, for each pull request with a candidate, its candidate's
/// checks as its link's `queue` trunk CI: an entry still in the queue over a finished one of the same pull request, a
/// newer finished one over an older. The checks are every check run GitHub shows on the candidate (the `mq/**` build's
/// jobs, the unit the branch CI counts too), plus each of écluse's required checks GitHub does not show yet
/// ([`candidate_reads`]). A queue écluse could not be read leaves every row as it was, and is logged.
pub async fn record_queue_builds(s: &Swarm, exec: &Arc<dyn Exec>, key: &str, now: f64) {
    let queues = match workspace_queues(&s.db, &s.env, key).await {
        Ok(WorkspaceQueues::Read(queues)) => queues,
        Ok(WorkspaceQueues::NotConfigured) => return,
        Ok(WorkspaceQueues::Unreadable(why)) => {
            tracing::info!("overlordd: slots {key}: écluse queue builds: {why}");
            return;
        }
        Err(e) => {
            tracing::info!(
                "overlordd: slots {key}: écluse queue builds: {}",
                e.message()
            );
            return;
        }
    };
    let mut auths: HashMap<String, Option<GhAuth>> = HashMap::new();
    for ((repo, pr), build) in queue_builds(&queues) {
        let link = i64::try_from(pr)
            .map_err(Error::internal)
            .and_then(|pr| crate::store::task_links::link_of_pr(&s.db(), key, &repo, pr, None));
        let link_id = match link {
            Ok(Some(link_id)) => link_id,
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!(
                    "overlordd: slots {key}: écluse queue build of {repo}#{pr}: {}",
                    e.message()
                );
                continue;
            }
        };
        if !auths.contains_key(&repo) {
            let auth = match repo_auth(&s.db, exec, &s.github, key, &repo).await {
                Ok(auth) => Some(auth),
                Err(e) => {
                    tracing::info!(
                        "overlordd: slots {key}: écluse queue builds: {repo}: {}",
                        e.message()
                    );
                    None
                }
            };
            auths.insert(repo.clone(), auth);
        }
        let on_github = match auths.get(&repo).cloned().flatten() {
            Some(auth) => {
                let (reader, of, sha) =
                    (Arc::clone(exec), repo.clone(), build.candidate.to_owned());
                let read = tokio::task::spawn_blocking(move || {
                    super::gh_rest::checks(reader.as_ref(), &auth, &of, &sha, now)
                })
                .await
                .map_err(Error::internal)
                .flatten();
                match read {
                    Ok(rollup) => overlord_core::github::check_reads(&rollup),
                    Err(e) => {
                        tracing::info!(
                            "overlordd: slots {key}: écluse queue build of {repo}#{pr}: candidate checks: {}",
                            e.message()
                        );
                        Vec::new()
                    }
                }
            }
            None => Vec::new(),
        };
        let reads = candidate_reads(on_github, &build);
        let db = s.db();
        let recorded = crate::store::task_link_checks::record_trunk(
            &db,
            key,
            link_id,
            TrunkCiKind::Queue,
            build.candidate,
            &reads,
            now,
        );
        if let Err(e) = recorded {
            tracing::warn!(
                "overlordd: slots {key}: écluse queue build of {repo}#{pr}: {}",
                e.message()
            );
        }
    }
}

/// The checks of `build`'s candidate as its queue build line counts them: `on_github`, every check GitHub shows on the
/// candidate, then each of écluse's own checks GitHub does not show by that name (not created yet, or read before
/// GitHub had it), as écluse reads it. Every name reads as GitHub's reads show it (`main / rust` reads `rust`), so a
/// job keeps one name, and one usual time, whoever reported it.
fn candidate_reads(mut on_github: Vec<CheckRead>, build: &QueueBuild<'_>) -> Vec<CheckRead> {
    let missing: Vec<CheckRead> = build
        .checks
        .iter()
        .filter(|c| {
            let name = overlord_core::github::display_check_name(&c.name);
            !on_github.iter().any(|r| r.check.name == name)
        })
        .map(|c| {
            let mut read = c.read(build.started);
            overlord_core::github::display_check_name(&c.name).clone_into(&mut read.check.name);
            read
        })
        .collect();
    on_github.extend(missing);
    on_github
}

/// The build that tests one pull request in an écluse queue: the candidate the queue's checks run on, those checks,
/// and when the build started.
#[derive(Debug, Clone, Copy, PartialEq)]
struct QueueBuild<'a> {
    candidate: &'a str,
    checks: &'a [EcluseCheck],
    started: Option<f64>,
}

/// Each pull request's latest queue build across `queues`, keyed by lowercased repository and number: an entry still
/// in the queue over a finished one of the same pull request, a newer finished one over an older. An entry with no
/// build of its own to show records none, so the one recorded before stays: a `queued` one; a `batched` one not
/// carried by the build in flight (it takes that build when it is); outside stack mode (batch, or a mode this
/// overlordd does not know) a `passed`, `landed` or `ejected`
/// one whose own candidate was never pushed (no checks: the batch build behind it decided it); an `unknown` one.
fn queue_builds(queues: &[EcluseQueue]) -> BTreeMap<(String, u64), QueueBuild<'_>> {
    let mut latest = BTreeMap::new();
    for q in queues {
        let carrying = q.batch.as_ref().and_then(|b| {
            let building = b.building?;
            let e = q.entries.iter().find(|e| e.pr == building)?;
            let build = own_build(e)?;
            Some((&b.carries, build))
        });
        // `recent` is newest first: walked oldest first, so a newer finished build, then a live entry, overwrites it.
        for entry in q.recent.iter().rev().chain(&q.entries) {
            let build = match entry.state {
                EcluseEntryState::Queued | EcluseEntryState::Unknown => None,
                EcluseEntryState::Batched => carrying
                    .filter(|(carries, _)| carries.contains(&entry.pr))
                    .map(|(_, build)| build),
                EcluseEntryState::Passed | EcluseEntryState::Landed | EcluseEntryState::Ejected
                    if q.mode != EcluseQueueMode::Stack && entry.checks.is_empty() =>
                {
                    None
                }
                EcluseEntryState::Building
                | EcluseEntryState::Red
                | EcluseEntryState::Passed
                | EcluseEntryState::Landed
                | EcluseEntryState::Ejected => own_build(entry),
            };
            if let Some(build) = build {
                latest.insert((q.repo.to_lowercase(), entry.pr), build);
            }
        }
    }
    latest
}

/// The build of `entry`'s own candidate, when it has one.
fn own_build(entry: &EcluseEntry) -> Option<QueueBuild<'_>> {
    Some(QueueBuild {
        candidate: entry.candidate.as_deref()?,
        checks: &entry.checks,
        started: entry.build_started,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use serde_json::json;

    use super::*;

    /// An écluse `/v1/queues` entry of pull request `pr` in `state`, with candidate `c<pr>` unless queued and one
    /// `pr / rust` check in `checks` (`none`: no checks).
    fn entry(pr: u64, state: &str, checks: &str) -> Value {
        json!({
            "id": pr, "pr": pr, "head_sha": format!("h{pr}"), "title": format!("t{pr}"), "requested_by": "label",
            "state": state, "candidate": (state != "queued").then(|| format!("c{pr}")),
            "build_started": (state != "queued").then_some(100.0), "eject_reason": null, "detail": null,
            "created": 1.0, "updated": 2.0,
            "checks": if checks == "none" { json!([]) } else { json!([{"name": "pr / rust", "status": checks, "url": null}]) },
        })
    }

    #[allow(clippy::needless_pass_by_value)]
    fn queue(extra: Value, entries: Vec<Value>, recent: Vec<Value>) -> Value {
        let mut q = json!({
            "repo": "Les-Sherpas/Overlord", "base": "main", "depth": 3, "configured_depth": 3, "paused": false,
            "halted": null, "reds": 0, "health": null, "entries": entries, "recent": recent,
        });
        q.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        q
    }

    #[test]
    fn an_ecluse_before_batch_mode_reads_as_a_stack_queue_with_no_batch() {
        let q: EcluseQueue = serde_json::from_value(queue(
            json!({}),
            vec![entry(1, "building", "pending")],
            vec![],
        ))
        .unwrap();
        assert_eq!(
            (q.mode, q.batch_size, q.batch),
            (EcluseQueueMode::Stack, None, None)
        );
    }

    #[test]
    fn a_state_mode_or_reason_a_newer_ecluse_adds_reads_as_unknown_instead_of_failing_the_read() {
        let mut ejected = entry(2, "ejected", "none");
        ejected["eject_reason"] = json!("cosmic_ray");
        let q: EcluseQueue = serde_json::from_value(queue(
            json!({"mode": "train"}),
            vec![entry(1, "teleporting", "none")],
            vec![ejected],
        ))
        .unwrap();
        assert_eq!(q.mode, EcluseQueueMode::Unknown);
        assert_eq!(q.entries[0].state, EcluseEntryState::Unknown);
        assert_eq!(q.recent[0].eject_reason, Some(EcluseEjectReason::Unknown));
        assert!(
            queue_builds(std::slice::from_ref(&q)).is_empty(),
            "an unknown state records no build"
        );
    }

    #[test]
    fn a_batched_entry_takes_the_build_carrying_it_and_a_red_one_keeps_its_own() {
        let q: EcluseQueue = serde_json::from_value(queue(
            json!({"mode": "batch", "batch_size": 2,
                   "batch": {"passed": [], "building": 2, "carries": [1, 2], "suspects": [], "queued": [3, 4]}}),
            vec![
                entry(1, "batched", "none"),
                entry(2, "building", "pending"),
                entry(3, "batched", "none"),
                entry(4, "queued", "none"),
            ],
            vec![entry(5, "red", "failure")],
        ))
        .unwrap();
        let builds = queue_builds(std::slice::from_ref(&q));
        let build = |pr: u64| {
            builds
                .get(&("les-sherpas/overlord".to_owned(), pr))
                .copied()
        };
        assert_eq!(
            build(1),
            build(2),
            "a carried entry is tested by the building one's candidate"
        );
        assert_eq!(build(2).unwrap().candidate, "c2");
        assert_eq!(
            build(3),
            None,
            "made for the next batch, not yet in a build"
        );
        assert_eq!(build(4), None);
        let red = build(5).unwrap();
        assert_eq!(
            (red.candidate, red.checks[0].status),
            ("c5", EcluseCheckStatus::Failure)
        );
    }

    #[test]
    fn a_batch_entry_that_passed_on_the_build_behind_it_keeps_that_build() {
        let q: EcluseQueue = serde_json::from_value(queue(
            json!({"mode": "batch", "batch": {"passed": [1, 2], "building": null, "carries": [], "suspects": [], "queued": []}}),
            vec![entry(1, "passed", "none"), entry(2, "passed", "success")],
            vec![entry(9, "landed", "none")],
        ))
        .unwrap();
        let builds = queue_builds(std::slice::from_ref(&q));
        assert_eq!(
            builds.keys().map(|(_, pr)| *pr).collect::<Vec<_>>(),
            [2],
            "entries whose own candidate was never pushed record nothing: {builds:?}"
        );
        let stack = EcluseQueue {
            mode: EcluseQueueMode::Stack,
            ..q
        };
        assert_eq!(
            queue_builds(std::slice::from_ref(&stack)).len(),
            3,
            "in stack mode every built entry records its own candidate"
        );
    }

    #[test]
    fn the_ecluse_file_names_its_label_or_the_default_and_a_bad_one_is_an_error() {
        assert_eq!(lane_file("depth = 2\n").unwrap().label, DEFAULT_LABEL);
        assert_eq!(lane_file("label = \"merge\"\n").unwrap().label, "merge");
        assert!(lane_file("label = 3\n").is_err());
        assert!(lane_file("label = \"\"\n").is_err());
        assert!(lane_file("label = [").is_err());
    }

    #[test]
    fn the_ecluse_file_names_its_admission_checks_or_none_and_a_bad_one_is_an_error() {
        assert_eq!(
            lane_file("admission_checks = [\"rust\", \"pr / *\"]\n").unwrap(),
            LaneFile {
                label: DEFAULT_LABEL.to_owned(),
                admission_checks: vec!["rust".to_owned(), "pr / *".to_owned()],
            }
        );
        assert_eq!(
            lane_file("label = \"q\"\n").unwrap().admission_checks,
            Vec::<String>::new()
        );
        assert!(lane_file("admission_checks = \"rust\"\n").is_err());
        assert!(lane_file("admission_checks = [3]\n").is_err());
    }
}
