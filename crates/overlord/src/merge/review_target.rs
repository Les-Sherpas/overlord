//! GitHub is authoritative for the PR head and its merge base. Cache only the immutable comparison of two commit IDs.

use std::sync::{Arc, Mutex};

use overlord_core::github::PrState;
use overlord_core::{Error, Exec};
use overlord_db::Db;

use super::attach::repo_auth;
use super::gh::{call_with, gh_failed};
use super::gh_rest;
use super::slots::{
    ReviewObservation, Slot, invalidate_review_base, observe_review_base, prepare_review_base,
};
use crate::github_app::daemon::GhAuth;
use crate::locks::lock;
use crate::sha::{is_sha40, short};

/// The two ends of the PR as read from GitHub together, before comparing their commits.
#[derive(Clone, Copy, Debug)]
pub(super) struct PrTarget<'a> {
    pub base: &'a str,
    pub base_tip: &'a str,
    pub head: &'a str,
    pub observation: ReviewObservation,
}

/// Re-read an open slot's pull request before a review starts, its result is recorded, or it is handed to land.
pub(crate) async fn current(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &crate::github_app::daemon::DaemonGithub,
    slot: &Slot,
    now: f64,
) -> Result<String, Error> {
    let pr = slot.pr.ok_or_else(|| {
        Error::refused(format!(
            "slot {} has no pull request attached",
            slot.label()
        ))
    })?;
    let auth = repo_auth(db, exec, github, &slot.workspace, &slot.repo).await?;
    let reader = Arc::clone(exec);
    let repo = slot.repo.clone();
    let observation = ReviewObservation::begin(&lock(db), slot)?
        .ok_or_else(|| Error::refused("the slot changed before reading its review target"))?;
    let (found, auth) = tokio::task::spawn_blocking(move || {
        let found = gh_rest::pull(
            reader.as_ref(),
            &auth,
            &repo,
            pr,
            crate::github_quota::wall_now(),
        )?;
        Ok::<_, Error>((found, auth))
    })
    .await
    .map_err(Error::internal)??;
    let Some(found) = found.filter(|found| found.pr_state() == PrState::Open) else {
        invalidate_review_base(&lock(db), slot, observation, now)?;
        return Err(Error::refused(format!("{}#{pr} is not open", slot.repo)));
    };
    observe(
        db,
        exec,
        &auth,
        slot,
        PrTarget {
            base: &found.base.name,
            base_tip: &found.base.sha,
            head: &found.head.sha,
            observation,
        },
        now,
    )
    .await
}

pub(super) async fn observe(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    auth: &GhAuth,
    slot: &Slot,
    target: PrTarget<'_>,
    now: f64,
) -> Result<String, Error> {
    if target.head != slot.head_sha {
        invalidate_review_base(&lock(db), slot, target.observation, now)?;
        return Err(Error::refused(format!(
            "slot {} is on {}, not {}: refresh to the current PR head before reviewing it",
            slot.label(),
            short(&slot.head_sha),
            short(target.head)
        )));
    }
    if target.base != slot.base {
        invalidate_review_base(&lock(db), slot, target.observation, now)?;
        return Err(Error::refused(format!(
            "slot {} targets {}, but GitHub now shows {}: reattach the PR to update its base before reviewing",
            slot.label(),
            slot.base,
            target.base
        )));
    }
    if let Some(merge_base) =
        prepare_review_base(&lock(db), slot, target.observation, target.base_tip)?
    {
        return Ok(merge_base);
    }
    let reader = Arc::clone(exec);
    let auth = auth.clone();
    let repo = slot.repo.clone();
    let base_tip = target.base_tip.to_owned();
    let head = target.head.to_owned();
    let found = tokio::task::spawn_blocking(move || {
        merge_base(reader.as_ref(), &auth, &repo, &base_tip, &head)
    })
    .await
    .map_err(Error::internal)
    .and_then(|found| found);
    let db = lock(db);
    match found {
        Ok(merge_base) => {
            observe_review_base(
                &db,
                slot,
                target.observation,
                target.base_tip,
                &merge_base,
                now,
            )?;
            Ok(merge_base)
        }
        Err(error) => {
            invalidate_review_base(&db, slot, target.observation, now)?;
            Err(error)
        }
    }
}

fn merge_base(
    exec: &dyn Exec,
    auth: &GhAuth,
    repo: &str,
    base_tip: &str,
    head: &str,
) -> Result<String, Error> {
    if !is_sha40(base_tip) || !is_sha40(head) {
        return Err(Error::refused(format!(
            "{repo}: GitHub did not return full commit IDs for the review target"
        )));
    }
    // Both ends are immutable. If the head is the tip too, no network comparison is needed.
    if base_tip == head {
        return Ok(head.to_owned());
    }
    let path = format!("repos/{repo}/compare/{base_tip}...{head}?per_page=1");
    let response = exec.run(&call_with(
        &["gh", "api", &path, "--jq", ".merge_base_commit.sha"],
        auth.env(),
    ));
    if response.code != 0 {
        return Err(gh_failed(&format!("gh api {path}"), &response.err));
    }
    let sha = response.out.trim();
    if !is_sha40(sha) || sha.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err(Error::internal(format!(
            "{repo}: GitHub did not return a full merge-base SHA"
        )));
    }
    Ok(sha.to_owned())
}
