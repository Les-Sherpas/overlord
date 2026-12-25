//! GitHub transport for the existing merge policy's writes. Both runners share the command and
//! reply handling; the callers retain their policy fences and blocking or cancellable execution.
//! A command-line reply is not a receipt, proof, or authorization for a strict effect.

use overlord_core::Error;
use overlord_core::conventional::SquashMessage;
use overlord_core::exec::{Call, Exec, Ran};
use overlord_core::github::PrState;
use overlord_core::json::js_trim;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
#[cfg(test)]
use serde::Deserialize;
use serde_json::Value;

use super::authority::{self, LegacyRoute, Phase};
use super::contract::{EffectKind, LaneKey};
use crate::github_app::daemon::GhAuth;
use crate::merge::gh::call_with;
#[cfg(test)]
use crate::merge::gh::{HttpReply, http_reply};
use crate::merge::gh_rest::PullIdentity;
use crate::merge::policy::MergeMethod;
use crate::merge::slots::{Slot, event};

#[derive(Debug)]
pub(in crate::merge) enum LegacyWrite<'a> {
    #[cfg(test)]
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
    Compatibility { lane: LaneKey, revision: u64 },
}

impl LegacyPermit {
    pub(in crate::merge) fn verify_read(&self, read: Option<&PullIdentity>) -> Result<(), Error> {
        match self {
            Self::Compatibility { lane, .. }
                if read.is_none_or(|id| id.repo != lane.repo.get()) =>
            {
                Err(Error::refused(format!(
                    "legacy merge write refused: the pull request read did not prove repository {} and its PR node",
                    lane.repo.get(),
                )))
            }
            Self::Compatibility { .. } => Ok(()),
        }
    }
}

#[derive(Debug)]
struct Destination {
    pr: i64,
    head: String,
    base: String,
    node: String,
}

impl Destination {
    fn read(exec: &dyn Exec, auth: &GhAuth, lane: &LaneKey, slot: &Slot) -> Result<Self, Error> {
        let Some(pr) = slot.pr else {
            return Err(Error::refused("legacy merge write has no pull request"));
        };
        let pull = crate::merge::gh_rest::pull(
            exec,
            auth,
            &slot.repo,
            pr,
            crate::github_quota::wall_now(),
        )?;
        let Some(pull) = pull.filter(|p| {
            p.base_repo_id() == Some(lane.repo.get())
                && p.number == pr
                && !p.node_id.trim().is_empty()
                && p.base.name == slot.base
                && p.head.sha == slot.head_sha
                && p.pr_state() == PrState::Open
        }) else {
            return Err(Error::refused(format!(
                "legacy merge write refused: {repo}#{pr} did not prove repository {id}, its PR node, and the expected base/head/state",
                repo = slot.repo,
                id = lane.repo.get(),
            )));
        };
        Ok(Self {
            pr,
            head: pull.head.sha,
            base: pull.base.name,
            node: pull.node_id,
        })
    }
}

/// A prepared write carries the immutable GitHub destination and still needs a single-use reservation.
#[derive(Debug)]
pub(in crate::merge) struct PreparedLegacyWrite<'a> {
    write: LegacyWrite<'a>,
    permit: &'a LegacyPermit,
    target: Option<Destination>,
}

