//! A check that fails wakes the slot's holder and the orchestrator, which never lets a session idle on red CI. Both act
//! on notices only, so the slots pass ([`super::pass`]) runs [`tell_red_checks`] on each live slot's pull request every
//! round: each check red on the head GitHub shows (`FAILURE`, `ERROR` and the other failed verdicts of
//! `overlord_core::github::ci_of`, less `merge.ignored-checks` and the checks a `ci_override` covers on that head) is
//! told to the orchestrator as `[merge] #<slot> CI red <owner/repo>#<pr> head <sha>: <check> <url>`, and to the holder
//! as the `check-red` task-link notice ([`super::link_notice`]), once per (head, check) each. A green or still-running
//! check is never told. The main-CI watch ([`crate::ci_main`]) tells a push or tag pipeline of the watched repository
//! that ends red to the orchestrator the same way, when that repository has a live slot.
//!
//! Each told (head, check) is logged in `merge_event` with `<head> <check>` as detail: [`TOLD`] once the orchestrator
//! or, failing it, the main session took the notice, [`HOLDER_TOLD`] once the holder took it or no live session holds
//! the slot. A restart repeats none, a re-run red again on the same head is not told again, a notice nobody took is
//! sent next round to that recipient alone, and a new head starts over.
//!
//! The notices carry the check's failed step and its log around the first line that says it failed (else its end),
//! read by overlordd from Woodpecker (`ci-main.woodpecker`, the perso secret `WOODPECKER_TOKEN`) when the check's link is
//! a pipeline of that server, so no session holds the token. The orchestrator's ends with its facts as JSON ([`CiRed`],
//! `"notice": "ci-red"`, `"version"` [`NOTICE_VERSION`]), the same fields the header line spells.

use overlord_core::Error;
use overlord_core::github::CiCheck;
use serde::{Deserialize, Serialize};

use super::slots::{Slot, event, event_logged, tell_orchestrator_on};
use crate::ci_main::github::PipelineRef;
use crate::ci_main::pass::woodpecker_server;
use crate::ci_main::woodpecker::{WoodpeckerApi, failed_step_log};
use crate::sha::{is_sha40, short};
use crate::swarm::Swarm;

/// The orchestrator was told the check the detail names (`<head> <check>`) failed on that head.
pub const TOLD: &str = "ci-red-told";
/// The slot's holder was told (or no live session held the slot) the check the detail names failed on that head.
pub const HOLDER_TOLD: &str = "check-red-told";
/// The version of [`CiRed`]'s JSON and of the header line it spells; bumped when either changes shape.
pub const NOTICE_VERSION: u32 = 1;
/// Log lines a notice keeps: its failed step's cause (`ci_main::body::excerpt`), else the end of its log.
const LOG_LINES: usize = 20;

/// The notice kind its JSON names: `"notice": "ci-red"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CiRedKind {
    #[serde(rename = "ci-red")]
    CiRed,
}

/// What ran red.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "lowercase")]
pub enum RedOn {
    /// A check of slot `slot`'s pull request `pr`, on its head.
    Pr { slot: i64, pr: i64 },
    /// A push pipeline on `branch` (main's full suite after a merge).
    Push { branch: String },
    /// A tag pipeline (a release build) on the tagged commit.
    Tag,
}

/// One red check, as the notice's header and JSON say it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiRed {
    pub notice: CiRedKind,
    pub version: u32,
    #[serde(flatten)]
    pub on: RedOn,
    /// `owner/name`.
    pub repo: String,
    /// The full sha the check ran on.
    pub head: String,
    /// The check's name (a Woodpecker status's workflow, `linux-rust`).
    pub check: String,
    /// The check's page; empty when it has none.
    pub url: String,
}

impl CiRed {
    pub fn new(on: RedOn, repo: &str, head: &str, check: &CiCheck) -> CiRed {
        CiRed {
            notice: CiRedKind::CiRed,
            version: NOTICE_VERSION,
            on,
            repo: repo.to_owned(),
            head: head.to_owned(),
            check: check.name.clone(),
            url: check.url.clone(),
        }
    }

