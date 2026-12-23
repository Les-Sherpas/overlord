//! The ready gate: what a slot's pull request must show on its head before the slot may be ready, and again before
//! écluse gets it ([`super::ecluse::label`]). Every check on the head finished green (`merge.ignored-checks` and a
//! `ci_override`'s red checks left out), every check the base requires (`gh::required_checks`) reported on it, at
//! least one check ran at all, and GitHub says it merges: a head no CI built is never ready, however quiet its rollup.
//! écluse's own check run ([`ECLUSE_CHECK`]) is its verdict on the queue, not the pull request's CI: it counts only once
//! red (`ci::is_red_ecluse`), an ejection; neutral, queued or running it is no check at all.
//! The land re-checks the same on a called slot's head (`land::decide`).
//!
//! A head no check ran on passes only where nothing could have run: the repository runs no CI on its base
//! ([`no_ci_on_base`]: no CI configuration on it, no required check, no check on its last commits), shown on the slot as
//! "no CI on this repository"; or a `ci_override` naming why stands on that head. A repository with CI whose checks have
//! not started yet is refused.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use overlord_core::github::{Ci, CiCheck, RollupItem};
use overlord_core::{Error, Exec};
use overlord_db::Db;

use super::attach::repo_auth;
use super::ci::{ECLUSE_CHECK, admission_ci, ci_gating, described, missing_required, uncovered};
use super::gh::{LandView, base_ci_evidence, ignored_checks, read_land_view, required_checks};
use super::slots::{Slot, SlotState};
use crate::github_app::daemon::DaemonGithub;
use crate::sha::short;

/// How long a read whose `mergeable` GitHub is still computing waits before it reads once more.
pub const MERGEABLE_RETRY: Duration = Duration::from_secs(3);

