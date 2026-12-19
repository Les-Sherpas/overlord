//! The workspace's one `upgrade` pin, from what the advisor saw: a newer release, the upgrade job's run, or the last
//! failure. The title says which; a failure's body says why and where
//! its log is. The body never runs past `NOTE_MAX`, and the command is always the one thing to do next.

use overlord_core::json::slice_utf16;
use overlord_core::levels::Level;
use overlord_core::state::hhmm;

use super::queue::UpgradeJob;
use crate::pins::{NOTE_MAX, PinInput, fit_title};

/// The row fields the pin reads, from `upgrades`.
#[derive(Debug, Clone, PartialEq)]
pub struct PinRow {
    pub requested_ts: Option<f64>,
    pub target: String,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PinState<'a> {
    /// The installed version; `None` on a tree from before releases.
    pub installed: Option<&'a str>,
    /// The newest release, when it is newer than the installed version.
    pub newer: Option<&'a str>,
    pub open: Option<PinRow>,
    /// The newest row for `newer`: a failed one keeps its own pin.
    pub last: Option<PinRow>,
    pub now: f64,
    /// The upgrade job, whose place and log a run's and a failure's pin name; `None` where none installs releases
    /// (the container image, a host's own install): no `overlord upgrade` command is offered.
    pub job: Option<&'a UpgradeJob>,
}

/// What the pin should be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Want {
    Close,
    Pin(PinInput),
}

fn pin(cmd: Option<String>, level: Level, title: &str, text: &str) -> Want {
    Want::Pin(PinInput {
        title: fit_title(title, "Overlord upgrade"),
        text: slice_utf16(text, NOTE_MAX).to_owned(),
        links: Vec::new(),
        cmd,
        level,
        until: None,
        expires_in: None,
        doc: None,
    })
}

/// The `upgrade` pin for this state.
pub fn pin_for(s: &PinState<'_>) -> Want {
    let place = s.job.map_or("here", UpgradeJob::place);
    if let Some(open) = &s.open {
        return pin(
            None,
            Level::Low,
            &format!(
                "Overlord upgrade to {} running {place} since {}",
                open.target,
                hhmm(open.requested_ts.unwrap_or(s.now))
            ),
            "",
        );
    }
    let Some(newer) = s.newer else {
        return Want::Close;
    };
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
        return pin(
            manual,
            Level::Medium,
            &format!("Overlord upgrade to {newer} failed {place}"),
            &format!("{why}\n\nLog: `{log}`"),
        );
    }
    pin(
        manual,
        Level::Low,
        &format!("Overlord {newer} is released (installed {since})"),
        "",
    )
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {}
