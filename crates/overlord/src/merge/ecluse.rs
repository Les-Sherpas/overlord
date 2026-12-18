//! The écluse lanes: a repository écluse, the merge queue, lands is never landed by a call. Its lane is decided per
//! slot, each slots pass reading it once per repository ([`Lanes`]):
//!
//! - **label lane**: [`LANE_FILE`] exists on the repository's default branch and the slot's base is that branch. The
//!   round a slot is callable, overlordd approves its head as its own GitHub App and adds the file's label
//!   ([`label`]); écluse admits the labelled, approved, green pull request and merges it. Whether the head is green is
//!   judged as écluse admits it: on the file's `admission_checks` ([`LaneFile`], `ci::admission_ci`), never on
//!   écluse's own check run, a red one left by an ejection or a queue-run outage included;
//! - **POST lane**: else `merge.ecluse-repos` names the repository: the round a slot is callable overlordd approves its
//!   head as its App, then puts its pull request in écluse's queue (`POST /v1/entries`, pinned to the head), once per
//!   head ([`QUEUED`]). The mass-deletion gate and the ready gate (`super::ready_gate`) run first: a head that fails the
//!   ready gate (no check, a required check missing, a red one, a conflict) goes back to `preparing` ([`NOT_READY`]), one
//!   whose checks still run waits a round. Its checks are judged on every check but écluse's own (écluse's queue config
//!   is not in the repository); the squash title and body are the Conventional Commit message the land would have
//!   written;
//! - else Overlord's own land.
//!
//! In both écluse lanes only an approving verdict lets a slot through (no low-risk merge before its review),
//! `merge_call` refuses the slot, and the land does nothing for one (a call made before the repository joined the lane
//! waits for its call to end): only écluse merges there. When [`LANE_FILE`] cannot be read the lane is unknown and
//! nothing is called, landed or labelled for the repository that pass. A `changes` verdict is posted to GitHub as the
//! App's request for changes on the head. The slot settles `merged` from GitHub as any merged pull request does, and an
//! ejection (écluse's check run `écluse` on the head turning red) settles `ci-red` as any red check: its session pushes
//! a fix, or marks it ready again on the same head with a `ci_override` covering `écluse`, and it is labelled or queued
//! again, since neither lane reads écluse's check. A `ci_override` on the head covers, there too, only the checks it
//! names.
//!
//! écluse's API answers at `merge.ecluse-url` (`https://ecluse.sherpas.com` on the shared GKE cluster), with the bearer
//! token in the state dir's `ecluse-token` (0600): the value Secret Manager holds as `gke-apps-ecluse-api-token`.
//!
//! [`queues`] reads écluse's queues back (`GET /v1/queues`) for plugins (`ecluse.queues`, `api::routes::plugin_v1`): the
//! browser never talks to écluse, which sits behind an IP allowlist and this token.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::conventional::{MergedPr, required_for, squash_message};
use overlord_core::exec::Ran;
use overlord_core::github::{CheckRead, CheckState, CiCheck};
use overlord_core::http::HttpClient;
use overlord_core::{Env, Error, Exec};
use overlord_db::Db;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::attach::{not_conventional, repo_auth};
use super::ci::slot_ci;
use super::facts::list;
use super::gh::{call_with, file_at, ignored_checks};
use super::policy::conventional_owners;
use super::ready_gate::{NotReady, ReadyFacts, ReadyRead, not_ready, read_ready};
use super::renumber::{ask_renumber, renumber_asked_on};
use super::sequenced::{Claim, Sequenced, logged_claims};
use super::slots::{
    Slot, SlotState, event, event_logged, set_state, slot_of_no, tell_orchestrator, tell_worker,
};
use crate::github_app::daemon::{DaemonGithub, GhAuth};
use crate::locks::lock;
use crate::sha::short;
use crate::store::stored::stored_text;
use crate::store::task_link_checks::TrunkCiKind;
use crate::swarm::Swarm;