/// What the gate reads of a pull request: its `mergeable` and checks, and the checks its base requires.
#[derive(Debug)]
pub struct ReadyFacts<'a> {
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN`.
    pub mergeable: &'a str,
    pub rollup: &'a [RollupItem],
    /// `merge.ignored-checks`, lowercased.
    pub ignored: &'a [String],
    pub required: &'a [String],
    /// The red checks a `ci_override` on this head covers.
    pub covered: &'a [String],
    /// The checks écluse admits the head on when it lands the repository (`ecluse::Lane::admission`): its checks are
    /// then judged as écluse admits them (`ci::admission_ci`), never on écluse's own check run. `None` for Overlord's
    /// own land and a slot marked ready, which read every check, écluse's once red.
    pub admission: Option<&'a [String]>,
    /// Whether a head no check ran on may pass.
    pub checkless: Checkless,
}

/// Whether a head no check ran on may pass the gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checkless {
    /// The repository runs CI: no check on the head is a CI that never started.
    Refused,
    /// The repository runs no CI on its base ([`no_ci_on_base`], [`ReadyRead::no_ci`]).
    NoCi,
    /// A `ci_override` on this head covers it (`ci::SlotCi::covers_no_checks_on`).
    Overridden,
}

impl Checkless {
    /// How a head no check ran on stands: `no_ci` its repository runs none, `overridden` an override on it covers it.
    pub fn of(no_ci: bool, overridden: bool) -> Self {
        if overridden {
            Checkless::Overridden
        } else if no_ci {
            Checkless::NoCi
        } else {
            Checkless::Refused
        }
    }
}

/// What the slot's events and the board say of a head that passed with no check because its repository runs none.
pub const NO_CI: &str = "no CI on this repository";

/// Why a head is not ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotReady {
    /// It conflicts with its base.
    Conflicting,
    /// These checks failed.
    Red(Vec<CiCheck>),
    /// These checks still run.
    Running(Vec<CiCheck>),
    /// These checks the base requires never reported on the head.
    MissingRequired(Vec<String>),
    /// No check at all reported on the head.
    NoChecks,
    /// GitHub still could not say whether it merges, after a retry.
    MergeableUnknown,
}

/// The checks of `rollup` that are the pull request's own CI: all but écluse's, red or not.
pub fn own_checks(rollup: &[RollupItem]) -> Vec<RollupItem> {
    rollup
        .iter()
        .filter(|c| c.label() != ECLUSE_CHECK)
        .cloned()
        .collect()
}

/// The gate's verdict on `f`: the first thing that keeps its head from ready, none when it is ready.
pub fn not_ready(f: &ReadyFacts<'_>) -> Option<NotReady> {
    let ci: Ci = match f.admission {
        Some(admission) => admission_ci(f.rollup, f.ignored, admission),
        None => ci_gating(f.rollup, f.ignored),
    };
    let red = uncovered(&ci.red, f.covered);
    if f.mergeable == "CONFLICTING" {
        return Some(NotReady::Conflicting);
    }
    if !red.is_empty() {
        return Some(NotReady::Red(red));
    }
    if !ci.pending.is_empty() {
        return Some(NotReady::Running(ci.pending));
    }
    let missing = missing_required(f.required, &own_checks(f.rollup), f.ignored);
    if !missing.is_empty() {
        return Some(NotReady::MissingRequired(missing));
    }
    if ci.total == 0 && f.checkless == Checkless::Refused {
        return Some(NotReady::NoChecks);
    }
    if f.mergeable == "UNKNOWN" {
        return Some(NotReady::MergeableUnknown);
    }
    None
}

impl NotReady {
    /// In a few words, for the slot's note: `CI red on 1111111: rust`.
    pub fn reason(&self, head: &str, base: &str) -> String {
        let head = short(head);
        match self {
            NotReady::Conflicting => format!("{head} conflicts with {base}"),
            NotReady::Red(checks) => format!("CI red on {head}: {}", super::ci::names(checks)),
            NotReady::Running(checks) => {
                format!("CI still running on {head}: {}", super::ci::names(checks))
            }
            NotReady::MissingRequired(names) => format!(
                "checks {base} requires never reported on {head}: {}",
                names.join(", ")
            ),
            NotReady::NoChecks => format!("no check ran on {head}"),
            NotReady::MergeableUnknown => {
                format!("GitHub cannot yet say whether {head} merges into {base}")
            }
        }
    }

    /// The refusal slot `label`'s session reads: what is wrong on `head`, a pull request into `base`, and what to do.
    pub fn refusal(&self, label: &str, base: &str, head: &str) -> String {
        let h = short(head);
        let review_new = "give the slot its new `head` (`merge_update`), review the exact pushed head with `/review` \
                          or `ocr delegate`, and record the result with `merge_review`";
        let ready =
            "Overlord marks it ready once the owner review is clean and the ready gate passes.";
        let start_ci = || {
            format!(
                "Start CI with a new commit: `git commit --allow-empty -m \"ci: run the checks\"`, `git push`, \
                 {review_new}. While CI runs, use `subject_block` (`case: pr-checks-done`, `target` the pull request's \
                 URL). {ready}"
            )
        };
        match self {
            NotReady::Conflicting => format!(
                "slot {label} is not ready: {h} conflicts with {base}. Rebase onto {base}: `git fetch origin`, \
                 `git rebase origin/{base}`, resolve every conflict, rerun your gate, then `git push --force-with-lease` \
                 and {review_new}. {ready}"
            ),
            NotReady::Red(checks) => format!(
                "slot {label} is not ready: CI is red on {h}: {}. Read the failed check's log, fix it, push, then \
                 {review_new}. {ready} A real exception (a CI outage, a check this pull request cannot affect), once \
                 every check finished: \
                 `merge_update` with `ready` and `ci_override` naming why. It covers the checks red then and no other, \
                 is logged on the slot and shown to the main session and the orchestrator.",
                described(checks)
            ),
            NotReady::Running(checks) => format!(
                "slot {label} is not ready: CI is still running on {h}: {}. `subject_block` (`case: pr-checks-done`, \
                 `target` the pull request's URL) can wait on CI. If the owner review is missing, review the exact \
                 pushed head and record it with `merge_review`. {ready} `ci_override` covers only checks that already failed.",
                described(checks)
            ),
            NotReady::MissingRequired(names) => format!(
                "slot {label} is not ready: the checks {base} requires never reported on {h}: {}. {}",
                names.join(", "),
                start_ci()
            ),
            NotReady::NoChecks => format!(
                "slot {label} is not ready: no check ran on {h}, so nothing shows it builds, and the repository runs CI \
                 on {base}. {} A real exception (a CI outage, a pull request no workflow runs on): `merge_update` with \
                 `ready` and `ci_override` naming why; it is logged on the slot and shown to the main session and the \
                 orchestrator.",
                start_ci()
            ),
            NotReady::MergeableUnknown => format!(
                "slot {label} is not ready: GitHub still cannot say whether {h} merges into {base}. Overlord reads it \
                 again each minute; if it stays so, rebase onto {base}, push, then {review_new}. {ready}"
            ),
        }
    }
}

