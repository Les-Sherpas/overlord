//! A task's links as the panel shows them (docs/design/2026-12-12-task-prs, "Surfaces"): every pull request of the
//! task in any repository, pending ones included, each with the merge slot carrying it, the self-review on its head, and its checks as
//! the passes last read them (`store::task_link_checks`), the failed ones with their failed step. `merge.ignored-checks`
//! applies here: an ignored check is counted apart, never as passed, failed or running.

use std::collections::HashMap;

use overlord_core::Error;
use overlord_core::github::CheckState;
use overlord_db::Db;
use serde::Serialize;

use crate::merge::ci::{ECLUSE_CHECK, is_ignored};
use crate::merge::gh::ignored_checks;
use crate::merge::slots::{SelfReview, SlotState, self_review_on, slot_of_no};
use crate::store::task_link_checks::{
    LinkCheck, TrunkCiKind, checks_of, checks_of_tasks, trunk_of_tasks, usual_seconds,
};
use crate::store::task_links::{LinkRow, LinkState, links_of_tasks};

/// A failed check of a link's head.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct FailedCheck {
    pub name: String,
    /// Its page; empty when it has none.
    pub url: String,
    /// Its failed step, `main / rust/test`, once overlordd read it from GitHub Actions.
    #[schema(required = true)]
    pub step: Option<String>,
    /// That step's log around its cause.
    #[schema(required = true)]
    pub log: Option<String>,
}

/// What one gating check of a link's head says now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Passed,
    Failed,
    Running,
    /// Pending and not started yet.
    Queued,
}

/// One gating check of a link's head, for its CI progress.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct CheckRun {
    pub name: String,
    pub state: RunState,
    /// When it started, epoch seconds: GitHub's time, else when overlordd first read it running; null while queued.
    #[schema(required = true)]
    pub started: Option<f64>,
    /// When it finished, epoch seconds: GitHub's time, else when overlordd first read it finished; null while pending.
    #[schema(required = true)]
    pub finished: Option<f64>,
    /// How long it usually takes to pass in this repository, seconds: the median of its recent passed runs; null with
    /// fewer than three.
    #[schema(required = true)]
    pub usual: Option<f64>,
}

/// What a link's head's checks say, as last read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, utoipa::ToSchema)]
pub struct LinkChecks {
    /// The head they were read on; null while none was read.
    #[schema(required = true)]
    pub head: Option<String>,
    pub pass: usize,
    pub pending: usize,
    pub fail: Vec<FailedCheck>,
    /// Checks `merge.ignored-checks` names: neither gate nor count.
    pub ignored: usize,
    /// Every gating check, by name.
    pub runs: Vec<CheckRun>,
}

/// One link of a task.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct TaskLink {
    /// `task_links.link_id`, shown `L<n>`.
    pub link: i64,
    /// `owner/name`, lowercased.
    pub repo: String,
    pub base: String,
    /// Its head branch; empty when it was never read.
    pub branch: String,
    /// Null while the branch has no pull request (a pending link).
    #[schema(required = true)]
    pub pr: Option<i64>,
    #[schema(required = true)]
    pub url: Option<String>,
    /// `pending`, `open`, `merged`, `closed` or `refused`.
    pub state: String,
    /// The commit a merged link merged as, once read.
    #[schema(required = true)]
    pub merge_sha: Option<String>,
    /// The merge slot carrying it; null for a pull request with no slot.
    #[schema(required = true)]
    pub slot: Option<i64>,
    #[schema(required = true)]
    pub slot_state: Option<SlotState>,
    /// The self-review its slot's holder recorded on the slot's current head; null with no slot or none on that head.
    #[schema(required = true)]
    pub self_review: Option<SelfReview>,
    pub checks: LinkChecks,
    /// Its trunk CI once it reached the trunk: the push pipeline of its merge commit (`main`), écluse's build of its
    /// merge-queue candidate (`queue`); `main` first.
    pub trunk: Vec<TrunkCi>,
}

/// One trunk CI of a link: the commit it runs on and its checks, read like the head's.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct TrunkCi {
    pub kind: TrunkCiKind,
    /// The merge commit (`main`) or the merge-queue candidate (`queue`).
    pub sha: String,
    /// Present only on a Main sample whose exact link, slot and provider repository were verified.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_key: Option<String>,
    pub checks: LinkChecks,
}

