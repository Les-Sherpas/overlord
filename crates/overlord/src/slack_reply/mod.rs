//! Slack's direct event-backed wait. Only validated IDs, exact timestamps and installation metadata enter a card.

mod socket;
mod source;
mod web;

pub(crate) use source::{SlackReplyLoop, preflight};

use std::fmt;
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_db::Db;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::idleness::records::{WaitSettlement, settle_wait};
use crate::notice::{Notice, OVERLORD};
use crate::store::blockers::{self, BlockerRow, WaitGeneration};

pub(crate) const CASE: &str = "slack-reply";
pub(crate) const WORKSPACE_SETTING: &str = "OVERLORD_SLACK_REPLY_WORKSPACE";
pub(crate) const APP_SETTING: &str = "OVERLORD_SLACK_REPLY_APP_ID";
pub(crate) const EVENTS_SETTING: &str = "OVERLORD_SLACK_REPLY_EVENTS";
pub(crate) const TARGET_HELP: &str = "Slack IDs `workspace/channel/sender/after[/thread-root]`: `after` and `thread-root` are Slack message timestamps. Omit the thread only for a 1:1 DM";
const REPLY_ARRIVED: &str = "Slack reply arrived";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct SlackTs(u64);

impl SlackTs {
    fn parse(text: &str) -> Option<Self> {
        let (seconds, micros) = text.split_once('.')?;
        if !(10..=12).contains(&seconds.len())
            || seconds.starts_with('0')
            || micros.len() != 6
            || !text.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        {
            return None;
        }
        Some(Self(
            seconds.parse::<u64>().ok()?.checked_mul(1_000_000)? + micros.parse::<u64>().ok()?,
        ))
    }

    fn at(seconds: f64) -> Result<Self, Error> {
        Duration::try_from_secs_f64(seconds)
            .ok()
            .and_then(|d| d.as_micros().try_into().ok())
            .map(Self)
            .ok_or_else(|| Error::internal("Slack reply wait: invalid clock timestamp"))
    }
}

impl fmt::Display for SlackTs {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}.{:06}", self.0 / 1_000_000, self.0 % 1_000_000)
    }
}

fn slack_id(value: &str, prefixes: &[u8]) -> bool {
    (3..=32).contains(&value.len())
        && value
            .as_bytes()
            .first()
            .is_some_and(|b| prefixes.contains(b))
        && value
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Target {
    team: String,
    channel: String,
    sender: String,
    after: SlackTs,
    thread: Option<SlackTs>,
}

impl Target {
    fn parse(input: &str) -> Option<Self> {
        let mut parts = input.split('/');
        let (team, channel, sender) = (parts.next()?, parts.next()?, parts.next()?);
        let after = SlackTs::parse(parts.next()?)?;
        let thread = match parts.next() {
            Some(root) => Some(SlackTs::parse(root)?),
            None => None,
        };
        if !slack_id(team, b"T")
            || !slack_id(channel, b"CGD")
            || !slack_id(sender, b"UW")
            || thread.is_some_and(|root| root > after)
            || parts.next().is_some()
        {
            return None;
        }
        Some(Self {
            team: team.to_owned(),
            channel: channel.to_owned(),
            sender: sender.to_owned(),
            after,
            thread,
        })
    }
}

pub(crate) fn check_target(input: &str, now: f64) -> Result<&str, Error> {
    let target = Target::parse(input)
        .ok_or_else(|| Error::refused(format!("`slack-reply` needs {TARGET_HELP}")))?;
    if target.after > SlackTs::at(now)? {
        return Err(Error::refused(
            "`slack-reply` start boundary cannot be in the future",
        ));
    }
    Ok(input)
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum ChannelKind {
    Channel,
    Group,
    Im,
    Mpim,
}

impl ChannelKind {
    fn from_wire(value: &str) -> Option<Self> {
        match value {
            "channel" => Some(Self::Channel),
            "group" => Some(Self::Group),
            "im" => Some(Self::Im),
            "mpim" => Some(Self::Mpim),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    team: String,
    user: String,
    bot: bool,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    subtype: Option<&'a str>,
    user: Option<&'a str>,
    ts: Option<&'a str>,
    thread_ts: Option<&'a str>,
    channel: Option<&'a str>,
    channel_type: Option<&'a str>,
    edited: Option<IgnoredAny>,
    bot_id: Option<IgnoredAny>,
    bot_profile: Option<IgnoredAny>,
    app_id: Option<IgnoredAny>,
    hidden: Option<bool>,
    deleted_ts: Option<IgnoredAny>,
}

impl Message<'_> {
    fn matches(&self, target: &Target, identity: &Identity) -> bool {
        let Some(ts) = self.ts.and_then(SlackTs::parse) else {
            return false;
        };
        let thread = self.thread_ts.and_then(SlackTs::parse);
        self.kind == Some("message")
            && self.user == Some(target.sender.as_str())
            && self.user != Some(identity.user.as_str())
            && self.edited.is_none()
            && self.deleted_ts.is_none()
            && self.bot_id.is_none()
            && self.bot_profile.is_none()
            && self.app_id.is_none()
            && self.hidden != Some(true)
            && matches!(self.subtype, None | Some("thread_broadcast" | "file_share"))
            && ts > target.after
            && match target.thread {
                Some(root) => thread == Some(root) && ts > root,
                // Slack history puts thread_ts == ts on a top-level message once it gains replies.
                None => self.thread_ts.is_none() || thread == Some(ts),
            }
    }
}

#[derive(Deserialize)]
struct Authorization<'a> {
    team_id: Option<&'a str>,
    user_id: &'a str,
    is_bot: bool,
    is_enterprise_install: bool,
}

#[derive(Deserialize)]
struct Callback<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    team_id: &'a str,
    api_app_id: &'a str,
    #[serde(default, borrow)]
    authorizations: Vec<Authorization<'a>>,
    #[serde(borrow)]
    event: Option<Message<'a>>,
}

struct Observed<'a> {
    message: Message<'a>,
    channel: &'a str,
    kind: ChannelKind,
}