/// A `ci_override` that stands: why, which red checks it covers (none for a head no check ran on), and what the gate
/// would have said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiOverride {
    pub reason: String,
    pub covered: Vec<String>,
    pub refusal: String,
}

/// What the ready gate passed on: the head GitHub read, whether it passed with no check because its repository runs no
/// CI on its base ([`ReadyRead::no_ci`], recorded on the slot as a `no-ci` event), and the `ci_override` that stood in,
/// if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyPass {
    pub head: String,
    pub no_ci: bool,
    pub ci_override: Option<CiOverride>,
}

/// The gate a slot passes to become ready, whoever marks it: its session (`merge update --ready`) or overlordd itself
/// (`merge::auto_ready`, which never gives `ci_override`). `slot`'s pull request is read off GitHub now and held to
/// [`not_ready`], then to the mass-deletion gate on `head` (the head the slot will hold). `None` when the slot is not
/// `preparing` or `expired` with a pull request: nothing becomes ready. Refused when the head is not ready and no
/// `ci_override` stands in; an override covers red checks, or a head no check ran on (it then names no check); never a
/// running or missing required one, nor a conflict.
pub async fn gate_ready(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    slot: &Slot,
    head: &str,
    ci_override: Option<&str>,
) -> Result<Option<ReadyPass>, Error> {
    let Some(pr) = slot
        .pr
        .filter(|_| matches!(slot.state, SlotState::Preparing | SlotState::Expired))
    else {
        return Ok(None);
    };
    let read = read_ready(db, exec, github, key, &slot.repo, pr)
        .await
        .map_err(|e| {
            Error::refused(format!(
                "slot {} cannot be marked ready: its pull request's checks cannot be read ({}); retry, or `merge_update` \
                 with `ready` and `ci_override` naming why GitHub cannot be read",
                slot.label(),
                e.message()
            ))
        })?;
    let ignored = ignored_checks(&db.lock().unwrap_or_else(PoisonError::into_inner), key)?;
    let read_head = read.view.head.as_str();
    let verdict = |covered: &[String], checkless: Checkless| {
        not_ready(&ReadyFacts {
            mergeable: &read.view.mergeable,
            rollup: &read.view.rollup,
            ignored: &ignored,
            required: &read.required,
            covered,
            admission: None,
            checkless,
        })
    };
    let (no_ci, ci_override) = match verdict(&[], Checkless::of(read.no_ci, false)) {
        None => (read.no_ci, None),
        Some(problem) => {
            let refusal = problem.refusal(&slot.label(), &slot.base, read_head);
            let Some(reason) = ci_override else {
                return Err(Error::refused(refusal));
            };
            // What the override covers: the checks red now, or "no check ran" (no check named).
            let covered: Vec<String> = match &problem {
                NotReady::Red(red_checks) => red_checks.iter().map(|c| c.name.clone()).collect(),
                NotReady::NoChecks => Vec::new(),
                _ => return Err(Error::refused(refusal)),
            };
            let checkless = Checkless::of(false, matches!(problem, NotReady::NoChecks));
            if let Some(other) = verdict(&covered, checkless) {
                return Err(Error::refused(other.refusal(
                    &slot.label(),
                    &slot.base,
                    read_head,
                )));
            }
            (
                false,
                Some(CiOverride {
                    reason: reason.to_owned(),
                    covered,
                    refusal,
                }),
            )
        }
    };
    if let Some(refusal) = super::mass_deletion::gate(
        db,
        exec,
        github,
        key,
        slot,
        Some(head),
        "cannot be marked ready",
    )
    .await?
    {
        return Err(Error::refused(refusal));
    }
    Ok(Some(ReadyPass {
        head: read.view.head.clone(),
        no_ci,
        ci_override,
    }))
}

/// A pull request as the gate reads it: as the land does, and the checks its base requires.
#[derive(Debug)]
pub struct ReadyRead {
    pub view: LandView,
    pub required: Vec<String>,
    /// No check at all reported on the head and the repository runs no CI on its base ([`no_ci_on_base`]).
    pub no_ci: bool,
}

