//! The host's one `upgrade` alert ([`ALERT_KEY`]), from what the advisor saw: a newer release, the upgrade job's run,
//! or the last failure. The `what` says which; a failure's `why` says why and where its log is, and the `why` always
//! ends on the one command to run next when this host's upgrade job takes one. None once the installed version is the
//! newest: the alert clears.

use overlord_core::state::hhmm;

use super::queue::UpgradeJob;
use crate::clip::clip_chars;
use crate::store::host_alerts::{WHAT_MAX, WHY_MAX};

/// The host alert of the upgrade, on every workspace's panel.
pub const ALERT_KEY: &str = "upgrade";

/// The row fields the alert reads, from `upgrades`.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertRow {
    pub requested_ts: Option<f64>,
    pub target: String,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AlertState<'a> {
    /// The installed version; `None` on a tree from before releases.
    pub installed: Option<&'a str>,
    /// The newest release, when it is newer than the installed version.
    pub newer: Option<&'a str>,
    pub open: Option<AlertRow>,
    /// The newest row for `newer`: a failed one keeps its own alert.
    pub last: Option<AlertRow>,
    pub now: f64,
    /// The upgrade job, whose place and log a run's and a failure's alert name; `None` where none installs releases
    /// (the container image, a host's own install): no `overlord upgrade` command is offered.
    pub job: Option<&'a UpgradeJob>,
}

/// What the alert should say, as (`what`, `why`); none when it clears.
pub fn alert_for(s: &AlertState<'_>) -> Option<(String, String)> {
    let place = s.job.map_or("here", UpgradeJob::place);
    if let Some(open) = &s.open {
        return Some(said(
            &format!(
                "Overlord upgrade to {} running {place} since {}",
                open.target,
                hhmm(open.requested_ts.unwrap_or(s.now))
            ),
            "",
            None,
        ));
    }
    let newer = s.newer?;
    let manual = s.job.map(|_| format!("overlord upgrade --ref {newer}"));
    let since = s.installed.unwrap_or("an unversioned install");
    let outcome = s
        .last
        .as_ref()
        .and_then(|l| l.outcome.as_deref())
        .unwrap_or("");
    if outcome.starts_with("failed") {
        let why = outcome.strip_prefix("failed: ").unwrap_or(outcome);
        let log = s
            .job
            .map_or_else(String::new, |j| j.log().to_string_lossy().into_owned());
        return Some(said(
            &format!("Overlord upgrade to {newer} failed {place}"),
            &format!("{why}. Log: `{log}`."),
            manual.as_deref(),
        ));
    }
    Some(said(
        &format!("Overlord {newer} is released (installed {since})"),
        "",
        manual.as_deref(),
    ))
}

/// `what` and `why` within the alert's lengths, `cmd` closing the why whole: the cut falls on the reason, never on the
/// command.
fn said(what: &str, why: &str, cmd: Option<&str>) -> (String, String) {
    let run = cmd.map_or_else(String::new, |cmd| format!("Run `{cmd}`."));
    let room = WHY_MAX.saturating_sub(run.chars().count() + 1);
    let why = [clip_chars(why, room), run]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (clip_chars(what, WHAT_MAX), why)
}
