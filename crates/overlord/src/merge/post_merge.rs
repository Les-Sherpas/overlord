//! Push and tag CI after a merge (docs/design/2026-12-12-task-prs, "Push and tag CI on every linked repo"): each slots
//! round, every repository and base a merge slot merged a link into within [`WINDOW_SECONDS`] has its history read once
//! (the check runs a workspace with `ci-main.repo` watches). A run red on a link's merge commit, and a release job red
//! on a commit holding it (that commit or a newer one), is told to the link's
//! holder as `check-red` with `on: push|tag` ([`super::link_notice::tell_post_merge_red`]). When its task is closed or
//! no live session holds its slot, the orchestrator is told instead ([`super::ci_red::CiRed`], `on: push|tag`) and
//! escalates to the main session, unless the link merged into `ci-main.repo`'s main ([`ci_main_watches`]), which
//! `ci_main` already watches.
//!
//! Each told (commit, run, check) is logged on the link's slot as [`TOLD`], `<sha> <push|tag> <check>`: once per
//! recipient, a notice that failed tried again next round.

use std::collections::BTreeMap;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::CiCheck;
use overlord_db::Db;

use super::attach::repo_auth;
use super::ci_red::{CiRed, FailedStep, RedOn, failed_step_for_job};
use super::link_notice::{PostMergeOn, tell_post_merge_red};
use super::slots::{event, event_logged, slot_of_no, tell_orchestrator_on};
use crate::ci_main::actions::exact_job;
use crate::ci_main::github::{Check, Commit, HistoryRead, main_history_with_repo_id};
use crate::ci_main::pass::{BRANCH, REPO_SETTING};
use crate::sha::short;
use crate::store::stored::stored_text;
use crate::store::task_link_checks::{
    main_repo_mismatch, record_main_observation, record_main_step,
};
use crate::store::task_links::{MergedLink, merged_since};
use crate::swarm::Swarm;

/// The merge event that says a red post-merge pipeline was told for a link: `<sha> <push|tag> <check>`.
pub const TOLD: &str = "post-merge-red-told";

/// How long after its merge a link's base is watched.
pub const WINDOW_SECONDS: f64 = 86_400.0;

/// One red pipeline check a link answers for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Red<'a> {
    pub sha: &'a str,
    pub on: PostMergeOn,
    pub check: &'a Check,
}

/// The red checks of `history` (newest first) that `merge_sha` answers for: the push pipeline of its own commit, and
/// the tag pipelines of that commit and every newer one. None when `merge_sha` is older than what was read.
pub fn reds_of<'a>(history: &'a [Commit], merge_sha: &str) -> Vec<Red<'a>> {
    let Some(at) = history.iter().position(|c| c.sha == merge_sha) else {
        return Vec::new();
    };
    let mut reds: Vec<Red<'a>> = history
        .get(at)
        .into_iter()
        .flat_map(|c| {
            c.checks
                .iter()
                .filter(|k| k.state.red())
                .map(move |k| (c, k))
        })
        .map(|(c, check)| Red {
            sha: &c.sha,
            on: PostMergeOn::Push,
            check,
        })
        .collect();
    for c in history.iter().take(at + 1) {
        reds.extend(c.failed_release_checks().map(|check| Red {
            sha: &c.sha,
            on: PostMergeOn::Tag,
            check,
        }));
    }
    reds
}

fn told_detail(red: &Red<'_>) -> String {
    let on = match red.on {
        PostMergeOn::Tag => "tag",
        PostMergeOn::Push => "push",
    };
    format!("{} {on} {}", red.sha, red.check.name)
}

/// Whether `ci_main` already watches `repo`'s `base`: `watched` (`ci-main.repo`, lowercased) and its [`BRANCH`]. A
/// link merged into any other base of that repository is told like any other. (The watch itself is on when
/// `ci-main.repo` is set: the same setting gates this one.)
pub fn ci_main_watches(watched: &str, repo: &str, base: &str) -> bool {
    !watched.is_empty() && repo == watched && base == BRANCH
}