/// Whether `repo` runs no CI on `base`, read as `env` when a head shows no check at all: the base requires no check
/// (`required` as `gh::required_checks` read it), holds no CI configuration and none of its last commits carries a check
/// run or a status (`gh::base_ci_evidence`). A failed read is the error, never taken for a repository without CI.
pub fn no_ci_on_base(
    exec: &dyn Exec,
    env: &super::gh::Env,
    repo: &str,
    base: &str,
    required: &[String],
) -> Result<bool, Error> {
    if !required.is_empty() {
        return Ok(false);
    }
    Ok(base_ci_evidence(exec, env, repo, base)?.is_none())
}

/// `repo#pr` off GitHub now, as the repository's `gh` account: read once more after [`MERGEABLE_RETRY`] while GitHub
/// is still computing whether it merges.
pub async fn read_ready(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    key: &str,
    repo: &str,
    pr: i64,
) -> Result<ReadyRead, Error> {
    let auth = repo_auth(db, exec, github, key, repo).await?;
    let read = |exec: Arc<dyn Exec>, auth: crate::github_app::daemon::GhAuth, repo: String| {
        tokio::task::spawn_blocking(move || read_land_view(exec.as_ref(), &auth, &repo, pr))
    };
    let mut view = read(Arc::clone(exec), auth.clone(), repo.to_owned())
        .await
        .map_err(Error::internal)??;
    if view.mergeable == "UNKNOWN" {
        tokio::time::sleep(MERGEABLE_RETRY).await;
        view = read(Arc::clone(exec), auth.clone(), repo.to_owned())
            .await
            .map_err(Error::internal)??;
    }
    let (reader, repo, base) = (Arc::clone(exec), repo.to_owned(), view.base.clone());
    // Only a head with no check at all asks whether the repository runs CI.
    let checkless = own_checks(&view.rollup).is_empty();
    let (required, no_ci) = tokio::task::spawn_blocking(move || {
        let required = required_checks(reader.as_ref(), auth.env(), &repo, &base)?;
        let no_ci =
            checkless && no_ci_on_base(reader.as_ref(), auth.env(), &repo, &base, &required)?;
        Ok::<_, Error>((required, no_ci))
    })
    .await
    .map_err(Error::internal)??;
    Ok(ReadyRead {
        view,
        required,
        no_ci,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    fn rollup(items: &serde_json::Value) -> Vec<RollupItem> {
        serde_json::from_value(items.clone()).unwrap()
    }

    fn green(name: &str) -> serde_json::Value {
        json!({"name": name, "status": "COMPLETED", "conclusion": "SUCCESS"})
    }

    fn verdict(mergeable: &str, checks: &serde_json::Value, required: &[&str]) -> Option<NotReady> {
        let rollup = rollup(checks);
        let required: Vec<String> = required.iter().map(|s| (*s).to_owned()).collect();
        not_ready(&ReadyFacts {
            mergeable,
            rollup: &rollup,
            ignored: &[],
            required: &required,
            covered: &[],
            admission: None,
            checkless: Checkless::Refused,
        })
    }

    #[test]
    fn a_head_with_no_check_at_all_is_not_ready() {
        assert_eq!(
            verdict("MERGEABLE", &json!([]), &[]),
            Some(NotReady::NoChecks)
        );
    }

    #[test]
    fn a_head_missing_a_check_its_base_requires_is_not_ready_even_beside_green_ones() {
        assert_eq!(
            verdict(
                "MERGEABLE",
                &json!([green("pr / rust")]),
                &["pr / rust", "pr / web"]
            ),
            Some(NotReady::MissingRequired(vec!["pr / web".to_owned()]))
        );
    }

    #[test]
    fn a_conflicting_head_is_not_ready_and_its_refusal_says_rebase_onto_the_base() {
        let v = verdict("CONFLICTING", &json!([green("pr / rust")]), &[]);
        assert_eq!(v, Some(NotReady::Conflicting));
        let text = v
            .unwrap()
            .refusal("#1", "main", "1111111111111111111111111111111111111111");
        assert!(text.contains("Rebase onto main"), "{text}");
        assert!(
            text.contains("review the exact pushed head") && text.contains("`merge_review`"),
            "{text}"
        );
    }

    #[test]
    fn a_head_whose_every_required_check_is_green_is_ready() {
        assert_eq!(
            verdict(
                "MERGEABLE",
                &json!([green("pr / rust"), green("pr / web")]),
                &["pr / rust", "pr / web"]
            ),
            None
        );
        assert_eq!(
            verdict("MERGEABLE", &json!([green("pr / rust")]), &[]),
            None
        );
    }

    #[test]
    fn ecluses_own_check_short_of_red_neither_counts_as_a_check_nor_holds_the_head() {
        let quiet = [
            json!({"name": ECLUSE_CHECK, "status": "QUEUED"}),
            json!({"name": ECLUSE_CHECK, "status": "IN_PROGRESS"}),
            json!({"name": ECLUSE_CHECK, "status": "COMPLETED", "conclusion": "NEUTRAL"}),
        ];
        for ecluse in quiet {
            assert_eq!(
                verdict("MERGEABLE", &json!([ecluse]), &[]),
                Some(NotReady::NoChecks),
                "écluse's check alone is no CI: {ecluse}"
            );
            assert_eq!(
                verdict("MERGEABLE", &json!([ecluse, green("pr / rust")]), &[]),
                None,
                "écluse's check does not hold a green head: {ecluse}"
            );
        }
    }

    #[test]
    fn a_red_ecluse_check_holds_the_head_as_red() {
        for conclusion in ["FAILURE", "TIMED_OUT", "CANCELLED", "ACTION_REQUIRED"] {
            let red =
                json!({"name": ECLUSE_CHECK, "status": "COMPLETED", "conclusion": conclusion});
            assert_eq!(
                verdict("MERGEABLE", &json!([red, green("pr / rust")]), &[]),
                Some(NotReady::Red(vec![CiCheck {
                    name: ECLUSE_CHECK.to_owned(),
                    url: String::new(),
                }])),
                "écluse {conclusion} reads red"
            );
        }
    }

    #[test]
    fn a_head_github_cannot_yet_say_merges_is_not_ready() {
        assert_eq!(
            verdict("UNKNOWN", &json!([green("pr / rust")]), &[]),
            Some(NotReady::MergeableUnknown)
        );
    }

    #[test]
    fn a_red_check_an_override_covers_no_longer_holds_the_head() {
        let rollup = rollup(&json!([
            {"name": "pr / rust", "status": "COMPLETED", "conclusion": "FAILURE"},
            green("pr / web"),
        ]));
        let facts = |covered: &[String]| {
            not_ready(&ReadyFacts {
                mergeable: "MERGEABLE",
                rollup: &rollup,
                ignored: &[],
                required: &[],
                covered,
                admission: None,
                checkless: Checkless::Refused,
            })
        };
        assert!(matches!(facts(&[]), Some(NotReady::Red(_))));
        assert_eq!(facts(&["rust".to_owned()]), None);
    }

    #[test]
    fn in_an_ecluse_lane_a_red_ecluse_check_never_holds_the_head_and_its_admission_checks_do() {
        let rollup = rollup(&json!([
            green("rust"),
            {"name": "docs", "status": "COMPLETED", "conclusion": "FAILURE"},
            {"name": "écluse", "status": "COMPLETED", "conclusion": "FAILURE"},
        ]));
        let facts = |admission: &[String]| {
            not_ready(&ReadyFacts {
                mergeable: "MERGEABLE",
                rollup: &rollup,
                ignored: &[],
                required: &[],
                covered: &[],
                admission: Some(admission),
                checkless: Checkless::Refused,
            })
        };
        assert_eq!(
            facts(&["rust".to_owned()]),
            None,
            "docs is no admission check"
        );
        assert!(
            matches!(facts(&[]), Some(NotReady::Red(red)) if red.iter().map(|c| c.name.as_str()).eq(["docs"])),
            "with none named every check but écluse's counts: {:?}",
            facts(&[])
        );
        assert!(
            matches!(facts(&["rust".to_owned(), "web".to_owned()]), Some(NotReady::Running(p)) if p.iter().map(|c| c.name.as_str()).eq(["web"])),
            "a named admission check no check reported is waited for"
        );
    }

    #[test]
    fn a_checkless_head_passes_only_where_no_check_could_run_and_never_past_a_required_one() {
        let facts = |rollup: &[RollupItem], required: &[String]| {
            not_ready(&ReadyFacts {
                mergeable: "MERGEABLE",
                rollup,
                ignored: &[],
                required,
                covered: &[],
                admission: None,
                checkless: Checkless::NoCi,
            })
        };
        assert_eq!(facts(&[], &[]), None);
        let quiet_ecluse = rollup(&json!([{"name": ECLUSE_CHECK, "status": "QUEUED"}]));
        assert_eq!(facts(&quiet_ecluse, &[]), None);
        assert_eq!(
            facts(&[], &["pr / rust".to_owned()]),
            Some(NotReady::MissingRequired(vec!["pr / rust".to_owned()]))
        );
    }
}
