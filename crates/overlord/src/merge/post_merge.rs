//! Push and tag CI after a merge (docs/design/2026-12-12-task-prs, "Push and tag CI on every linked repo"): each slots
//! round, every repository and base a merge slot merged a link into within [`WINDOW_SECONDS`] has its history read once
//! (`ci_main::github::main_history`, the Woodpecker statuses of `ci-main.woodpecker`). A push pipeline red on a link's
//! merge commit, and a tag pipeline red on a commit holding it (that commit or a newer one), is told to the link's
//! holder as `check-red` with `on: push|tag` ([`super::link_notice::tell_post_merge_red`]). When its task is closed or
//! no live session holds its slot, the orchestrator is told instead ([`super::ci_red::CiRed`], `on: push|tag`) and
//! escalates to the main session, unless the link merged into `ci-main.repo`'s main ([`ci_main_watches`]), which
//! `ci_main` already watches.
//!
//! Each told (commit, pipeline, check) is logged on the link's slot as [`TOLD`], `<sha> <push|tag> <check>`: once per
//! recipient, a notice that failed tried again next round.

use std::collections::BTreeMap;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::CiCheck;

use super::ci_red::{CiRed, RedOn, failed_step};
use super::gh::gh_env;
use super::link_notice::{PostMergeOn, tell_post_merge_red};
use super::policy::gh_account;
use super::slots::{event, event_logged, slot_of_no, tell_orchestrator_on};
use crate::ci_main::github::{Check, Commit, main_history};
use crate::ci_main::pass::{BRANCH, REPO_SETTING, woodpecker_server};
use crate::ci_main::woodpecker::WoodpeckerApi;
use crate::sha::short;
use crate::store::stored::stored_text;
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
        reds.extend(c.failed_tag_checks().map(|check| Red {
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
/// link merged into any other base of that repository is told like any other.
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
    let (server, links, watched) = {
        let db = s.db();
        (
            woodpecker_server(&db, key)?,
            merged_since(&db, key, now - WINDOW_SECONDS)?,
            stored_text(&db, key, REPO_SETTING, "")?
                .trim()
                .to_lowercase(),
        )
    };
    let Some(server) = server else {
        return Ok(());
    };
    let mut by_base: BTreeMap<(String, String), Vec<MergedLink>> = BTreeMap::new();
    for l in links.into_iter().filter(|l| !l.base.is_empty()) {
        by_base
            .entry((l.repo.clone(), l.base.clone()))
            .or_default()
            .push(l);
    }
    let woodpecker = WoodpeckerApi::open(&s.env, &server, now).unwrap_or_else(|e| {
        tracing::info!(
            "overlordd: post-merge CI {key}: Woodpecker token: {}",
            e.message()
        );
        None
    });
    for ((repo, base), links) in by_base {
        let env = {
            let account = gh_account(&s.db(), key, &repo)?;
            let reader = Arc::clone(exec);
            tokio::task::spawn_blocking(move || gh_env(reader.as_ref(), account.as_deref()))
                .await
                .map_err(Error::internal)?
        };
        let history = match env {
            Ok(env) => main_history(exec.as_ref(), &env, &repo, &base, &server).await,
            Err(e) => Err(e),
        };
        let history = match history {
            Ok(history) => history,
            Err(e) => {
                tracing::info!(
                    "overlordd: post-merge CI {key}: {repo}#{base}: {}",
                    e.message()
                );
                continue;
            }
        };
        for link in &links {
            for red in reds_of(&history, &link.merge_sha) {
                let told = tell_red(
                    s,
                    key,
                    link,
                    &red,
                    ci_main_watches(&watched, &repo, &base),
                    server.as_str(),
                    woodpecker.as_ref(),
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

/// Tell `red` to `link`'s holder, else to the orchestrator (not for the base `ci_main` watches); logged once told, so it
/// is said once.
#[allow(
    clippy::too_many_arguments,
    reason = "the link, the red check, and what the notice is read and sent with"
)]
async fn tell_red(
    s: &Swarm,
    key: &str,
    link: &MergedLink,
    red: &Red<'_>,
    watched_by_ci_main: bool,
    server: &str,
    woodpecker: Option<&WoodpeckerApi>,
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
    let step = failed_step(Some(server), woodpecker, &check).await;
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
    use crate::ci_main::github::{CheckState, PipelineRef};

    fn check(name: &str, state: CheckState) -> Check {
        Check {
            name: name.to_owned(),
            state,
            pipeline: PipelineRef {
                repo_id: 1,
                number: 9,
            },
            url: format!("https://ci/{name}"),
        }
    }

    fn commit(sha: &str, checks: Vec<Check>, tag_checks: Vec<Check>) -> Commit {
        Commit {
            sha: sha.to_owned(),
            subject: String::new(),
            author: String::new(),
            committed_secs: None,
            checks,
            tag_checks,
        }
    }

    #[test]
    fn a_link_answers_for_its_own_push_pipeline_and_the_tag_pipelines_of_its_commit_and_newer() {
        let history = [
            commit(
                "c3",
                vec![check("linux-rust", CheckState::Failure)],
                vec![check("release", CheckState::Failure)],
            ),
            commit(
                "c2",
                vec![
                    check("linux-rust", CheckState::Error),
                    check("linux-web", CheckState::Success),
                ],
                vec![],
            ),
            commit(
                "c1",
                vec![check("linux-rust", CheckState::Failure)],
                vec![check("release", CheckState::Failure)],
            ),
        ];
        let reds: Vec<(&str, PostMergeOn, &str)> = reds_of(&history, "c2")
            .iter()
            .map(|r| (r.sha, r.on, r.check.name.as_str()))
            .collect();
        assert_eq!(
            reds,
            [
                ("c2", PostMergeOn::Push, "linux-rust"),
                ("c3", PostMergeOn::Tag, "release"),
            ],
            "c3's push pipeline is c3's merge's, c1's tag holds no c2"
        );
        assert!(
            reds_of(&history, "c0").is_empty(),
            "older than what was read"
        );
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
    fn a_told_red_is_logged_as_its_commit_pipeline_and_check() {
        let c = check("linux-rust", CheckState::Failure);
        let red = |on| Red {
            sha: "abc",
            on,
            check: &c,
        };
        assert_eq!(told_detail(&red(PostMergeOn::Push)), "abc push linux-rust");
        assert_eq!(told_detail(&red(PostMergeOn::Tag)), "abc tag linux-rust");
    }
}