impl PreparedLegacyWrite<'_> {
    pub(in crate::merge) fn verify_read(&self, read: Option<&PullIdentity>) -> Result<(), Error> {
        self.permit.verify_read(read)?;
        if let Some(target) = self.target.as_ref()
            && read.is_none_or(|id| id.node != target.node)
        {
            return Err(Error::refused(
                "legacy merge write refused: GitHub's PR node changed between reads",
            ));
        }
        Ok(())
    }

    pub(in crate::merge) fn reserve(
        &self,
        db: &Db,
        slot: &Slot,
        now: f64,
    ) -> Result<LegacyReservation, Error> {
        self.reserve_effect(db, slot, now).map(LegacyReservation)
    }

    fn reserve_effect(&self, db: &Db, slot: &Slot, now: f64) -> Result<ReservedEffect, Error> {
        let (lane, revision) = match self.permit {
            LegacyPermit::Compatibility { lane, revision } => (lane, revision),
        };
        let target = self.target.as_ref().ok_or_else(|| {
            Error::refused("legacy merge write has no immutable GitHub destination")
        })?;
        let kind = self.write.kind();
        db.atomically(|| {
            let bound = authority::legacy_key(db, &slot.workspace, slot.slot_no, &slot.base)?;
            let still_compatible = authority::status(db, lane)?.is_some_and(|status| {
                status.revision == *revision
                    && matches!(
                        (&status.phase, &self.write),
                        (
                            Phase::Compatibility { route: LegacyRoute::Native },
                            LegacyWrite::Land { .. },
                        ) | (Phase::Compatibility { .. }, LegacyWrite::CloseMember { .. })
                    )
            });
            let current = crate::merge::slots::slot_of_no(db, &slot.workspace, slot.slot_no)?;
            if bound.as_ref() != Some(lane)
                || !still_compatible
                || slot.pr != Some(target.pr)
                || target.head != slot.head_sha
                || target.base != slot.base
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
            if kind == EffectKind::Land && has_work_hold(db, lane, slot, target.pr)? {
                return Err(Error::refused(
                    "merge execution refused: the pull request or a train member is held",
                ));
            }
            let effect = serde_json::to_string(&kind)?;
            let old = db.conn().query_row(
                "SELECT id,reply_value FROM merge_execution_legacy_effects
                  WHERE forge=?1 AND repo=?2 AND pr=?3 AND effect=?4
                    AND (effect='\"close_member\"' OR head=?5)
                  ORDER BY pr_node IS NULL, id DESC LIMIT 1",
                params![lane.forge.key(), lane.repo.get(), target.pr, effect, target.head],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?)),
            ).optional()?;
            if let Some((id, reply)) = old {
                if reply.is_some() && !db.conn().query_row(
                    "SELECT EXISTS(SELECT 1 FROM merge_execution_legacy_effects
                      WHERE id=?1 AND target=?2 AND workspace=?3 AND slot=?4 AND pr_node=?5 AND head=?6)",
                    params![id, lane.target.as_str(), slot.workspace, slot.slot_no, target.node, target.head],
                    |row| row.get::<_, bool>(0),
                )? {
                    return Err(Error::refused("legacy write is already acknowledged for a different slot or revision"));
                }
                return prior(id, reply);
            }
            let id = db.conn().query_row(
                "INSERT INTO merge_execution_legacy_effects
                 (forge,repo,target,workspace,slot,pr,head,effect,sent_at,pr_node)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) RETURNING id",
                params![
                    lane.forge.key(), lane.repo.get(), lane.target.as_str(), slot.workspace,
                    slot.slot_no, target.pr, slot.head_sha, effect, now, target.node,
                ],
                |row| row.get(0),
            )?;
            Ok(ReservedEffect::Send { id })
        })
    }
}

fn prior(id: i64, reply: Option<String>) -> Result<ReservedEffect, Error> {
    reply.map(|value| ReservedEffect::Replay { id, value }).ok_or_else(|| {
        Error::refused(format!(
            "legacy merge write {id} may have been sent; no acknowledgement is recorded, so it will not be sent again"
        ))
    })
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

/// A reservation is consumed even if the command's reply is lost. No permit can send it twice.
#[derive(Debug)]
pub(in crate::merge) struct LegacyReservation(ReservedEffect);

#[derive(Debug)]
enum ReservedEffect {
    Send { id: i64 },
    Replay { id: i64, value: String },
}

#[derive(Debug)]
pub(in crate::merge) struct LegacyOutcome {
    journal: Option<(i64, bool)>,
    reply: LegacyReply,
}

impl LegacyOutcome {
    fn replay(id: i64, value: String) -> Self {
        Self {
            journal: Some((id, false)),
            reply: Ok(value),
        }
    }
    pub(in crate::merge) fn record(self, db: &Db) -> Result<LegacyReply, Error> {
        if let Some((id, acknowledged)) = self.journal
            && let Ok(value) = self.reply.as_ref()
        {
            // Persist the acknowledgement before projecting to the legacy slot log. The
            // latter can be replayed independently without sending network traffic.
            db.conn().execute(
                "UPDATE merge_execution_legacy_effects SET legacy_reply=?3,reply_value=?2
                   WHERE id=?1 AND reply_value IS NULL",
                params![id, value, acknowledged],
            )?;
            project_effect(db, id)?;
        }
        Ok(self.reply)
    }
}

fn project_effect(db: &Db, id: i64) -> Result<(), Error> {
    db.atomically(|| {
         let effect = db.conn().query_row(
             "SELECT workspace,slot,effect,sent_at,reply_value
                FROM merge_execution_legacy_effects WHERE id=?1 AND reply_value IS NOT NULL AND projected=0",
             [id],
             |row| Ok((
                 row.get::<_, String>(0)?, row.get::<_, i64>(1)?,
                 row.get::<_, String>(2)?, row.get::<_, f64>(3)?, row.get::<_, String>(4)?,
             )),
         ).optional()?;
         let Some((workspace, slot, effect, at, reply)) = effect else {
             return Ok(());
         };
         // Workspace/slot removal does not erase the journal.
         let same_slot: bool = db.conn().query_row(
             "SELECT EXISTS(SELECT 1 FROM merge_execution_legacy_effects e
                JOIN merge_slot s ON s.workspace=e.workspace AND s.slot_no=e.slot AND s.pr=e.pr
                JOIN task_links l ON l.workspace=s.workspace AND l.slot_no=s.slot_no AND l.repo_id=e.repo
              WHERE e.id=?1 AND e.target='refs/heads/' || s.base)",
             [id],
             |row| row.get(0),
         )?;
         if same_slot && serde_json::from_str::<EffectKind>(&effect)? == EffectKind::Land {
             event(db, &workspace, slot, at, crate::merge::land::MERGED, &reply)?;
         }
         db.conn().execute("UPDATE merge_execution_legacy_effects SET projected=1 WHERE id=?1", [id])?;
         Ok(())
     })
}