/// Read each base merged into within the window once, and tell every red pipeline its links answer for.
pub async fn watch_post_merge(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    now: f64,
) -> Result<(), Error> {
    let (watched, links) = {
        let db = s.db();
        (
            stored_text(&db, key, REPO_SETTING, "")?
                .trim()
                .to_lowercase(),
            merged_since(&db, key, now - WINDOW_SECONDS)?,
        )
    };
    if watched.is_empty() {
        return Ok(());
    }
    let mut by_base: BTreeMap<(String, String), Vec<MergedLink>> = BTreeMap::new();
    for l in links.into_iter().filter(|l| !l.base.is_empty()) {
        by_base
            .entry((l.repo.clone(), l.base.clone()))
            .or_default()
            .push(l);
    }
    for ((repo, base), links) in by_base {
        let auth = match repo_auth(&s.db, exec, &s.github, key, &repo).await {
            Ok(auth) => auth,
            Err(e) => {
                tracing::info!(
                    "overlordd: post-merge CI {key}: {repo}#{base}: {}",
                    e.message()
                );
                continue;
            }
        };
        let env = auth.env();
        let HistoryRead { repo_id, commits } =
            match main_history_with_repo_id(exec.as_ref(), env, &repo, &base).await {
                Ok(read) => read,
                Err(e) => {
                    tracing::info!(
                        "overlordd: post-merge CI {key}: {repo}#{base}: {}",
                        e.message()
                    );
                    continue;
                }
            };
        let history: &[Commit] = match &commits {
            Ok(history) => history,
            Err(e) => {
                tracing::info!(
                    "overlordd: post-merge CI {key}: {repo}#{base}: {}",
                    e.message()
                );
                &[]
            }
        };
        for link in &links {
            if let Err(e) = record_main_ci(&s.db(), key, link, repo_id, history, now) {
                tracing::warn!(
                    "overlordd: post-merge CI {key}: {}#{}: main CI: {}",
                    link.repo,
                    link.pr,
                    e.message()
                );
            }
            for red in reds_of(history, &link.merge_sha) {
                let told = tell_red(
                    s,
                    exec,
                    key,
                    link,
                    repo_id,
                    &red,
                    ci_main_watches(&watched, &repo, &base),
                    env,
                    now,
                )
                .await;
                if let Err(e) = told {
                    tracing::warn!(
                        "overlordd: post-merge CI {key}: {repo}#{}: {}: {}",
                        link.pr,
                        red.check.name,
                        e.message()
                    );
                }
            }
        }
    }
    Ok(())
}

/// Record Main checks on the merge commit, or revoke its proof when the poll identified another repository.
fn record_main_ci(
    db: &Db,
    key: &str,
    link: &MergedLink,
    repo_id: Option<i64>,
    history: &[Commit],
    now: f64,
) -> Result<(), Error> {
    if main_repo_mismatch(link, repo_id) {
        return record_main_observation(db, key, link, repo_id, &[], now);
    }
    let Some(commit) = history.iter().find(|c| c.sha == link.merge_sha) else {
        return Ok(());
    };
    let reads: Vec<_> = commit.checks.iter().map(Check::read).collect();
    record_main_observation(db, key, link, repo_id, &reads, now)
}

