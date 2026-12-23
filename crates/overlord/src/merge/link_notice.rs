//! A task's holder hears its pull requests (docs/design/2026-12-12-task-prs, "Events and notices"): a check red on a
//! slot's head with its failed step (`check-red`, from [`super::ci_red::tell_red_checks`], once per head and check), a
//! slot's pull request merged (`pr-merged`, or `all-merged` when it was the task's last link still to land) or closed
//! unmerged (`pr-closed`), from the slots pass's sweep of the slots that settled ([`tell_settled`], once per slot,
//! retried while it fails). Each is `[<slug>] task link: …` with prose, then its facts as JSON: [`TaskLinkNotice`],
//! `"notice": "task-link"`, `"version"` [`VERSION`]. The JSON's schema is a contract, committed as
//! `contract/task-link/v2/notice.schema.json` ([`schema`], `just task-link-schema`); a change that breaks it is a
//! version 3. Version 1 (`contract/task-link/v1/`, frozen) also carried the failed step's log in the facts; version 2
//! keeps it in the prose only, fenced as untrusted data ([`FailedStep::text`]).

use overlord_core::Error;
use overlord_core::github::CiCheck;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::ci_red::FailedStep;
use super::slots::{SETTLED_KINDS_SQL, Slot, event_kind, tell_holder};
use crate::sha::short;
use crate::store::task_links::{Left, left_links, merged_links};
use crate::swarm::Swarm;

/// The version of [`TaskLinkNotice`]'s JSON; bumped, with a new `contract/task-link/v<N>/`, when it breaks.
pub const VERSION: u32 = 2;

/// The notice kind its JSON names: `"notice": "task-link"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum TaskLinkKind {
    #[serde(rename = "task-link")]
    TaskLink,
}

/// The facts a task-link notice ends with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TaskLinkNotice {
    pub notice: TaskLinkKind,
    pub version: u32,
    /// The task's slug.
    pub task: String,
    #[serde(flatten)]
    pub event: LinkEvent,
}

/// Which pipeline a red check ran in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CheckOn {
    /// The pull request's own head.
    #[default]
    Pr,
    /// A push pipeline on its base, on or after its merge commit.
    Push,
    /// A tag pipeline (a release build) on a commit holding its merge.
    Tag,
}

impl CheckOn {
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes a reference"
    )]
    fn is_pr(&self) -> bool {
        *self == CheckOn::Pr
    }
}

/// The pipeline a red check ran in after its pull request merged: the push or tag half of [`CheckOn`], so a post-merge
/// reader has no pull-request case to handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostMergeOn {
    /// A push pipeline on its base, on or after its merge commit.
    Push,
    /// A tag pipeline (a release build) on a commit holding its merge.
    Tag,
}

impl From<PostMergeOn> for CheckOn {
    fn from(on: PostMergeOn) -> CheckOn {
        match on {
            PostMergeOn::Push => CheckOn::Push,
            PostMergeOn::Tag => CheckOn::Tag,
        }
    }
}

/// What happened to one of the task's pull requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum LinkEvent {
    /// A check failed: on the head of merge slot `slot`'s pull request (`on` absent or `pr`), or on the push or tag
    /// pipeline of its base after that pull request merged (`on` `push` or `tag`, `head` the commit it ran on).
    CheckRed {
        slot: i64,
        /// `owner/name`, lowercased.
        repo: String,
        pr: i64,
        /// The full sha the check ran on.
        head: String,
        /// The check's name as GitHub shows it (`main / rust`).
        check: String,
        /// The check's page; empty when it has none.
        url: String,
        /// Its failed step, when Actions could be read.
        failed_step: Option<StepFacts>,
        /// Which pipeline ran it; absent for the pull request's own.
        #[serde(default, skip_serializing_if = "CheckOn::is_pr")]
        on: CheckOn,
    },
    /// Merge slot `slot`'s pull request merged; `left` are the task's links still to land, never empty.
    PrMerged {
        slot: i64,
        repo: String,
        pr: i64,
        /// The commit it merged as, when GitHub said.
        merge_sha: Option<String>,
        left: Vec<LeftLink>,
    },
    /// Merge slot `slot`'s pull request was closed unmerged on GitHub: the slot is cancelled.
    PrClosed { slot: i64, repo: String, pr: i64 },
    /// Merge slot `slot`'s pull request merged, and it was the task's last link to land: `prs` are every pull request
    /// of the task that merged.
    AllMerged {
        slot: i64,
        merge_sha: Option<String>,
        prs: Vec<MergedLink>,
    },
}