/// The checks of link `link_id`, by what they say; `ignored` the patterns `merge.ignored-checks` names. No usual
/// durations: only a surface that draws progress reads them.
pub fn link_checks(
    db: &Db,
    key: &str,
    link_id: i64,
    ignored: &[String],
) -> Result<LinkChecks, Error> {
    Ok(checks_view(checks_of(db, key, link_id)?, ignored, |_| None))
}

fn run_of(c: &LinkCheck, usual: Option<f64>) -> CheckRun {
    let (state, started, finished) = match c.state {
        CheckState::Pending if c.queued => (RunState::Queued, None, None),
        CheckState::Pending => (RunState::Running, Some(c.started.unwrap_or(c.since)), None),
        done => (
            if done == CheckState::Pass {
                RunState::Passed
            } else {
                RunState::Failed
            },
            c.started,
            Some(c.finished.unwrap_or(c.since)),
        ),
    };
    CheckRun {
        name: c.check.name.clone(),
        state,
        started,
        finished,
        usual,
    }
}

/// `stored`, a link's head and its checks as last read, by what they say; `usual` a check's usual duration by name.
/// écluse's own check ([`ECLUSE_CHECK`]) is left out while it is not red: it is the merge queue's verdict, which the
/// `queue` trunk CI shows job by job, not a job of the head's CI, and it runs as long as the queue holds the pull
/// request. A red one stays, as `merge::ci::gating_checks` keeps it: an ejection is a failure of the head.
fn checks_view(
    stored: Option<(String, Vec<LinkCheck>)>,
    ignored: &[String],
    usual: impl Fn(&str) -> Option<f64>,
) -> LinkChecks {
    let Some((head, checks)) = stored else {
        return LinkChecks::default();
    };
    let mut out = LinkChecks {
        head: Some(head),
        ..LinkChecks::default()
    };
    for c in checks {
        if c.check.name == ECLUSE_CHECK && c.state != CheckState::Fail {
            continue;
        }
        if is_ignored(ignored, &c.check.name) {
            out.ignored += 1;
            continue;
        }
        out.runs.push(run_of(&c, usual(&c.check.name)));
        match c.state {
            CheckState::Pass => out.pass += 1,
            CheckState::Pending => out.pending += 1,
            CheckState::Fail => out.fail.push(FailedCheck {
                name: c.check.name,
                url: c.check.url,
                step: c.step,
                log: c.log,
            }),
        }
    }
    out
}

fn view_of(
    db: &Db,
    key: &str,
    row: LinkRow,
    checks: LinkChecks,
    trunk: Vec<TrunkCi>,
) -> Result<TaskLink, Error> {
    let slot = match row.slot_no {
        Some(n) => slot_of_no(db, key, n)?,
        None => None,
    };
    let self_review = match &slot {
        Some(s) => self_review_on(db, key, s)?,
        None => None,
    };
    Ok(TaskLink {
        link: row.link_id,
        url: row
            .pr
            .map(|n| format!("https://github.com/{}/pull/{n}", row.repo)),
        checks,
        trunk,
        slot: row.slot_no,
        slot_state: slot.map(|s| s.state),
        self_review,
        repo: row.repo,
        base: row.base,
        branch: row.branch,
        pr: row.pr,
        state: row.state.as_str().to_owned(),
        merge_sha: row.merge_sha,
    })
}

/// One task's links, oldest first, and whether every one landed: at least one merged and none still to land.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskLinks {
    pub links: Vec<TaskLink>,
    pub all_merged: bool,
}