/// `merge.ecluse-repos`: the repositories écluse lands (`owner/repo`, comma separated; empty for none).
pub const REPOS: &str = "merge.ecluse-repos";
/// `merge.ecluse-url`: where écluse's API answers.
pub const URL: &str = "merge.ecluse-url";
pub const URL_DEFAULT: &str = "http://127.0.0.1:8791";
/// The slot's head went to écluse's queue: detail, the head.
pub const QUEUED: &str = "ecluse-queued";
/// écluse, or the gates before it, refused the slot's head: detail, the head. Asked again only on a new head.
pub const REFUSED: &str = "ecluse-refused";
/// The slot's head failed the ready gate as écluse would queue it, so the slot went back to `preparing`: detail,
/// `<head> <why>`. Queued once its session marks it ready again, on that head too.
pub const NOT_READY: &str = "ecluse-not-ready";

/// overlordd's App posted its approving review on the slot's head: detail, the head.
pub const APPROVED: &str = "ecluse-approved";
/// overlordd's App posted its request for changes on the slot's head, after a `changes` verdict: detail, the head.
pub const CHANGES_REQUESTED: &str = "ecluse-changes-requested";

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

/// Whether `merge.ecluse-repos` names `repo` in workspace `key`: the POST lane, unless [`LANE_FILE`] puts it in the
/// label lane.
pub fn in_post_lane(db: &Db, key: &str, repo: &str) -> Result<bool, Error> {
    Ok(list(&stored_text(db, key, REPOS, "")?)
        .iter()
        .any(|r| r.eq_ignore_ascii_case(repo)))
}

/// How a slot's pull request lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lane {
    /// écluse admits it once it carries the file's label and overlordd's approval, on the file's admission checks
    /// ([`label`]).
    Label(LaneFile),
    /// overlordd posts it to écluse's API ([`enqueue`]).
    Post,
    /// Overlord's own land, after the orchestrator's call.
    Land,
}

impl Lane {
    /// Whether écluse merges it: no call, no land, no merge before its review.
    pub fn is_ecluse(&self) -> bool {
        !matches!(self, Lane::Land)
    }