/// A check's failed step: `<workflow>/<step>`. Its log is in the notice's prose, fenced as untrusted data, never in
/// the facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StepFacts {
    pub step: String,
}

/// A link of the task still to land: `pr` is null while its branch has no pull request yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LeftLink {
    pub repo: String,
    pub branch: String,
    pub pr: Option<i64>,
}

/// A pull request of the task that merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergedLink {
    pub repo: String,
    pub pr: i64,
}

impl TaskLinkNotice {
    pub fn new(task: &str, event: LinkEvent) -> TaskLinkNotice {
        TaskLinkNotice {
            notice: TaskLinkKind::TaskLink,
            version: VERSION,
            task: task.to_owned(),
            event,
        }
    }

    /// The subject after `[<slug>] `: `task link: o/r#7 check red: rust`, `task link: o/r#7 merged`, `task
    /// link: o/r#7 closed`, `task link: every pull request merged`.
    pub fn subject(&self) -> String {
        match &self.event {
            LinkEvent::CheckRed {
                repo,
                pr,
                check,
                on,
                ..
            } => match on {
                CheckOn::Pr => format!("task link: {repo}#{pr} check red: {check}"),
                CheckOn::Push => format!("task link: {repo}#{pr} merged, push CI red: {check}"),
                CheckOn::Tag => format!("task link: {repo}#{pr} merged, release CI red: {check}"),
            },
            LinkEvent::PrMerged { repo, pr, .. } => format!("task link: {repo}#{pr} merged"),
            LinkEvent::PrClosed { repo, pr, .. } => format!("task link: {repo}#{pr} closed"),
            LinkEvent::AllMerged { .. } => "task link: every pull request merged".to_owned(),
        }
    }

    /// The notice's body: `prose`, then the facts as JSON.
    pub fn body(&self, prose: &str) -> String {
        let facts = serde_json::to_string(self).unwrap_or_default();
        format!("{prose}\n\n```json\n{facts}\n```")
    }
}

/// The JSON Schema `contract/task-link/v2/notice.schema.json` commits.
pub fn schema() -> Value {
    serde_json::to_value(schemars::schema_for!(TaskLinkNotice)).unwrap_or(Value::Null)
}

fn step_facts(step: &FailedStep) -> Option<StepFacts> {
    match step {
        FailedStep::Read { step, .. } => Some(StepFacts { step: step.clone() }),
        FailedStep::Unread(_) => None,
    }
}