/// The links of the tasks `slugs` of workspace `key`, by slug; a task with no link is absent. Links and checks are read
/// once, whatever the number of tasks.
pub fn task_links(
    db: &Db,
    key: &str,
    slugs: &[String],
) -> Result<HashMap<String, TaskLinks>, Error> {
    let ignored = ignored_checks(db, key)?;
    let mut checks = checks_of_tasks(db, key, slugs)?;
    let mut trunk = trunk_of_tasks(db, key, slugs)?;
    let usual = usual_seconds(db, key)?;
    let mut by_task: HashMap<String, (TaskLinks, bool)> = HashMap::new();
    for row in links_of_tasks(db, key, slugs)? {
        let (task, any_left) = by_task.entry(row.slug.clone()).or_default();
        *any_left |= row.left();
        task.all_merged |= row.state == LinkState::Merged;
        let of_repo = usual.get(&row.repo);
        let usual_of = |name: &str| of_repo.and_then(|checks| checks.get(name)).copied();
        let view = checks_view(checks.remove(&row.link_id), &ignored, usual_of);
        let trunk_view = trunk
            .remove(&row.link_id)
            .unwrap_or_default()
            .into_iter()
            .map(|t| TrunkCi {
                kind: t.kind,
                checks: checks_view(Some((t.sha.clone(), t.checks)), &ignored, usual_of),
                sha: t.sha,
                sample_key: t.sample_key,
            })
            .collect();
        task.links.push(view_of(db, key, row, view, trunk_view)?);
    }
    Ok(by_task
        .into_iter()
        .map(|(slug, (mut task, any_left))| {
            task.all_merged &= !any_left;
            (slug, task)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use overlord_core::github::{CheckRead, CiCheck};

    use super::*;
    use crate::store::task_link_checks::{record, record_step};

    fn read(name: &str, state: CheckState) -> CheckRead {
        CheckRead {
            check: CiCheck {
                name: name.to_owned(),
                url: format!("https://ci/{name}"),
            },
            state,
            queued: false,
            started: None,
            finished: None,
        }
    }

    #[test]
    fn a_link_counts_its_checks_names_the_failed_ones_with_their_step_and_sets_the_ignored_apart() {
        let db = overlord_db::testdb();
        record(
            &db,
            "w",
            1,
            "h1",
            &[
                read("linux-rust", CheckState::Fail),
                read("linux-web", CheckState::Pass),
                read("lint", CheckState::Pending),
                read("macos-app", CheckState::Fail),
            ],
            10.0,
        )
        .unwrap();
        record_step(&db, "w", 1, "h1", "linux-rust", "linux-rust/test", "boom").unwrap();
        let checks = link_checks(&db, "w", 1, &["macos-*".to_owned()]).unwrap();
        assert_eq!(
            (
                checks.head.as_deref(),
                checks.pass,
                checks.pending,
                checks.ignored
            ),
            (Some("h1"), 1, 1, 1)
        );
        assert_eq!(
            checks.fail,
            [FailedCheck {
                name: "linux-rust".to_owned(),
                url: "https://ci/linux-rust".to_owned(),
                step: Some("linux-rust/test".to_owned()),
                log: Some("boom".to_owned()),
            }]
        );
        assert_eq!(
            link_checks(&db, "w", 2, &[]).unwrap(),
            LinkChecks::default()
        );
    }

    #[test]
    fn a_link_lists_each_gating_check_as_a_run_queued_apart_with_its_times_and_its_usual_duration()
    {
        let db = overlord_db::testdb();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);
                 INSERT INTO task_links (workspace, link_id, slug, repo, base, branch, pr, state, how, seen_ts)
                   VALUES ('w', 1, 't', 'o/r', 'main', 'feat/t', 3, 'open', 'branch', 0);
                 INSERT INTO check_durations (workspace, repo, name, head, seconds, finished)
                   VALUES ('w', 'o/r', 'rust', 'a', 200, 1), ('w', 'o/r', 'rust', 'b', 300, 2),
                          ('w', 'o/r', 'rust', 'c', 400, 3), ('w', 'o/q', 'web', 'a', 9, 1),
                          ('w', 'o/q', 'web', 'b', 9, 2), ('w', 'o/q', 'web', 'c', 9, 3);",
            )
            .unwrap();
        let running = CheckRead {
            started: Some(40.0),
            ..read("rust", CheckState::Pending)
        };
        let queued = CheckRead {
            queued: true,
            ..read("web", CheckState::Pending)
        };
        record(
            &db,
            "w",
            1,
            "h1",
            &[running, queued, read("lint", CheckState::Fail)],
            50.0,
        )
        .unwrap();
        let tasks = task_links(&db, "w", &slugs(&["t"])).unwrap();
        let runs: Vec<&CheckRun> = tasks["t"].links[0].checks.runs.iter().collect();
        let run = |name: &str, state, started, finished, usual| CheckRun {
            name: name.to_owned(),
            state,
            started,
            finished,
            usual,
        };
        assert_eq!(
            runs,
            [
                &run("lint", RunState::Failed, None, Some(50.0), None),
                &run("rust", RunState::Running, Some(40.0), None, Some(300.0)),
                &run("web", RunState::Queued, None, None, None),
            ],
            "a run falls back on when overlordd read it; another repository's usual time is not this one's"
        );
    }

    #[test]
    fn the_branch_and_queue_lines_count_the_same_jobs_without_ecluse_and_share_their_usual_times() {
        let db = overlord_db::testdb();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);
                 INSERT INTO task_links (workspace, link_id, slug, repo, base, branch, pr, state, how, seen_ts)
                   VALUES ('w', 1, 't', 'o/r', 'main', 'feat/t', 3, 'open', 'branch', 0);",
            )
            .unwrap();
        let passed = |name: &str, started: f64, finished: f64| CheckRead {
            started: Some(started),
            finished: Some(finished),
            ..read(name, CheckState::Pass)
        };
        let running = |name: &str| CheckRead {
            started: Some(1000.0),
            ..read(name, CheckState::Pending)
        };
        record(
            &db,
            "w",
            1,
            "h1",
            &[
                passed("rust-gates / lint", 900.0, 960.0),
                running("rust-gates / test 1"),
                running(ECLUSE_CHECK),
            ],
            1000.0,
        )
        .unwrap();
        let ejected = |db: &Db| {
            record(
                db,
                "w",
                1,
                "h1",
                &[
                    passed("rust-gates / lint", 900.0, 960.0),
                    running("rust-gates / test 1"),
                    read(ECLUSE_CHECK, CheckState::Fail),
                ],
                1001.0,
            )
            .unwrap();
            link_checks(db, "w", 1, &[]).unwrap().fail.len()
        };
        for (sha, seconds) in [("c1", 500.0), ("c2", 600.0), ("c3", 700.0)] {
            crate::store::task_link_checks::record_trunk(
                &db,
                "w",
                1,
                TrunkCiKind::Queue,
                sha,
                &[passed("rust-gates / test 1", 0.0, seconds)],
                seconds,
            )
            .unwrap();
        }
        crate::store::task_link_checks::record_trunk(
            &db,
            "w",
            1,
            TrunkCiKind::Queue,
            "c4",
            &[
                passed("rust-gates / lint", 900.0, 960.0),
                running("rust-gates / test 1"),
            ],
            1000.0,
        )
        .unwrap();
        let tasks = task_links(&db, "w", &slugs(&["t"])).unwrap();
        let link = &tasks["t"].links[0];
        let jobs = |checks: &LinkChecks| -> Vec<(String, RunState, Option<f64>)> {
            checks
                .runs
                .iter()
                .map(|r| (r.name.clone(), r.state, r.usual))
                .collect()
        };
        let expected = vec![
            ("rust-gates / lint".to_owned(), RunState::Passed, None),
            (
                "rust-gates / test 1".to_owned(),
                RunState::Running,
                Some(600.0),
            ),
        ];
        assert_eq!(
            (link.checks.pass, link.checks.pending, jobs(&link.checks)),
            (1, 1, expected.clone()),
            "the branch line counts the head's jobs, not écluse's own check"
        );
        let queue = &link.trunk[0];
        assert_eq!((queue.kind, queue.sha.as_str()), (TrunkCiKind::Queue, "c4"));
        assert_eq!(
            (queue.checks.pass, queue.checks.pending, jobs(&queue.checks)),
            (1, 1, expected),
            "the queue line counts the same jobs, with the usual time its earlier builds of that job set"
        );
        assert_eq!(
            ejected(&db),
            1,
            "a red écluse check is an ejection: it stays a failure of the head"
        );
    }

    #[test]
    fn a_task_is_all_merged_once_a_link_merged_and_none_is_left() {
        let db = overlord_db::testdb();
        db.conn()
            .execute_batch(
               "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts)
                   VALUES ('w', 't', '', 0), ('w', 'u', '', 0), ('w', 'v', '', 0);
                 INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, seen_ts)
                   VALUES ('w', 't', 'o/r', 'main', 'feat/t', 3, 'merged', 'branch', 0),
                          ('w', 't', 'o/q', 'main', 'feat/t', 8, 'refused', 'branch', 0),
                          ('w', 't', 'o/s', 'main', 'feat/t', NULL, 'pending', 'merge-slot', 0),
                          ('w', 'u', 'o/r', 'main', 'feat/u', 4, 'open', 'branch', 0),
                          ('w', 'v', 'o/r', 'main', 'feat/v', 5, 'refused', 'branch', 0);",
            )
            .unwrap();
        let all = slugs(&["t", "u", "v", "none"]);
        let tasks = task_links(&db, "w", &all).unwrap();
        let t = &tasks["t"];
        assert_eq!(t.links.len(), 3);
        assert_eq!(
            t.links[0].url.as_deref(),
            Some("https://github.com/o/r/pull/3")
        );
        assert_eq!(
            (t.links[2].pr, t.links[2].state.as_str()),
            (None, "pending")
        );
        assert!(!t.all_merged, "a pending link is still to land");
        assert!(!tasks["u"].all_merged, "an open link is still to land");
        assert!(!tasks["v"].all_merged, "nothing merged");
        db.conn()
            .execute("DELETE FROM task_links WHERE state='pending'", [])
            .unwrap();
        assert!(
            task_links(&db, "w", &all).unwrap()["t"].all_merged,
            "a refused link is not left to land"
        );
        assert!(
            !task_links(&db, "w", &all).unwrap().contains_key("none"),
            "no link: no entry"
        );
    }

    #[test]
    fn a_read_of_listed_tasks_gives_each_its_own_links_in_order_with_their_own_checks_and_skips_the_rest()
     {
        let db = overlord_db::testdb();
        db.conn()
            .execute_batch(
               "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0), ('x', 0, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts)
                   VALUES ('w', 't', '', 0), ('w', 'u', '', 0), ('w', 'z', '', 0), ('x', 't', '', 0);
                 INSERT INTO task_links (workspace, link_id, slug, repo, base, branch, pr, state, how, seen_ts)
                   VALUES ('w', 1, 't', 'o/r', 'main', 'feat/t', 3, 'open', 'branch', 0),
                          ('w', 2, 'u', 'o/r', 'main', 'feat/u', 4, 'open', 'branch', 0),
                          ('w', 3, 't', 'o/s', 'main', 'feat/t', 9, 'open', 'branch', 0),
                          ('w', 5, 'z', 'o/r', 'main', 'feat/z', 6, 'open', 'branch', 0),
                          ('x', 4, 't', 'o/r', 'main', 'feat/t', 7, 'open', 'branch', 0);",
            )
            .unwrap();
        record(
            &db,
            "w",
            2,
            "hu",
            &[read("linux-rust", CheckState::Fail)],
            1.0,
        )
        .unwrap();
        record(
            &db,
            "w",
            3,
            "ht",
            &[read("linux-web", CheckState::Pass)],
            1.0,
        )
        .unwrap();
        record(&db, "w", 5, "hz", &[read("lint", CheckState::Fail)], 1.0).unwrap();
        let tasks = task_links(&db, "w", &slugs(&["t", "u"])).unwrap();
        assert_eq!(
            tasks.len(),
            2,
            "task z is not listed and workspace x's task is not read"
        );
        assert!(
            !checks_of_tasks(&db, "w", &slugs(&["t", "u"]))
                .unwrap()
                .contains_key(&5),
            "an unlisted task's checks are not read"
        );
        let t: Vec<(i64, Option<&str>, usize)> = tasks["t"]
            .links
            .iter()
            .map(|l| (l.link, l.checks.head.as_deref(), l.checks.pass))
            .collect();
        assert_eq!(t, [(1, None, 0), (3, Some("ht"), 1)]);
        let u = &tasks["u"].links;
        assert_eq!(
            (u.len(), u[0].checks.head.as_deref(), u[0].checks.fail.len()),
            (1, Some("hu"), 1)
        );
    }

    #[test]
    fn a_link_an_attach_wrote_without_a_base_reads_its_slots() {
        let db = overlord_db::testdb();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO sessions (profile, workspace, name, main, created_ts) VALUES ('lead', 'w', 'Lead', 1, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);
                 INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts,
                                         updated_ts)
                   VALUES ('w', 4, 'o/r', 'release', 3, 't', 'Ann', 'h', 'ready', 0, 0);
                 INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
                   VALUES ('w', 't', 'o/r', '', 'feat/t', 3, 'open', 'merge-slot', 4, 0);",
            )
            .unwrap();
        assert_eq!(
            task_links(&db, "w", &slugs(&["t"])).unwrap()["t"].links[0].base,
            "release"
        );
    }

    fn slugs(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }
}