    /// The check names écluse admits a head on in this lane (`ci::admission_ci`): the label lane's file's, the POST
    /// lane's none named (every check but écluse's own); `None` for Overlord's own land, which reads every check.
    pub fn admission(&self) -> Option<&[String]> {
        match self {
            Lane::Label(file) => Some(&file.admission_checks),
            Lane::Post => Some(&[]),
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
        Ok(if in_post_lane(&lock(db), key, &slot.repo)? {
            Lane::Post
        } else {
            Lane::Land
        })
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

/// GitHub's `reviewDecision` of `repo#pr`: `APPROVED`, `CHANGES_REQUESTED`, `REVIEW_REQUIRED`, or empty.
async fn review_decision(
    exec: &Arc<dyn Exec>,
    auth: &GhAuth,
    repo: &str,
    pr: i64,
) -> Result<String, Error> {
    let number = pr.to_string();
    let ran = gh(
        exec,
        auth,
        &[
            "gh",
            "pr",
            "view",
            &number,
            "--repo",
            repo,
            "--json",
            "reviewDecision",
        ],
    )
    .await;
    if ran.code != 0 {
        return Err(gh_error(
            &format!("gh pr view {repo}#{pr} reviewDecision"),
            &ran,
        ));
    }
    let read: Value = serde_json::from_str(&ran.out)
        .map_err(|e| Error::internal(format!("gh pr view {repo}#{pr}: malformed reply: {e}")))?;
    Ok(read
        .get("reviewDecision")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned())
}

/// Post a review `event` (`APPROVE`, `REQUEST_CHANGES`) on `head` of `repo#pr`, as `auth`.
async fn post_review(
    exec: &Arc<dyn Exec>,
    auth: &GhAuth,
    repo: &str,
    pr: i64,
    head: &str,
    event: &str,
    body: &str,
) -> Result<(), Error> {
    let path = format!("repos/{repo}/pulls/{pr}/reviews");
    let (event, commit, body) = (
        format!("event={event}"),
        format!("commit_id={head}"),
        format!("body={body}"),
    );
    let ran = gh(
        exec,
        auth,
        &[
            "gh", "api", "-X", "POST", &path, "-f", &event, "-f", &commit, "-f", &body,
        ],
    )
    .await;
    if ran.code != 0 {
        return Err(gh_error(&format!("gh api {path} ({event})"), &ran));
    }
    Ok(())
}

/// Make sure `slot`'s head carries an approving review by overlordd's App, once per head ([`APPROVED`]): posted unless
/// GitHub already counts the pull request approved. The caller checked that Overlord's verdict approves this head.
/// `Ok(Err(why))` when the App cannot approve there.
pub(super) async fn ensure_approved(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    pr: i64,
) -> Result<Result<(), String>, Error> {
    let (key, head) = (slot.workspace.as_str(), slot.head_sha.as_str());
    if event_logged(&s.db(), key, slot.slot_no, APPROVED, head)? {
        return Ok(Ok(()));
    }
    let auth = match app_of(&s.github, &slot.repo, "approve its head").await? {
        Ok(auth) => auth,
        Err(why) => return Ok(Err(why)),
    };
    if review_decision(exec, &auth, &slot.repo, pr).await? == "APPROVED" {
        return Ok(Ok(()));
    }
    let body = format!(
        "Overlord's review approved {} (merge slot {}).",
        short(head),
        slot.label()
    );
    post_review(exec, &auth, &slot.repo, pr, head, "APPROVE", &body).await?;
    event(&s.db(), key, slot.slot_no, s.now(), APPROVED, head)?;
    Ok(Ok(()))
}

/// Post `note`, a `changes` verdict on `slot`'s head, as the App's request for changes on that head, once per head
/// ([`CHANGES_REQUESTED`]). `Ok(Err(why))` when the App cannot review there.
pub(super) async fn request_changes(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    pr: i64,
    note: &str,
) -> Result<Result<(), String>, Error> {
    let (key, head) = (slot.workspace.as_str(), slot.head_sha.as_str());
    if event_logged(&s.db(), key, slot.slot_no, CHANGES_REQUESTED, head)? {
        return Ok(Ok(()));
    }
    let auth = match app_of(&s.github, &slot.repo, "request changes on its head").await? {
        Ok(auth) => auth,
        Err(why) => return Ok(Err(why)),
    };
    let body = if note.trim().is_empty() {
        format!("Overlord's review asked for changes on {}.", short(head))
    } else {
        format!(
            "Overlord's review asked for changes on {}: {note}",
            short(head)
        )
    };
    post_review(exec, &auth, &slot.repo, pr, head, "REQUEST_CHANGES", &body).await?;
    event(&s.db(), key, slot.slot_no, s.now(), CHANGES_REQUESTED, head)?;
    Ok(Ok(()))
}

/// Add `label` to `repo#pr`, as overlordd's App.
pub(super) async fn add_label(
    exec: &Arc<dyn Exec>,
    auth: &GhAuth,
    repo: &str,
    pr: i64,
    label: &str,
) -> Result<(), Error> {
    let path = format!("repos/{repo}/issues/{pr}/labels");
    let field = format!("labels[]={label}");
    let ran = gh(
        exec,
        auth,
        &["gh", "api", "-X", "POST", &path, "-f", &field],
    )
    .await;
    if ran.code != 0 {
        return Err(gh_error(&format!("gh api {path} (add `{label}`)"), &ran));
    }
    Ok(())
}

/// Remove `label` from `repo#pr`; a label the pull request no longer carries is removed already.
pub(super) async fn remove_label(
    exec: &Arc<dyn Exec>,
    auth: &GhAuth,
    repo: &str,
    pr: i64,
    label: &str,
) -> Result<(), Error> {
    let name = percent_encoding::utf8_percent_encode(label, percent_encoding::NON_ALPHANUMERIC);
    let path = format!("repos/{repo}/issues/{pr}/labels/{name}");
    let ran = gh(exec, auth, &["gh", "api", "-X", "DELETE", &path]).await;
    if ran.code != 0 && !ran.err.contains("HTTP 404") {
        return Err(gh_error(&format!("gh api {path} (remove `{label}`)"), &ran));
    }
    Ok(())
}

/// Who writes labels on `repo`: overlordd's App, which also approved the head.
pub(super) async fn label_auth(
    github: &DaemonGithub,
    repo: &str,
) -> Result<Result<GhAuth, String>, Error> {
    app_of(github, repo, "label its pull requests").await
}

/// What an enqueue asks écluse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub repo: String,
    pub base: String,
    pub pr: i64,
    pub head: String,
    pub title: String,
    pub message: String,
    pub requested_by: String,
}

/// écluse's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Queued (or already was): its entry id.
    Queued(i64),
    /// 409, 401, 400: écluse will not queue it, in its words.
    Refused(String),
}

/// How a lane names what it does with a slot's head, in its notes and notices.
#[derive(Debug, Clone, Copy)]
struct Doing {
    /// `queued in écluse`, `labelled for écluse`.
    done: &'static str,
    /// The mass-deletion gate's words: `cannot be queued`.
    refused: &'static str,
}

const QUEUING: Doing = Doing {
    done: "queued in écluse",
    refused: "cannot be queued",
};
const LABELLING: Doing = Doing {
    done: "labelled for écluse",
    refused: "cannot be labelled",
};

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
    doing: Doing,
    now: f64,
) -> Result<Option<ReadyRead>, Error> {
    let key = slot.workspace.as_str();
    let head = slot.head_sha.as_str();
    if let Some(refusal) =
        super::mass_deletion::gate(&s.db, exec, &s.github, key, slot, Some(head), doing.refused)
            .await?
    {
        refuse(s, slot, &refusal, doing, now).await?;
        return Ok(None);
    }
    let read = read_ready(&s.db, exec, &s.github, key, &slot.repo, pr).await?;
    if read.view.head != head {
        return Ok(None);
    }
    let ignored = ignored_checks(&s.db(), key)?;
    let covered =
        slot_ci(&s.db(), key, slot.slot_no)?.map_or_default(|c| c.covered_on(head).to_vec());
    if let Some(problem) = not_ready(&ReadyFacts {
        mergeable: &read.view.mergeable,
        rollup: &read.view.rollup,
        ignored: &ignored,
        required: &read.required,
        covered: &covered,
        admission: Some(admission),
    }) {
        // Still settling on GitHub: the next round reads it again.
        if !matches!(problem, NotReady::Running(_) | NotReady::MergeableUnknown) {
            unready(s, slot, &problem, doing, now).await?;
        }
        return Ok(None);
    }
    Ok(Some(read))
}