    /// The header line after `[merge] `: `#452 CI red owner/repo#12 head <sha>: linux-rust https://…`, a push's
    /// `CI red owner/repo#main push <sha>: …`, a tag's `CI red owner/repo tag <sha>: …`.
    pub fn subject(&self) -> String {
        let what = format!("{} {}", self.check, self.url);
        let what = what.trim_end();
        match &self.on {
            RedOn::Pr { slot, pr } => format!(
                "#{slot} CI red {}#{pr} head {}: {what}",
                self.repo, self.head
            ),
            RedOn::Push { branch } => {
                format!("CI red {}#{branch} push {}: {what}", self.repo, self.head)
            }
            RedOn::Tag => format!("CI red {} tag {}: {what}", self.repo, self.head),
        }
    }

    /// The notice's body: `prose`, then the facts as JSON.
    pub fn body(&self, prose: &str) -> String {
        let facts = serde_json::to_string(self).unwrap_or_default();
        format!("{prose}\n\n```json\n{facts}\n```")
    }
}

/// The `merge_event` detail of a told check.
fn told_detail(head: &str, check: &CiCheck) -> String {
    format!("{head} {}", check.name)
}

/// A red check's failed step as Woodpecker shows it, or why it was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailedStep {
    /// `step` is `<workflow>/<step>`, `linux-rust/test`; `log` at most [`LOG_LINES`] lines around its cause.
    Read {
        step: String,
        log: String,
    },
    Unread(String),
}

impl FailedStep {
    /// What a notice's prose says of it.
    pub fn text(&self) -> String {
        match self {
            FailedStep::Read { step, log } => {
                format!("Failed step `{step}`, where its log says it failed:\n```\n{log}\n```")
            }
            FailedStep::Unread(why) => format!("Its log was not read: {why}"),
        }
    }
}

/// `check`'s failed step and at most [`LOG_LINES`] lines of its log around its cause, read from `woodpecker` when the
/// check's link is a pipeline of `server`; else why it was not read.
pub async fn failed_step(
    server: Option<&str>,
    woodpecker: Option<&WoodpeckerApi>,
    check: &CiCheck,
) -> FailedStep {
    let Some(server) = server else {
        return FailedStep::Unread(
            "no Woodpecker server is set (`ci-main.woodpecker`).".to_owned(),
        );
    };
    let Some(pipeline) = PipelineRef::parse(&check.url, server) else {
        return FailedStep::Unread(format!("its link is no pipeline of {server}."));
    };
    match failed_step_log(woodpecker, &check.name, pipeline, LOG_LINES).await {
        (Some(step), log) => FailedStep::Read {
            step: format!("{}/{step}", check.name),
            log,
        },
        (None, why) => FailedStep::Unread(why),
    }
}