/// `o/r#3`, or `o/r (branch `feat/x`, no pull request yet)`, comma-separated.
fn left_text(left: &[LeftLink]) -> String {
    left.iter()
        .map(|l| match l.pr {
            Some(pr) => format!("{}#{pr}", l.repo),
            None => format!("{} (branch `{}`, no pull request yet)", l.repo, l.branch),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

async fn send(s: &Swarm, slot: &Slot, notice: &TaskLinkNotice, prose: &str) -> Result<bool, Error> {
    tell_holder(
        &s.db,
        s.notify.as_ref(),
        slot,
        &notice.subject(),
        None,
        &notice.body(prose),
    )
    .await
}

/// Tell `slot`'s holder that `check` failed on `head`, its pull request `pr`'s head, with its failed `step`. True
/// when told; false when no live session holds the slot.
pub async fn tell_check_red(
    s: &Swarm,
    slot: &Slot,
    pr: i64,
    head: &str,
    check: &CiCheck,
    step: &FailedStep,
) -> Result<bool, Error> {
    let notice = TaskLinkNotice::new(
        &slot.slug,
        LinkEvent::CheckRed {
            slot: slot.slot_no,
            repo: slot.repo.to_lowercase(),
            pr,
            head: head.to_owned(),
            check: check.name.clone(),
            url: check.url.clone(),
            failed_step: step_facts(step),
            on: CheckOn::Pr,
        },
    );
    let prose = format!(
        "{} failed on the head {} of your pull request `{}#{pr}` (slot {}). Fixing it comes before anything else, \
         even when it comes from the base: rebase onto the fixed base or fix it in this pull request and say so; \
         `ci_override` (`merge_update`) is only for a failure no change can fix. Read the failure below, fix it and \
         push; use `merge_review_start` on the new head and record its verified result with `merge_review`. Overlord \
         marks the slot ready once its review is clean and every check is green. A red head is never called. This is \
         said once for this head and check.\n\n{}",
        check.name,
        short(head),
        slot.repo,
        slot.label(),
        step.text(),
    );
    send(s, slot, &notice, &prose).await
}

/// Tell `slot`'s holder that `check` failed in the `on` pipeline (push or tag) of `sha` on its base, after its pull
/// request `pr` merged, with the failed `step`. True when told; false when no live session holds the slot.
pub async fn tell_post_merge_red(
    s: &Swarm,
    slot: &Slot,
    pr: i64,
    sha: &str,
    on: PostMergeOn,
    check: &CiCheck,
    step: &FailedStep,
) -> Result<bool, Error> {
    let notice = TaskLinkNotice::new(
        &slot.slug,
        LinkEvent::CheckRed {
            slot: slot.slot_no,
            repo: slot.repo.to_lowercase(),
            pr,
            head: sha.to_owned(),
            check: check.name.clone(),
            url: check.url.clone(),
            failed_step: step_facts(step),
            on: on.into(),
        },
    );
    let pipeline = match on {
        PostMergeOn::Tag => "release (tag) pipeline",
        PostMergeOn::Push => "push pipeline",
    };
    let prose = format!(
        "{} failed in the {pipeline} of {} on {}, after your pull request `{}#{pr}` (slot {}) merged into it: what \
         you merged may have broken it. Read the failure below; if your change caused it, fix it in a new pull request \
         (order a slot for it) before anything else; if it did not, say so to the orchestrator with the link. This is \
         said once for this commit and check.\n\n{}",
        check.name,
        short(sha),
        slot.base,
        slot.repo,
        slot.label(),
        step.text(),
    );
    send(s, slot, &notice, &prose).await
}

/// Tell `slot`'s holder that its pull request merged (as `merge_sha` when GitHub said): `pr-merged` with the task's
/// links still to land, or `all-merged` when none is left. Read after the slot's settle recorded its link as merged.
async fn tell_merged(s: &Swarm, slot: &Slot, merge_sha: Option<&str>) -> Result<bool, Error> {
    let Some(pr) = slot.pr else {
        return Ok(false);
    };
    let (left, merged) = {
        let db = s.db();
        (
            left_links(&db, &slot.workspace, &slot.slug)?,
            merged_links(&db, &slot.workspace, &slot.slug)?,
        )
    };
    let merge_sha = merge_sha.map(str::to_owned);
    let at = merge_sha
        .as_deref()
        .map_or_else(String::new, |sha| format!(" as {}", short(sha)));
    let (notice, prose) = if left.is_empty() {
        let prs: Vec<MergedLink> = merged
            .into_iter()
            .map(|(repo, pr)| MergedLink { repo, pr })
            .collect();
        let list = prs
            .iter()
            .map(|m| format!("{}#{}", m.repo, m.pr))
            .collect::<Vec<_>>()
            .join(", ");
        let prose = format!(
            "`{}#{pr}` (slot {}) merged{at}: every pull request of this task has merged ({list}). Take the step the \
             task asks next, if any (a release, a deploy check); else close the task (`subject_close` with a note).",
            slot.repo,
            slot.label(),
        );
        let event = LinkEvent::AllMerged {
            slot: slot.slot_no,
            merge_sha,
            prs,
        };
        (TaskLinkNotice::new(&slot.slug, event), prose)
    } else {
        let left: Vec<LeftLink> = left
            .into_iter()
            .map(|Left { repo, branch, pr }| LeftLink { repo, branch, pr })
            .collect();
        let prose = format!(
            "`{}#{pr}` (slot {}) merged{at}. Still to land: {}. Go on with them; close the task once the last one \
             merged.",
            slot.repo,
            slot.label(),
            left_text(&left),
        );
        let event = LinkEvent::PrMerged {
            slot: slot.slot_no,
            repo: slot.repo.to_lowercase(),
            pr,
            merge_sha,
            left,
        };
        (TaskLinkNotice::new(&slot.slug, event), prose)
    };
    send(s, slot, &notice, &prose).await
}

/// Tell `slot`'s holder that its pull request was closed unmerged on GitHub and the slot cancelled.
async fn tell_closed(s: &Swarm, slot: &Slot) -> Result<bool, Error> {
    let Some(pr) = slot.pr else {
        return Ok(false);
    };
    let notice = TaskLinkNotice::new(
        &slot.slug,
        LinkEvent::PrClosed {
            slot: slot.slot_no,
            repo: slot.repo.to_lowercase(),
            pr,
        },
    );
    let prose = format!(
        "`{}#{pr}` (slot {}) was closed unmerged: the slot is cancelled. If its work must still land, open a new pull \
         request and order a slot for it (`merge_order`); else say why in a task note.",
        slot.repo,
        slot.label(),
    );
    send(s, slot, &notice, &prose).await
}

/// The event that says a slot's holder was told its pull request merged or closed, or that no live session held it.
pub const SETTLED_TOLD: &str = "link-settled-told";

/// How long after a slot settled its holder's notice is still sent: a notice that failed is sent again each round
/// until then.
const SETTLED_RETRY_SECONDS: f64 = 3600.0;

/// Tell the holder of each slot of workspace `key` that settled within [`SETTLED_RETRY_SECONDS`] (merged, by its own
/// merge, outside a call or in a merge train, or closed unmerged on GitHub) and whose holder was not told yet: a notice
/// that failed is sent again next round, and a slot a train carried is told like any other.
pub async fn tell_settled(s: &Swarm, key: &str, now: f64) -> Result<(), Error> {
    let settled: Vec<(i64, String)> = {
        let db = s.db();
        let mut stmt = db.conn().prepare(&format!(
            // One row per slot, its earliest settle: with MIN as the one aggregate, SQLite takes `kind` from that row.
            "SELECT e.slot_no, e.kind, MIN(e.id) FROM merge_event e
              WHERE e.workspace=?1 AND e.ts>=?2
                AND e.kind IN {SETTLED_KINDS_SQL}
                AND NOT EXISTS (SELECT 1 FROM merge_event t WHERE t.workspace=e.workspace AND t.slot_no=e.slot_no
                                  AND t.kind='{SETTLED_TOLD}')
              GROUP BY e.slot_no ORDER BY MIN(e.id)"
        ))?;
        stmt.query_map(rusqlite::params![key, now - SETTLED_RETRY_SECONDS], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (slot_no, kind) in settled {
        let (slot, merge_sha) = {
            let db = s.db();
            (
                super::slots::slot_of_no(&db, key, slot_no)?,
                crate::store::task_links::merge_sha_of_slot(&db, key, slot_no)?,
            )
        };
        let Some(t) = slot else { continue };
        let told = if kind == event_kind::CLOSED_OUTSIDE {
            tell_closed(s, &t).await
        } else {
            tell_merged(s, &t, merge_sha.as_deref()).await
        };
        match told {
            Ok(_) => super::slots::event(&s.db(), key, slot_no, now, SETTLED_TOLD, &kind)?,
            Err(e) => tracing::warn!(
                "overlordd: slots {key}: {}: task link {kind}: its holder not told, next round tries again: {}",
                t.label(),
                e.message()
            ),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

    use std::path::{Path, PathBuf};

    use super::*;

    fn contract_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contract/task-link/v2")
    }

    #[test]
    fn the_committed_schema_is_the_one_the_type_generates() {
        let path = contract_dir().join("notice.schema.json");
        let text = format!("{}\n", overlord_core::json::dumps(&schema()));
        if std::env::var("OVERLORD_TASK_LINK_SCHEMA_BLESS").as_deref() == Ok("1") {
            std::fs::write(&path, &text).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == text,
            "{} is not the schema TaskLinkNotice generates: run `just task-link-schema`",
            path.display()
        );
    }

    #[test]
    fn every_fixture_fits_the_schema_decodes_and_reads_back_the_same() {
        let validator = jsonschema::validator_for(&schema()).unwrap();
        let dir = contract_dir().join("fixtures");
        let mut events = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let value: Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let issues: Vec<String> = validator
                .iter_errors(&value)
                .map(|e| e.to_string())
                .collect();
            assert!(issues.is_empty(), "{}: {issues:?}", path.display());
            let notice: TaskLinkNotice = serde_json::from_value(value.clone())
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(
                serde_json::to_value(&notice).unwrap(),
                value,
                "{}",
                path.display()
            );
            events.push(value["event"].as_str().unwrap().to_owned());
        }
        events.sort();
        events.dedup();
        assert_eq!(
            events,
            ["all-merged", "check-red", "pr-closed", "pr-merged"],
            "a fixture for each event"
        );
    }

    #[test]
    fn the_schema_refuses_an_unknown_event_and_a_check_red_without_its_head() {
        let validator = jsonschema::validator_for(&schema()).unwrap();
        let base = serde_json::json!({"notice": "task-link", "version": 2, "task": "t"});
        let mut unknown = base.clone();
        unknown["event"] = "pr-reopened".into();
        assert!(!validator.is_valid(&unknown));
        let mut headless = base;
        headless["event"] = "check-red".into();
        for (k, v) in [
            ("slot", 1.into()),
            ("repo", "o/r".into()),
            ("pr", 7.into()),
            ("check", "c".into()),
            ("url", "".into()),
        ] {
            headless[k] = v;
        }
        assert!(!validator.is_valid(&headless));
    }

    #[test]
    fn each_event_names_its_pull_request_in_its_subject_and_ends_its_body_with_its_facts() {
        let closed = TaskLinkNotice::new(
            "t",
            LinkEvent::PrClosed {
                slot: 3,
                repo: "o/r".to_owned(),
                pr: 7,
            },
        );
        assert_eq!(closed.subject(), "task link: o/r#7 closed");
        let body = closed.body("prose");
        let json = body
            .strip_prefix("prose\n\n```json\n")
            .and_then(|b| b.strip_suffix("\n```"))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<TaskLinkNotice>(json).unwrap(),
            closed
        );
        let all = TaskLinkNotice::new(
            "t",
            LinkEvent::AllMerged {
                slot: 3,
                merge_sha: None,
                prs: Vec::new(),
            },
        );
        assert_eq!(all.subject(), "task link: every pull request merged");
    }

    #[test]
    fn a_link_left_without_a_pull_request_names_its_branch() {
        let left = [
            LeftLink {
                repo: "o/r".to_owned(),
                branch: "feat/a".to_owned(),
                pr: Some(3),
            },
            LeftLink {
                repo: "o/s".to_owned(),
                branch: "feat/b".to_owned(),
                pr: None,
            },
        ];
        assert_eq!(
            left_text(&left),
            "o/r#3, o/s (branch `feat/b`, no pull request yet)"
        );
    }
}