/// Put `slot`'s head in écluse's queue, once per head, approved first by overlordd's App. Every refusal is told to the
/// orchestrator once per head; a failure to reach GitHub or écluse is returned, and the next round tries again.
pub async fn enqueue(s: &Swarm, exec: &Arc<dyn Exec>, slot: &Slot, now: f64) -> Result<(), Error> {
    let key = slot.workspace.as_str();
    let head = slot.head_sha.as_str();
    let Some(pr) = slot.pr else { return Ok(()) };
    {
        let db = s.db();
        if event_logged(&db, key, slot.slot_no, QUEUED, head)?
            || event_logged(&db, key, slot.slot_no, REFUSED, head)?
        {
            return Ok(());
        }
    }
    let Some(read) = gates(s, exec, slot, pr, &[], QUEUING, now).await? else {
        return Ok(());
    };
    let view = &read.view;
    let owners = conventional_owners(&s.db(), key)?;
    let (title, message) = if owners.is_some_and(|o| required_for(&slot.repo, &o)) {
        let own = MergedPr {
            number: pr,
            title: &view.title,
            body: &view.body,
        };
        match squash_message(&own, &[]) {
            Ok(m) => (m.subject, m.body),
            Err(e) => {
                return refuse(s, slot, &not_conventional(&slot.repo, &e), QUEUING, now).await;
            }
        }
    } else {
        (format!("{} (#{pr})", view.title), String::new())
    };
    let url = stored_text(&s.db(), key, URL, URL_DEFAULT)?;
    let token_file = s.state_dir()?.ecluse_token_file();
    let Ok(token) = std::fs::read_to_string(&token_file) else {
        return refuse(
            s,
            slot,
            &format!(
                "{} is missing: write écluse's API token there (0600), the value of Secret Manager's gke-apps-ecluse-api-token",
                token_file.display()
            ),
            QUEUING,
            now,
        )
        .await;
    };
    if let Err(why) = ensure_approved(s, exec, slot, pr).await? {
        return refuse(s, slot, &why, QUEUING, now).await;
    }
    let request = Request {
        repo: slot.repo.clone(),
        base: slot.base.clone(),
        pr,
        head: head.to_owned(),
        title,
        message,
        requested_by: format!("slot {} ({})", slot.label(), slot.session),
    };
    match post(&s.env, &url, token.trim(), &request).await? {
        Answer::Queued(id) => {
            event(&s.db(), key, slot.slot_no, now, QUEUED, head)?;
            tracing::info!(
                "overlordd: slots {key}: {} queued in écluse as entry {id}",
                slot.label()
            );
            Ok(())
        }
        Answer::Refused(why) => refuse(s, slot, &why, QUEUING, now).await,
    }
}