/// Tell `red` to `link`'s holder, else to the orchestrator (not for the base `ci_main` watches); logged once told, so it
/// is said once.
#[allow(
    clippy::too_many_arguments,
    reason = "the link, the red check, and what the notice is read and sent with"
)]
async fn tell_red(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    key: &str,
    link: &MergedLink,
    repo_id: Option<i64>,
    red: &Red<'_>,
    watched_by_ci_main: bool,
    env: &[(String, String)],
    now: f64,
) -> Result<(), Error> {
    let detail = told_detail(red);
    if event_logged(&s.db(), key, link.slot_no, TOLD, &detail)? {
        return Ok(());
    }
    let Some(slot) = slot_of_no(&s.db(), key, link.slot_no)? else {
        return Ok(());
    };
    let check = CiCheck {
        name: red.check.name.clone(),
        url: red.check.url.clone(),
    };
    // A run-only link can still aid the original notice, but its latest jobs cannot attest a stored step.
    let job = match red.on {
        PostMergeOn::Push => exact_job(&link.repo, &check.url, &link.merge_sha),
        PostMergeOn::Tag => None,
    };
    let step = failed_step_for_job(exec.as_ref(), env, &link.repo, &check, job).await;
    if job.is_some()
        && let FailedStep::Read { step: failed, .. } = &step
        && let Err(e) = record_main_step(&s.db(), key, link, repo_id, &check, failed)
    {
        tracing::warn!(
            "overlordd: post-merge CI {key}: {}#{}: {}: step: {}",
            link.repo,
            link.pr,
            check.name,
            e.message()
        );
    }
    let holder_told = link.task_open
        && tell_post_merge_red(s, &slot, link.pr, red.sha, red.on, &check, &step).await?;
    if !holder_told && !watched_by_ci_main {
        let on = match red.on {
            PostMergeOn::Tag => RedOn::Tag,
            PostMergeOn::Push => RedOn::Push {
                branch: link.base.clone(),
            },
        };
        let notice = CiRed::new(on, &link.repo, red.sha, &check);
        let why = if link.task_open {
            "no live session holds its slot"
        } else {
            "its task is closed"
        };
        let prose = format!(
            "{} failed on {} of {}#{}, after `{}#{}` (task `{}`, slot {}) merged into it, and {why}: tell the main \
             session (`BLOCKED:`) with the link and the error, so a task fixes it. This is said once for this commit \
             and check.\n\n{}",
            check.name,
            short(red.sha),
            link.repo,
            link.base,
            link.repo,
            link.pr,
            link.slug,
            slot.label(),
            step.text(),
        );
        tell_orchestrator_on(
            &s.db,
            s.notify.as_ref(),
            key,
            &notice.subject(),
            None,
            &notice.body(&prose),
        )
        .await?;
    }
    event(&s.db(), key, link.slot_no, now, TOLD, &detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ci_main::github::{CheckState, RunRef};

    fn check(name: &str, state: CheckState) -> Check {
        Check {
            name: name.to_owned(),
            state,
            run: RunRef {
                run_id: 9,
                attempt: 1,
            },
            url: format!("https://github.com/o/r/actions/runs/9#{name}"),
        }
    }

    fn commit(sha: &str, checks: Vec<Check>, release_checks: Vec<Check>) -> Commit {
        Commit {
            sha: sha.to_owned(),
            subject: String::new(),
            author: String::new(),
            committed_secs: None,
            checks,
            release_checks,
        }
    }

    #[test]
    #[allow(clippy::indexing_slicing, clippy::unwrap_used)]
    fn a_main_repo_mismatch_without_the_merge_commit_revokes_only_the_proof() {
        use crate::store::task_link_checks::trunk_of_tasks;

        let db = overlord_db::testdb();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);
                 INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, state, ordered_ts, updated_ts)
                 VALUES ('w', 1, 'o/r', 'main', 't', 'Ann', 1, 'merged', 0, 0);
                 INSERT INTO merge_event (workspace, slot_no, ts, kind) VALUES ('w', 1, 5, 'merged');
                 INSERT INTO task_links (workspace, link_id, slug, repo, repo_id, pr, state, how, slot_no, merge_sha, seen_ts)
                 VALUES ('w', 1, 't', 'o/r', 42, 1, 'merged', 'merge-slot', 1, 'landed', 5);",
            )
            .unwrap();
        let link = merged_since(&db, "w", 0.0).unwrap().pop().unwrap();
        let shown = || {
            trunk_of_tasks(&db, "w", &["t".to_owned()])
                .unwrap()
                .remove(&1)
                .unwrap()
        };
        let exact = [commit(
            "landed",
            vec![check("main / rust", CheckState::Pending)],
            vec![],
        )];
        let absent = [commit("another-commit", vec![], vec![])];

        record_main_ci(&db, "w", &link, Some(42), &exact, 10.0).unwrap();
        let before = shown();
        let initial_key = before[0].sample_key.as_deref().unwrap();

        for repo_id in [None, Some(42)] {
            record_main_ci(&db, "w", &link, repo_id, &absent, 20.0).unwrap();
            assert_eq!(shown(), before, "absence alone cannot revoke proof");
        }
        record_main_ci(&db, "w", &link, Some(43), &absent, 30.0).unwrap();
        let revoked = shown();
        assert_eq!(revoked[0].sample_key, None);
        assert_eq!(revoked[0].checks, before[0].checks);

        record_main_ci(&db, "w", &link, Some(42), &exact, 40.0).unwrap();
        let restored = shown();
        assert_ne!(restored[0].sample_key.as_deref().unwrap(), initial_key);
        assert_eq!(restored[0].checks[0].since, 40.0);
    }

    #[test]
    fn a_link_answers_for_its_own_run_and_the_release_jobs_of_its_commit_and_newer() {
        let history = [
            commit(
                "c3",
                vec![check("main / rust", CheckState::Failure)],
                vec![check("release / deb", CheckState::Failure)],
            ),
            commit(
                "c2",
                vec![
                    check("main / rust", CheckState::Error),
                    check("main / web", CheckState::Success),
                ],
                vec![],
            ),
            commit(
                "c1",
                vec![check("main / rust", CheckState::Failure)],
                vec![check("release / deb", CheckState::Failure)],
            ),
        ];
        let reds: Vec<(&str, PostMergeOn, &str)> = reds_of(&history, "c2")
            .iter()
            .map(|r| (r.sha, r.on, r.check.name.as_str()))
            .collect();
        assert_eq!(
            reds,
            [
                ("c2", PostMergeOn::Push, "main / rust"),
                ("c3", PostMergeOn::Tag, "release / deb"),
            ],
            "c3's run is c3's merge's, c1's release job holds no c2"
        );
        assert!(
            reds_of(&history, "c0").is_empty(),
            "older than what was read"
        );
    }

    #[test]
    fn a_merge_whose_push_run_a_newer_merge_cancelled_answers_for_nothing() {
        let history = [
            commit(
                "c2",
                vec![check("main / rust", CheckState::Pending)],
                vec![],
            ),
            commit(
                "c1",
                vec![
                    check("main / rust", CheckState::Pending),
                    check("main / web", CheckState::Success),
                ],
                vec![],
            ),
        ];
        assert_eq!(reds_of(&history, "c1"), Vec::<Red<'_>>::new());
    }

    #[test]
    fn ci_main_watches_only_its_repositorys_main() {
        assert!(ci_main_watches("o/app", "o/app", "main"));
        assert!(
            !ci_main_watches("o/app", "o/app", "release"),
            "another base of the watched repository is told by the post-merge watch"
        );
        assert!(!ci_main_watches("o/app", "o/lib", "main"));
        assert!(
            !ci_main_watches("", "", "main"),
            "no ci-main.repo: nothing watched"
        );
    }

    #[test]
    fn a_told_red_is_logged_as_its_commit_run_and_check() {
        let c = check("main / rust", CheckState::Failure);
        let red = |on| Red {
            sha: "abc",
            on,
            check: &c,
        };
        assert_eq!(told_detail(&red(PostMergeOn::Push)), "abc push main / rust");
        assert_eq!(told_detail(&red(PostMergeOn::Tag)), "abc tag main / rust");
    }
}