/// Tell the orchestrator ([`CiRed`]) and the slot's holder ([`super::link_notice`]'s `check-red`) of each check of
/// `red` that failed on `head`, the head GitHub shows for slot `t`'s pull request, each recipient once per (head,
/// check): [`TOLD`] and [`HOLDER_TOLD`]. A head that is no full sha, or a slot with no pull request, tells nothing.
pub async fn tell_red_checks(
    s: &Swarm,
    t: &Slot,
    head: &str,
    red: &[CiCheck],
    now: f64,
) -> Result<(), Error> {
    let Some(pr) = t.pr.filter(|_| is_sha40(head)) else {
        return Ok(());
    };
    let key = t.workspace.as_str();
    // Per check: whether the orchestrator, then the holder, is still to be told.
    let untold: Vec<(&CiCheck, bool, bool)> = {
        let db = s.db();
        let mut untold = Vec::new();
        for check in red {
            let detail = told_detail(head, check);
            let orchestrator = !event_logged(&db, key, t.slot_no, TOLD, &detail)?;
            let holder = !event_logged(&db, key, t.slot_no, HOLDER_TOLD, &detail)?;
            if orchestrator || holder {
                untold.push((check, orchestrator, holder));
            }
        }
        untold
    };
    if untold.is_empty() {
        return Ok(());
    }
    let server = woodpecker_server(&s.db(), key)?;
    let woodpecker = match server.as_deref() {
        Some(server) => WoodpeckerApi::open(&s.env, server, now).unwrap_or_else(|e| {
            tracing::info!(
                "overlordd: slots {key}: {}: Woodpecker token: {}",
                t.label(),
                e.message()
            );
            None
        }),
        None => None,
    };
    let holder = if t.session.is_empty() {
        String::new()
    } else {
        format!(", held by {}", t.session)
    };
    for (check, tell_orchestrator, tell_holder) in untold {
        let step = failed_step(server.as_deref(), woodpecker.as_ref(), check).await;
        if let FailedStep::Read { step, log } = &step {
            let db = s.db();
            if let Some(link) = crate::store::task_links::link_of_slot(&db, key, t.slot_no)? {
                crate::store::task_link_checks::record_step(
                    &db,
                    key,
                    link,
                    head,
                    &check.name,
                    step,
                    log,
                )?;
            }
        }
        // Told now or on an earlier round; false when no live session holds the slot or the notice failed.
        let mut holder_told = !tell_holder;
        if tell_holder {
            match super::link_notice::tell_check_red(s, t, pr, head, check, &step).await {
                Ok(told) => {
                    holder_told = told;
                    event(
                        &s.db(),
                        key,
                        t.slot_no,
                        now,
                        HOLDER_TOLD,
                        &told_detail(head, check),
                    )?;
                }
                Err(e) => tracing::warn!(
                    "overlordd: slots {key}: {}: CI red {}: its holder not told: {}",
                    t.label(),
                    check.name,
                    e.message()
                ),
            }
        }
        if !tell_orchestrator {
            continue;
        }
        let ask = if holder_told {
            "Its holder was told the failure below; make sure fixing it comes before anything else."
        } else {
            "Its holder could not be told: message it at once with the failure below and that fixing it comes \
             before anything else."
        };
        let red = CiRed::new(
            RedOn::Pr {
                slot: t.slot_no,
                pr,
            },
            &t.repo,
            head,
            check,
        );
        let prose = format!(
            "{} failed on the head {} of slot {} (`{}`{holder}). {ask} If it still idles on this red head at your next \
             turn, or the failure is out of any session's reach (a missing secret, a dead agent, an infrastructure \
             error), tell the main session (`BLOCKED:`) with the link and the error. This is said once for this head \
             and check.\n\n{}",
            check.name,
            short(head),
            t.label(),
            t.name(),
            step.text(),
        );
        match tell_orchestrator_on(
            &s.db,
            s.notify.as_ref(),
            key,
            &red.subject(),
            None,
            &red.body(&prose),
        )
        .await
        {
            Ok(_) => event(
                &s.db(),
                key,
                t.slot_no,
                now,
                TOLD,
                &told_detail(head, check),
            )?,
            Err(e) => tracing::warn!(
                "overlordd: slots {key}: {}: CI red {}: nobody told: {}",
                t.label(),
                check.name,
                e.message()
            ),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use overlord_core::Env;
    use overlord_core::http::{HttpClient, HttpRoute};
    use overlord_testkit::json_reply;
    use serde_json::json;

    const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SERVER: &str = "https://ci.example";

    fn check(name: &str, url: &str) -> CiCheck {
        CiCheck {
            name: name.to_owned(),
            url: url.to_owned(),
        }
    }

    #[test]
    fn each_kind_spells_its_header_line_and_its_json_reads_back_the_same() {
        let rust = check("linux-rust", "https://ci.example/repos/1/pipeline/9");
        let cases = [
            (
                RedOn::Pr { slot: 452, pr: 12 },
                format!(
                    "#452 CI red o/r#12 head {HEAD}: linux-rust https://ci.example/repos/1/pipeline/9"
                ),
                json!({"notice": "ci-red", "version": 1, "on": "pr", "slot": 452, "pr": 12, "repo": "o/r",
                       "head": HEAD, "check": "linux-rust", "url": "https://ci.example/repos/1/pipeline/9"}),
            ),
            (
                RedOn::Push {
                    branch: "main".to_owned(),
                },
                format!(
                    "CI red o/r#main push {HEAD}: linux-rust https://ci.example/repos/1/pipeline/9"
                ),
                json!({"notice": "ci-red", "version": 1, "on": "push", "branch": "main", "repo": "o/r",
                       "head": HEAD, "check": "linux-rust", "url": "https://ci.example/repos/1/pipeline/9"}),
            ),
            (
                RedOn::Tag,
                format!("CI red o/r tag {HEAD}: linux-rust https://ci.example/repos/1/pipeline/9"),
                json!({"notice": "ci-red", "version": 1, "on": "tag", "repo": "o/r",
                       "head": HEAD, "check": "linux-rust", "url": "https://ci.example/repos/1/pipeline/9"}),
            ),
        ];
        for (on, subject, facts) in cases {
            let red = CiRed::new(on, "o/r", HEAD, &rust);
            assert_eq!(red.subject(), subject);
            let body = red.body("prose");
            let json = body
                .strip_prefix("prose\n\n```json\n")
                .and_then(|b| b.strip_suffix("\n```"))
                .unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(json).unwrap(),
                facts
            );
            assert_eq!(serde_json::from_str::<CiRed>(json).unwrap(), red);
        }
    }

    #[test]
    fn a_check_with_no_page_ends_its_header_line_at_its_name() {
        let red = CiRed::new(RedOn::Tag, "o/r", HEAD, &check("build", ""));
        assert_eq!(red.subject(), format!("CI red o/r tag {HEAD}: build"));
    }

    /// Woodpecker as the step read asks it: pipeline 9's `linux-rust` failed at `test` (step 42), whose log has
    /// thirty lines.
    fn woodpecker() -> WoodpeckerApi {
        let env = Env::empty().with_http_route(
            SERVER,
            HttpRoute::from_fn(|request| {
                let body = match request.uri().path() {
                    "/api/repos/1/pipelines/9" => json!({"number": 9, "workflows": [
                        {"name": "linux-rust", "state": "failure", "children": [
                            {"id": 41, "name": "clone", "state": "success"},
                            {"id": 42, "name": "test", "state": "failure"}]}]}),
                    "/api/repos/1/logs/9/42" => json!(
                        (1..=30)
                            .map(
                                |n| json!({"data": STANDARD.encode(format!("line {n}")), "type": 1})
                            )
                            .collect::<Vec<_>>()
                    ),
                    _ => return json_reply(404, &[], b"{}".to_vec()),
                };
                json_reply(200, &[], body.to_string().into_bytes())
            }),
        );
        WoodpeckerApi {
            http: HttpClient::new(&env).unwrap(),
            server: SERVER.to_owned(),
            token: "t".to_owned(),
        }
    }

    #[tokio::test]
    async fn the_failed_step_names_its_step_and_keeps_the_end_of_a_log_that_says_no_failure() {
        let api = woodpecker();
        let text = failed_step(
            Some(SERVER),
            Some(&api),
            &check("linux-rust", "https://ci.example/repos/1/pipeline/9/2"),
        )
        .await
        .text();
        let lines = (11..=30)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            text,
            format!(
                "Failed step `linux-rust/test`, where its log says it failed:\n```\n{lines}\n```"
            )
        );
    }

    #[tokio::test]
    async fn the_failed_step_says_why_it_was_not_read() {
        let api = woodpecker();
        let rust = check("linux-rust", "https://ci.example/repos/1/pipeline/9/2");
        assert_eq!(
            failed_step(None, Some(&api), &rust).await.text(),
            "Its log was not read: no Woodpecker server is set (`ci-main.woodpecker`)."
        );
        assert_eq!(
            failed_step(
                Some(SERVER),
                Some(&api),
                &check("build", "https://github.com/o/r/actions/runs/1")
            )
            .await
            .text(),
            "Its log was not read: its link is no pipeline of https://ci.example.",
            "the token never goes to another host"
        );
        assert!(
            failed_step(Some(SERVER), None, &rust)
                .await
                .text()
                .starts_with(
                    "Its log was not read: (log unavailable: overlordd has no Woodpecker token."
                )
        );
    }
}