/// The slot's head carries écluse's label: detail, `<head> <label>`. Its label is on while it was logged more often than
/// [`UNLABELLED`] with the same detail.
pub const LABELLED: &str = "ecluse-labelled";
/// overlordd took the label off the slot's pull request again (or found it gone with the merge): detail, as
/// [`LABELLED`]'s.
pub const UNLABELLED: &str = "ecluse-unlabelled";

/// Whether `slot_no` carries the label `detail` (`<head> <label>`) overlordd added.
fn label_on(db: &Db, key: &str, slot_no: i64, detail: &str) -> Result<bool, Error> {
    let count = |kind: &str| -> Result<i64, Error> {
        Ok(db.conn().query_row(
            "SELECT COUNT(*) FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3 AND detail=?4",
            rusqlite::params![key, slot_no, kind, detail],
            |r| r.get(0),
        )?)
    };
    Ok(count(LABELLED)? > count(UNLABELLED)?)
}

/// The labels overlordd added in workspace `key` and has not taken off: each slot and its `<head> <label>` detail.
fn labels_on(db: &Db, key: &str) -> Result<Vec<(i64, String)>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT e.slot_no, e.detail FROM merge_event e WHERE e.workspace=?1 AND e.kind=?2
          GROUP BY e.slot_no, e.detail
         HAVING COUNT(*) > (SELECT COUNT(*) FROM merge_event u
                             WHERE u.workspace=?1 AND u.slot_no=e.slot_no AND u.kind=?3 AND u.detail=e.detail)",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![key, LABELLED, UNLABELLED], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Label callable `slot`'s head for écluse, once per head: what the land runs before a merge runs first (a sequenced