impl<'a> LegacyWrite<'a> {
    /// Classifies the effect; the matching lane and reservation still authorize the write.
    fn kind(&self) -> EffectKind {
        match self {
            #[cfg(test)]
            Self::UpdateBranch { .. } => EffectKind::UpdateBranch,
            Self::Land { .. } => EffectKind::Land,
            Self::CloseMember { .. } => EffectKind::CloseMember,
        }
    }

    pub(in crate::merge) fn prepare(
        self,
        permit: &'a LegacyPermit,
        slot: &Slot,
        exec: &dyn Exec,
        auth: &GhAuth,
    ) -> Result<PreparedLegacyWrite<'a>, Error> {
        let target = self
            .validate(permit, slot)?
            .map(|lane| Destination::read(exec, auth, lane, slot))
            .transpose()?;
        Ok(PreparedLegacyWrite {
            write: self,
            permit,
            target,
        })
    }

    fn validate<'p>(
        &self,
        permit: &'p LegacyPermit,
        slot: &Slot,
    ) -> Result<Option<&'p LaneKey>, Error> {
        let LegacyPermit::Compatibility { lane, .. } = permit;
        let (repo, pr) = match *self {
            #[cfg(test)]
            Self::UpdateBranch { .. } => {
                return Err(Error::refused(
                    "GitHub has no documented immutable PR update-branch API with the expected PR-head guard; compatibility will not update this branch",
                ));
            }
            Self::Land { repo, pr, head, .. } if head == slot.head_sha => (repo, pr),
            Self::Land { .. } => {
                return Err(Error::refused(
                    "legacy merge write head does not match the slot",
                ));
            }
            Self::CloseMember { repo, pr, .. } => {
                (repo, i64::try_from(pr).map_err(Error::internal)?)
            }
        };
        if repo != slot.repo || Some(pr) != slot.pr {
            return Err(Error::refused(
                "legacy merge write pull request does not match the slot",
            ));
        }
        Ok(Some(lane))
    }

    #[cfg(test)]
    pub(in crate::merge) fn fixture_command(&self, auth: &GhAuth) -> Call {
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

    #[cfg(test)]
    pub(in crate::merge) fn fixture_reply(&self, ran: &Ran) -> LegacyReply {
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

impl PreparedLegacyWrite<'_> {
    pub(in crate::merge) fn dispatch(
        self,
        reservation: LegacyReservation,
        exec: &dyn Exec,
        auth: &GhAuth,
    ) -> LegacyOutcome {
        match reservation.0 {
            ReservedEffect::Send { id } => {
                let reply = self.bound_command(auth).and_then(|(command, response)| {
                    // `gh pr close --comment` comments first and only closes after that succeeds.
                    if let LegacyWrite::CloseMember { comment, .. } = self.write {
                        let node = response.node;
                        let comment = graphql(
                            auth,
                            "mutation($pr: ID!, $body: String!) { addComment(input: {subjectId: $pr, body: $body}) { subject { id } } }",
                            &[("pr", node), ("body", comment)],
                        );
                        Response { node, path: "/addComment/subject", field: ResponseField::Id }
                            .read(&exec.run(&comment))?;
                    }
                    response.read(&exec.run(&command))
                });
                LegacyOutcome {
                    journal: Some((id, true)),
                    reply,
                }
            }
            ReservedEffect::Replay { id, value } => LegacyOutcome::replay(id, value),
        }
    }

    fn bound_command<'a>(&'a self, auth: &GhAuth) -> Result<(Call, Response<'a>), LegacyRefusal> {
        let node = self
            .target
            .as_ref()
            .map(|target| target.node.as_str())
            .ok_or_else(|| {
                LegacyRefusal::Refused("legacy write has no verified GitHub PR node".to_owned())
            })?;
        let (command, path, field) = match self.write {
            LegacyWrite::Land {
                head,
                method,
                message,
                ..
            } => {
                let method = method.as_str().to_ascii_uppercase();
                let mut fields = vec![("pr", node), ("head", head), ("method", method.as_str())];
                if let Some(m) = message {
                    fields.push(("title", &m.subject));
                    if !m.body.is_empty() {
                        fields.push(("body", &m.body));
                    }
                }
                (
                    graphql(
                        auth,
                        "mutation($pr: ID!, $head: GitObjectID!, $method: PullRequestMergeMethod!, $title: String, $body: String) { mergePullRequest(input: {pullRequestId: $pr, expectedHeadOid: $head, mergeMethod: $method, commitHeadline: $title, commitBody: $body}) { pullRequest { id merged mergeCommit { oid } } } }",
                        &fields,
                    ),
                    "/mergePullRequest/pullRequest",
                    ResponseField::Merge,
                )
            }
            LegacyWrite::CloseMember { .. } => (
                graphql(
                    auth,
                    "mutation($pr: ID!) { closePullRequest(input: {pullRequestId: $pr}) { pullRequest { id closed } } }",
                    &[("pr", node)],
                ),
                "/closePullRequest/pullRequest",
                ResponseField::Closed,
            ),
            #[cfg(test)]
            LegacyWrite::UpdateBranch { .. } => {
                return Err(LegacyRefusal::Refused(
                    "no immutable update-branch command with a PR-head guard".to_owned(),
                ));
            }
        };
        Ok((command, Response { node, path, field }))
    }
}