enum Inbound<'a> {
    Observed(Observed<'a>),
    RateLimited,
    UnverifiedGrant,
}

impl<'a> Callback<'a> {
    fn from_source(
        raw: &'a str,
        app: &str,
        identity: &Identity,
        subscriptions: &[ChannelKind],
    ) -> Option<Inbound<'a>> {
        let event: Self = serde_json::from_str(raw).ok()?;
        if event.api_app_id != app || event.team_id != identity.team {
            return None;
        }
        if event.kind == "app_rate_limited" {
            return Some(Inbound::RateLimited);
        }
        let message = event.event?;
        if event.kind != "event_callback" || message.kind != Some("message") {
            return None;
        }
        // Slack may report just one of several authorizations. A dedicated installation may only report ours;
        // never infer that our installation also saw the conversation from another principal's grant.
        if event.authorizations.is_empty()
            || !event.authorizations.iter().all(|grant| {
                grant.team_id == Some(identity.team.as_str())
                    && grant.user_id == identity.user
                    && grant.is_bot == identity.bot
                    && !grant.is_enterprise_install
            })
        {
            return Some(Inbound::UnverifiedGrant);
        }
        let channel = message.channel.filter(|id| slack_id(id, b"CGD"))?;
        let kind = ChannelKind::from_wire(message.channel_type?)?;
        if !subscriptions.contains(&kind) {
            return None;
        }
        Some(Inbound::Observed(Observed {
            message,
            channel,
            kind,
        }))
    }
}

/// Durable evidence that a live app callback exposed this conversation to the read principal at admission.
/// A reconfigured app, token owner, subscription, or workspace cannot inherit it.
#[derive(Debug, Serialize, Deserialize)]
struct Watched {
    target: Target,
    app: String,
    identity: Identity,
    kind: ChannelKind,
}

/// The sole safe timing boundary Atlas exposes from a recorded watch. No conversation or installation identity.
pub(crate) fn recorded_watch_after(raw: &str) -> Option<String> {
    let micros = i64::try_from(Watched::parse(raw)?.target.after.0).ok()?;
    Some(jiff::Timestamp::from_microsecond(micros).ok()?.to_string())
}

impl Watched {
    fn parse(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok()
    }

    fn from_row(row: &BlockerRow) -> Result<Self, Error> {
        row.target
            .as_deref()
            .and_then(Self::parse)
            .ok_or_else(|| Error::internal("invalid stored Slack reply target"))
    }

    fn same_source(&self, app: &str, identity: &Identity) -> bool {
        self.app == app && self.identity == *identity && self.target.team == identity.team
    }
}

fn settle(
    db: &Db,
    workspace: &str,
    row: &BlockerRow,
    generation: &WaitGeneration,
    clock: &dyn Clock,
) -> Result<bool, Error> {
    let subject = format!("B{} wait-slack-reply ended: {REPLY_ARRIVED}", row.id);
    let notice = Notice {
        tag: &row.slug,
        subject: &subject,
        from: OVERLORD,
        body: "A matching human reply was observed in Slack. This does not confirm the requested operation succeeded.",
    };
    Ok(matches!(
        settle_wait(
            db,
            workspace,
            row,
            generation,
            REPLY_ARRIVED,
            &notice,
            clock,
            clock.now()
        )?,
        WaitSettlement::Cleared
    ))
}

/// Call before ACK; the exact B's terminal update and wake decision use the native wait transaction. A retry or a
/// concurrent history result can never enqueue the same B again, and a manual clear wins the same CAS.
fn observe(
    db: &Db,
    workspace: &str,
    app: &str,
    identity: &Identity,
    event: &Observed<'_>,
    clock: &dyn Clock,
) -> Result<(), Error> {
    for row in blockers::open_named_waits(db, workspace, CASE)? {
        let watched = Watched::from_row(&row)?;
        if !watched.same_source(app, identity)
            || watched.target.channel != event.channel
            || watched.kind != event.kind
            || !event.message.matches(&watched.target, identity)
        {
            continue;
        }
        if let Some(generation) = blockers::wait_generation(db, workspace, &row.slug)? {
            settle(db, workspace, &row, &generation, clock)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