/// entry that collides is renumbered by the orchestrator, one another labelled slot claims waits for it to land, then
/// the mass-deletion and ready gates, on `lane`'s admission checks), then overlordd's App approves the head and adds
/// `lane`'s label. The caller checked the plan lists it callable, Overlord's verdict approves its head, its admission
/// checks pass and `merge.auto-merge` lets it go.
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
        if label_on(&db, key, slot.slot_no, &detail)?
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
    if gates(s, exec, slot, pr, &lane.admission_checks, LABELLING, now)
        .await?
        .is_none()
    {
        return Ok(());
    }
    if let Err(why) = ensure_approved(s, exec, slot, pr).await? {
        return refuse(s, slot, &why, LABELLING, now).await;
    }
    let auth = match label_auth(&s.github, &slot.repo).await? {
        Ok(auth) => auth,
        Err(why) => return refuse(s, slot, &why, LABELLING, now).await,
    };
    add_label(exec, &auth, &slot.repo, pr, label).await?;
    event(&s.db(), key, slot.slot_no, now, LABELLED, &detail)?;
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
            .any(|(no, detail)| *no == other.slot_no && detail.starts_with(&prefix))
        {
            return Ok(Some(claim));
        }
    }
    Ok(None)
}

/// Take écluse's label off every pull request overlordd labelled whose slot no longer holds it: cancelled or settled,
/// or its head moved. A slot still ready on the head it was labelled on keeps its label, whatever the plan makes of it
/// meanwhile: the pull request is in écluse's queue, and the plan deferring it behind another slot that shares a file
/// would only dequeue it (and cost its build). A merged slot's label went with the merge (écluse takes it off). A slot whose lane cannot be read this pass keeps its label until it can; a
/// failure is logged and the next round tries again.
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
    for (slot_no, detail) in labels {
        if let Err(e) = withdraw(s, exec, lanes, key, slot_no, &detail, now).await {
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
    now: f64,
) -> Result<(), Error> {
    let Some((head, label)) = detail.split_once(' ') else {
        return Ok(());
    };
    let Some(slot) = slot_of_no(&s.db(), key, slot_no)? else {
        return Ok(());
    };
    if slot.state == SlotState::Merged {
        return event(&s.db(), key, slot_no, now, UNLABELLED, detail);
    }
    if slot.state == SlotState::Ready && slot.head_sha == head {
        return Ok(());
    }
    let Some(pr) = slot.pr else { return Ok(()) };
    lanes.of(&s.db, exec, &s.github, key, &slot).await?;
    let auth = label_auth(&s.github, &slot.repo)
        .await?
        .map_err(Error::Unavailable)?;
    remove_label(exec, &auth, &slot.repo, pr, label).await?;
    event(&s.db(), key, slot_no, now, UNLABELLED, detail)?;
    tracing::info!(
        "overlordd: slots {key}: {} unlabelled `{label}` ({}, head {})",
        slot.label(),
        slot.state.as_str(),
        short(&slot.head_sha)
    );
    Ok(())
}

/// Post a `changes` verdict counted on `slot`'s head to GitHub as overlordd's App's request for changes, once per head,
/// when écluse lands its repository: GitHub then shows the pull request blocked, and écluse admits none of its heads
/// until a new one is approved. The caller read its lane.
pub async fn post_changes(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    slot: &Slot,
    note: &str,
) -> Result<(), Error> {
    let Some(pr) = slot.pr else { return Ok(()) };
    if let Err(why) = request_changes(s, exec, slot, pr, note).await? {
        tracing::info!(
            "overlordd: slots {}: {}: changes not posted to GitHub: {why}",
            slot.workspace,
            slot.label()
        );
    }
    Ok(())
}

/// Ready `slot`'s head fails the ready gate ([`not_ready`]) as écluse would get it: the slot goes back to `preparing`
/// with `problem` as its note, its session told what to fix and the orchestrator that it came back. Nothing when the
/// row changed since it was read.
async fn unready(
    s: &Swarm,
    slot: &Slot,
    problem: &NotReady,
    doing: Doing,
    now: f64,
) -> Result<(), Error> {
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
            let note = format!("not {}: {reason}", doing.done);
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
        "slot {label} was not {} and is preparing again: {}",
        doing.done,
        problem.refusal(&label, &slot.base, head)
    );
    if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {key}: {label}: not ready for écluse: its session not told: {}",
            e.message()
        );
    }
    let body = format!(
        "slot {label} (`{}`) was ready but not {}: {reason}. It is preparing until its session fixes it and marks it \
         ready again.",
        slot.name(),
        doing.done
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {key}: {label}: not ready for écluse: nobody told: {}",
            e.message()
        );
    }
    Ok(())
}