fn graphql(auth: &GhAuth, query: &str, fields: &[(&str, &str)]) -> Call {
    let query = format!("query={query}");
    let vars: Vec<_> = fields
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    let mut args = vec!["gh", "api", "graphql", "-f", &query];
    for var in &vars {
        args.extend(["-f", var]);
    }
    call_with(&args, auth.env())
}

fn graphql_data(ran: &Ran) -> Result<Value, LegacyRefusal> {
    let parsed = serde_json::from_str::<Value>(&ran.out);
    if ran.code != 0 {
        return Err(not_done(&ran.err));
    }
    let mut reply = parsed
        .map_err(|e| LegacyRefusal::Refused(format!("malformed GitHub GraphQL reply: {e}")))?;
    if let Some(errors) = reply
        .get("errors")
        .and_then(Value::as_array)
        .filter(|e| !e.is_empty())
    {
        return Err(not_done(
            errors
                .first()
                .and_then(|e| field(e, "/message"))
                .unwrap_or("GitHub GraphQL returned errors"),
        ));
    }
    reply
        .get_mut("data")
        .filter(|data| data.is_object())
        .map(Value::take)
        .ok_or_else(|| {
            LegacyRefusal::Refused("GitHub GraphQL reply has no mutation data".to_owned())
        })
}

fn field<'a>(json: &'a Value, path: &str) -> Option<&'a str> {
    json.pointer(path)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
}

enum ResponseField {
    Id,
    Merge,
    Closed,
}

struct Response<'a> {
    node: &'a str,
    path: &'static str,
    field: ResponseField,
}

impl Response<'_> {
    fn read(self, ran: &Ran) -> LegacyReply {
        let data = graphql_data(ran)?;
        let malformed = || {
            LegacyRefusal::Refused(format!(
                "GitHub did not acknowledge the compatibility write at {}",
                self.path
            ))
        };
        let item = data.pointer(self.path).ok_or_else(malformed)?;
        if field(item, "/id") != Some(self.node) {
            return Err(malformed());
        }
        match self.field {
            ResponseField::Id => Ok(String::new()),
            ResponseField::Merge if item.get("merged").and_then(Value::as_bool) == Some(true) => {
                field(item, "/mergeCommit/oid")
                    .map(str::to_owned)
                    .ok_or_else(malformed)
            }
            ResponseField::Closed if item.get("closed").and_then(Value::as_bool) == Some(true) => {
                Ok(String::new())
            }
            ResponseField::Merge | ResponseField::Closed => Err(malformed()),
        }
    }
}

#[cfg(test)]
#[cfg(test)]
#[derive(Deserialize)]
struct MergeReply {
    sha: String,
}

/// The body of a successful `gh api --include` reply or the legacy refusal text. Preserve GitHub's
/// own words when gh read them; otherwise keep the status and the body that gh could not read.
#[cfg(test)]
fn written(ran: &Ran) -> Result<&str, LegacyRefusal> {
    match http_reply(&ran.out) {
        Some(reply) if ran.code == 0 && (200..300).contains(&reply.status) => Ok(reply.body),
        Some(reply) if !js_trim(&ran.err).contains(&format!("HTTP {}", reply.status)) => {
            Err(LegacyRefusal::Refused(unread_refusal(&reply, &ran.err)))
        }
        _ => Err(not_done(&ran.err)),
    }
}

#[cfg(test)]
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
