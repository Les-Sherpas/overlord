//! GitHub transport for the existing merge policy's writes. Both runners share the command and
//! reply handling; the callers retain their policy fences and blocking or cancellable execution.
//! A command-line reply is not a receipt, proof, or authorization for a strict effect.

use overlord_core::Error;
use overlord_core::conventional::SquashMessage;
use overlord_core::exec::{Call, Exec, Ran};
use overlord_core::json::js_trim;
use serde::Deserialize;

use super::authority::{self, LegacyRoute, Phase};
use super::contract::{EffectKind, LaneKey};
use crate::github_app::daemon::GhAuth;
use crate::merge::gh::{HttpReply, call_with, http_reply};
use crate::merge::policy::MergeMethod;
use crate::merge::slots::Slot;
use overlord_db::Db;
use rusqlite::params;

#[derive(Debug)]
pub(in crate::merge) enum LegacyWrite<'a> {
    UpdateBranch {
        repo: &'a str,
        pr: i64,
        head: &'a str,
    },
    Land {
        repo: &'a str,
        pr: i64,
        head: &'a str,
        method: MergeMethod,
        message: Option<&'a SquashMessage>,
    },
    Offer {
        repo: &'a str,
        pr: i64,
        label: &'a str,
    },
    Cancel {
        repo: &'a str,
        pr: i64,
        label: &'a str,
    },
    CloseMember {
        repo: &'a str,
        pr: u64,
        comment: &'a str,
    },
}

/// The legacy classifications used by the direct lander, not evidence that a write did not happen.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::merge) enum LegacyRefusal {
    Conflict(String),
    Refused(String),
}

impl From<LegacyRefusal> for Error {
    fn from(refusal: LegacyRefusal) -> Self {
        match refusal {
            LegacyRefusal::Conflict(why) | LegacyRefusal::Refused(why) => Error::internal(why),
        }
    }
}

/// The reported SHA for a merge, an empty string for other command-line successes.
type LegacyReply = Result<String, LegacyRefusal>;

/// This guard cannot mint a strict grant; it only keeps an unchanged compatibility route open. Once the lane
/// freezes, an old route proposal cannot acquire a new send reservation.
#[derive(Debug)]
pub(in crate::merge) enum LegacyPermit {
    Compatibility {
        lane: LaneKey,
        revision: u64,
    },
    #[cfg(test)]
    Comparison,
}

impl LegacyPermit {
    pub(in crate::merge) fn comparison(&self) -> bool {
        match self {
            Self::Compatibility { .. } => false,
            #[cfg(test)]
            Self::Comparison => true,
        }
    }

    pub(in crate::merge) fn reserve(
        &self,
        db: &Db,
        slot: &Slot,
        kind: EffectKind,
        now: f64,
    ) -> Result<LegacyReservation, Error> {
        match self {
            #[cfg(test)]
            Self::Comparison => Ok(LegacyReservation { journal_id: None }),
            Self::Compatibility { lane, revision } => db.atomically(|| {
                let bound = authority::legacy_key(db, &slot.workspace, slot.slot_no, &slot.base)?;
                let still_compatible = authority::status(db, lane)?.is_some_and(|status| {
                    status.revision == *revision
                        && matches!(
                            (status.phase, kind),
                            (
                                Phase::Compatibility {
                                    route: LegacyRoute::Native,
                                },
                                EffectKind::Land | EffectKind::UpdateBranch,
                            ) | (
                                Phase::Compatibility {
                                    route: LegacyRoute::Ecluse { .. },
                                },
                                EffectKind::Offer | EffectKind::Cancel,
                            ) | (Phase::Compatibility { .. }, EffectKind::CloseMember)
                        )
                });
                let current = crate::merge::slots::slot_of_no(db, &slot.workspace, slot.slot_no)?;
                if bound.as_ref() != Some(lane)
                    || !still_compatible
                    || !current.is_some_and(|s| {
                        s.base == slot.base
                            && s.repo == slot.repo
                            && s.pr == slot.pr
                            && s.head_sha == slot.head_sha
                            && s.updated_ts.to_bits() == slot.updated_ts.to_bits()
                    })
                {
                    return Err(Error::refused(
                        "legacy merge write refused: lane, slot or compatibility revision changed",
                    ));
                }
                let Some(pr) = slot.pr else {
                    return Err(Error::refused("legacy merge write has no pull request"));
                };
                if matches!(
                    kind,
                    EffectKind::Offer | EffectKind::UpdateBranch | EffectKind::Land
                ) && has_work_hold(db, lane, slot, pr)?
                {
                    return Err(Error::refused(
                        "merge execution refused: the pull request or a train member is held",
                    ));
                }
                let kind = serde_json::to_string(&kind)?;
                let id = db.conn().query_row(
                    "INSERT INTO merge_execution_legacy_effects
                     (forge, repo, target, workspace, slot, pr, head, effect, sent_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) RETURNING id",
                    params![
                        lane.forge.key(),
                        lane.repo.get(),
                        lane.target.as_str(),
                        slot.workspace,
                        slot.slot_no,
                        pr,
                        slot.head_sha,
                        kind,
                        now
                    ],
                    |row| row.get(0),
                )?;
                Ok(LegacyReservation {
                    journal_id: Some(id),
                })
            }),
        }
    }
}