async fn refuse(s: &Swarm, slot: &Slot, why: &str, doing: Doing, now: f64) -> Result<(), Error> {
    event(
        &s.db(),
        &slot.workspace,
        slot.slot_no,
        now,
        REFUSED,
        &slot.head_sha,
    )?;
    let body = format!(
        "slot {} ({}) is callable but écluse lands {} and it was not {}: {why}. Nothing is retried on this head.",
        slot.label(),
        slot.name(),
        slot.repo,
        doing.done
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

/// `POST {url}/v1/entries`, through `env`'s HTTP routes (a test answers it in process).
pub async fn post(env: &Env, url: &str, token: &str, r: &Request) -> Result<Answer, Error> {
    let body = json!({
        "repo": r.repo,
        "base": r.base,
        "pr": r.pr,
        "head_sha": r.head,
        "title": r.title,
        "message": r.message,
        "requested_by": r.requested_by,
    });
    let auth = format!("Bearer {token}");
    let headers = [
        ("content-type", "application/json"),
        ("authorization", auth.as_str()),
    ];
    let endpoint = format!("{}/v1/entries", url.trim_end_matches('/'));
    let reply = HttpClient::new(env)?
        .send("POST", &endpoint, &headers, Some(body.to_string()), None)
        .await
        .map_err(|e| Error::Unavailable(format!("écluse at {url}: {e}")))?;
    let answer: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
    let said = || {
        answer
            .get("error")
            .and_then(Value::as_str)
            .map_or_else(|| reply.body.clone(), str::to_owned)
    };
    match reply.status {
        200 | 201 => answer
            .get("id")
            .and_then(Value::as_i64)
            .map(Answer::Queued)
            .ok_or_else(|| {
                Error::internal(format!(
                    "écluse queued it but named no entry: {}",
                    reply.body
                ))
            }),
        400 | 401 | 409 => Ok(Answer::Refused(said())),
        other => Err(Error::Unavailable(format!(
            "écluse answered {other}: {}",
            said()
        ))),
    }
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

/// Whether this round reads écluse for workspace `key`: one of `slots` (its live slots) is of a repository in the lane,
/// or a link's queue build recorded within [`QUEUE_BUILD_WATCH_SECONDS`] still runs. Never with no lane at all.
pub fn queue_builds_watched(db: &Db, key: &str, slots: &[Slot], now: f64) -> Result<bool, Error> {
    let repos = list(&stored_text(db, key, REPOS, "")?);
    if repos.is_empty() {
        return Ok(false);
    }
    if slots
        .iter()
        .any(|t| repos.iter().any(|r| r.eq_ignore_ascii_case(&t.repo)))
    {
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
/// newer finished one over an older. A queue écluse could not be read leaves every row as it was, and is logged.
pub async fn record_queue_builds(s: &Swarm, key: &str, now: f64) {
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
    let db = s.db();
    for ((repo, pr), build) in queue_builds(&queues) {
        let recorded = i64::try_from(pr)
            .map_err(Error::internal)
            .and_then(|pr| crate::store::task_links::link_of_pr(&db, key, &repo, pr, None))
            .and_then(|link| {
                let Some(link_id) = link else { return Ok(()) };
                let reads: Vec<CheckRead> =
                    build.checks.iter().map(|c| c.read(build.started)).collect();
                crate::store::task_link_checks::record_trunk(
                    &db,
                    key,
                    link_id,
                    TrunkCiKind::Queue,
                    build.candidate,
                    &reads,
                    now,
                )
            });
        if let Err(e) = recorded {
            tracing::warn!(
                "overlordd: slots {key}: écluse queue build of {repo}#{pr}: {}",
                e.message()
            );
        }
    }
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
    use std::sync::{Arc, Mutex};

    use overlord_core::http::{HttpRoute, HttpRoutes};

    use super::*;

    /// Each request écluse got: its `authorization` header and its body.
    type Got = Arc<Mutex<Vec<(String, Value)>>>;

    /// An environment where `http://ecluse.test` answers `status` with `reply`, keeping each request it got.
    fn routed(status: u16, reply: Value) -> (Env, Got) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&got);
        let routes = HttpRoutes::sealed().with(
            "http://ecluse.test",
            HttpRoute::from_fn(move |req: http::Request<Vec<u8>>| {
                let auth = req
                    .headers()
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                kept.lock()
                    .unwrap()
                    .push((auth, serde_json::from_slice(req.body()).unwrap()));
                http::Response::builder()
                    .status(status)
                    .header("content-type", "application/json")
                    .body(reply.to_string().into_bytes())
                    .unwrap()
            }),
        );
        (Env::empty().with_http_routes(routes), got)
    }

    fn request() -> Request {
        Request {
            repo: "Les-Sherpas/mimic".into(),
            base: "main".into(),
            pr: 12,
            head: "abc".into(),
            title: "feat(x): y (#12)".into(),
            message: "Changelog: fix(db): z".into(),
            requested_by: "slot #3 (s)".into(),
        }
    }

    #[tokio::test]
    async fn a_queued_entry_answers_its_id_and_the_request_carries_the_token_and_squash_message() {
        let (env, got) = routed(201, json!({"id": 7, "state": "queued"}));
        assert_eq!(
            post(&env, "http://ecluse.test/", "tok", &request())
                .await
                .unwrap(),
            Answer::Queued(7)
        );
        let (auth, sent) = got.lock().unwrap()[0].clone();
        assert_eq!(auth, "Bearer tok");
        assert_eq!(
            (sent["head_sha"].as_str(), sent["pr"].as_i64()),
            (Some("abc"), Some(12))
        );
        assert_eq!(sent["message"], "Changelog: fix(db): z");
    }

    #[tokio::test]
    async fn a_refusal_is_ecluses_reason_and_an_outage_is_an_error_to_retry() {
        let (env, _) = routed(
            409,
            json!({"error": "the queue Les-Sherpas/mimic#main is halted: tree"}),
        );
        assert_eq!(
            post(&env, "http://ecluse.test", "tok", &request())
                .await
                .unwrap(),
            Answer::Refused("the queue Les-Sherpas/mimic#main is halted: tree".into())
        );
        let (env, _) = routed(503, json!({"error": "busy"}));
        assert!(matches!(
            post(&env, "http://ecluse.test", "tok", &request()).await,
            Err(Error::Unavailable(_))
        ));
        let (env, _) = routed(201, json!({}));
        assert!(matches!(
            post(&env, "http://elsewhere.test", "tok", &request()).await,
            Err(Error::Unavailable(_))
        ));
    }

    #[test]
    fn a_repository_is_in_the_post_lane_once_named_in_any_case() {
        use crate::store::workspaces::{WorkspaceFields, init_workspace};
        let db = overlord_db::testdb();
        init_workspace(&db, "/k", "K", 0.0, &WorkspaceFields::default()).unwrap();
        assert!(!in_post_lane(&db, "/k", "Les-Sherpas/mimic").unwrap());
        crate::store::stored::store_value(&db, "/k", REPOS, "les-sherpas/MIMIC, o/r", 0.0).unwrap();
        assert!(in_post_lane(&db, "/k", "Les-Sherpas/mimic").unwrap());
        assert!(!in_post_lane(&db, "/k", "Les-Sherpas/overlord").unwrap());
    }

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