/// Old work slots can alias each other. Check the original hold even on a cancelled alias and across a
/// train's existing membership; changing the train row alone cannot treat the hold as released.
fn has_work_hold(db: &Db, lane: &LaneKey, slot: &Slot, pr: i64) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "WITH outputs AS (
            SELECT workspace,slot_no FROM task_links WHERE repo_id=?1 AND pr=?2
            UNION SELECT ?3,?4
         ), work AS (
            SELECT workspace,slot_no FROM outputs
            UNION SELECT m.workspace,m.slot_no FROM merge_train_member m
                 JOIN merge_train t ON t.id=m.train_id
                 JOIN outputs o ON o.workspace=t.workspace AND o.slot_no=t.slot_no
         ), pulls AS (
            SELECT l.pr FROM task_links l JOIN work w USING(workspace,slot_no) WHERE l.repo_id=?1
         )
         SELECT EXISTS(SELECT 1 FROM merge_slot s WHERE s.hold_reason IS NOT NULL AND (
             EXISTS(SELECT 1 FROM work w WHERE w.workspace=s.workspace AND w.slot_no=s.slot_no)
             OR EXISTS(SELECT 1 FROM task_links l JOIN pulls p ON p.pr=l.pr
                       WHERE l.workspace=s.workspace AND l.slot_no=s.slot_no AND l.repo_id=?1)))",
        params![lane.repo.get(), pr, slot.workspace, slot.slot_no],
        |row| row.get(0),
    )?)
}

/// A response observed by the old transport is not an authoritative attempt receipt or proof of drain.
#[derive(Debug)]
pub(in crate::merge) struct LegacyReservation {
    journal_id: Option<i64>,
}

impl LegacyReservation {
    pub(in crate::merge) fn replied(self, db: &Db, reply: &LegacyReply) -> Result<(), Error> {
        if let Some(id) = self.journal_id
            && reply.is_ok()
        {
            db.conn().execute(
                "UPDATE merge_execution_legacy_effects SET legacy_reply=1 WHERE id=?1",
                [id],
            )?;
        }
        Ok(())
    }
}

impl LegacyWrite<'_> {
    /// Classifies this legacy intent for comparison only; does not authorize an effect of this kind.
    pub(in crate::merge) fn kind(&self) -> EffectKind {
        match self {
            Self::UpdateBranch { .. } => EffectKind::UpdateBranch,
            Self::Land { .. } => EffectKind::Land,
            Self::Offer { .. } => EffectKind::Offer,
            Self::Cancel { .. } => EffectKind::Cancel,
            Self::CloseMember { .. } => EffectKind::CloseMember,
        }
    }

    /// Sends a legacy write from the caller's existing blocking phase.
    pub(in crate::merge) fn dispatch(self, exec: &dyn Exec, auth: &GhAuth) -> LegacyReply {
        self.reply(&exec.run(&self.command(auth)))
    }

    /// Sends a legacy write through the cancellable async runner used by the label lane.
    pub(in crate::merge) async fn dispatch_async(
        self,
        exec: &dyn Exec,
        auth: &GhAuth,
    ) -> LegacyReply {
        self.reply(&exec.run_async(&self.command(auth)).await)
    }

    fn command(&self, auth: &GhAuth) -> Call {
        let env = auth.env();
        match *self {
            Self::UpdateBranch { repo, pr, head } => {
                let path = format!("repos/{repo}/pulls/{pr}/update-branch");
                let expected = format!("expected_head_sha={head}");
                call_with(
                    &[
                        "gh",
                        "api",
                        "--include",
                        "-X",
                        "PUT",
                        &path,
                        "-f",
                        &expected,
                    ],
                    env,
                )
            }
            Self::Land {
                repo,
                pr,
                head,
                method,
                message,
            } => {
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
                let mut argv: Vec<&str> = vec!["gh", "api", "--include", "-X", "PUT", &path];
                for f in &fields {
                    argv.push("-f");
                    argv.push(f);
                }
                call_with(&argv, env)
            }
            Self::Offer { repo, pr, label } => {
                let path = format!("repos/{repo}/issues/{pr}/labels");
                let field = format!("labels[]={label}");
                call_with(&["gh", "api", "-X", "POST", &path, "-f", &field], env)
            }
            Self::Cancel { repo, pr, label } => {
                let path = label_path(repo, pr, label);
                call_with(&["gh", "api", "-X", "DELETE", &path], env)
            }
            Self::CloseMember { repo, pr, comment } => {
                let number = pr.to_string();
                call_with(
                    &[
                        "gh",
                        "pr",
                        "close",
                        &number,
                        "--repo",
                        repo,
                        "--comment",
                        comment,
                    ],
                    env,
                )
            }
        }
    }

    fn reply(&self, ran: &Ran) -> LegacyReply {
        match *self {
            Self::UpdateBranch { .. } | Self::Land { .. } => {
                let body = written(ran)?;
                if self.kind() != EffectKind::Land {
                    return Ok(String::new());
                }
                serde_json::from_str::<MergeReply>(body)
                    .map(|reply| reply.sha)
                    .map_err(|e| {
                        LegacyRefusal::Refused(format!("merged, but its reply is malformed: {e}"))
                    })
            }
            Self::Offer { repo, pr, label } => {
                if ran.code != 0 {
                    return Err(LegacyRefusal::Refused(format!(
                        "gh api repos/{repo}/issues/{pr}/labels (add `{label}`): {}",
                        ran.err.trim()
                    )));
                }
                Ok(String::new())
            }
            Self::Cancel { repo, pr, label } => {
                // The old label sweep treats a missing label as already removed, not as provider cancellation proof.
                if ran.code != 0 && !ran.err.contains("HTTP 404") {
                    let path = label_path(repo, pr, label);
                    return Err(LegacyRefusal::Refused(format!(
                        "gh api {path} (remove `{label}`): {}",
                        ran.err.trim()
                    )));
                }
                Ok(String::new())
            }
            Self::CloseMember { repo, pr, .. } => {
                if ran.code != 0 {
                    return Err(LegacyRefusal::Refused(format!(
                        "gh pr close {repo}#{pr}: {}",
                        js_trim(&ran.err)
                    )));
                }
                Ok(String::new())
            }
        }
    }
}

fn label_path(repo: &str, pr: i64, label: &str) -> String {
    let name = percent_encoding::utf8_percent_encode(label, percent_encoding::NON_ALPHANUMERIC);
    format!("repos/{repo}/issues/{pr}/labels/{name}")
}

#[derive(Deserialize)]
struct MergeReply {
    sha: String,
}

/// The body of a successful `gh api --include` reply or the legacy refusal text. Preserve GitHub's
/// own words when gh read them; otherwise keep the status and the body that gh could not read.
fn written(ran: &Ran) -> Result<&str, LegacyRefusal> {
    match http_reply(&ran.out) {
        Some(reply) if ran.code == 0 && (200..300).contains(&reply.status) => Ok(reply.body),
        Some(reply) if !js_trim(&ran.err).contains(&format!("HTTP {}", reply.status)) => {
            Err(LegacyRefusal::Refused(unread_refusal(&reply, &ran.err)))
        }
        _ => Err(not_done(&ran.err)),
    }
}

fn unread_refusal(reply: &HttpReply<'_>, err: &str) -> String {
    let body = js_trim(reply.body);
    let body = if body.is_empty() {
        "an empty body".to_owned()
    } else {
        format!("the body {:?}", crate::clip::clip_chars(body, 300))
    };
    let status = format!("HTTP {} {}", reply.status, reply.reason);
    let gh_said = js_trim(err);
    if gh_said.is_empty() {
        format!("{} with {body}", status.trim_end())
    } else {
        format!("{} with {body} (gh: {gh_said})", status.trim_end())
    }
}

fn not_done(err: &str) -> LegacyRefusal {
    let text = js_trim(err);
    let why = if text.is_empty() {
        "no reason given".to_owned()
    } else {
        text.to_owned()
    };
    if why.to_ascii_lowercase().contains("conflict") {
        LegacyRefusal::Conflict(why)
    } else {
        LegacyRefusal::Refused(why)
    }
}

#[cfg(test)]
mod tests {
    use overlord_core::exec::FakeExec;

    use super::*;

    #[tokio::test]
    async fn withdrawing_an_absent_label_preserves_url_encoding_and_accepts_404() {
        let path = "repos/owner/repo/issues/7/labels/queue%2Ffast%20lane";
        let exec = FakeExec::new()
            .on(path, Ran::code(1).with_err("gh: Not Found (HTTP 404)"))
            .otherwise(Ran::code(1).with_err("unexpected label path"));
        let write = LegacyWrite::Cancel {
            repo: "owner/repo",
            pr: 7,
            label: "queue/fast lane",
        };

        assert_eq!(
            write.dispatch_async(&exec, &GhAuth::active()).await,
            Ok(String::new()),
        );
    }
}
