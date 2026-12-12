//! The workspace's one `upgrade` pin, from what the advisor saw: a newer release while nothing is armed, the countdown
//! while one is, the upgrade job's run, or the last failure. The title says which; a failure's body says why and where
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
    pub fire_ts: Option<f64>,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PinState<'a> {
    /// The installed version; `None` on a tree from before releases.
    pub installed: Option<&'a str>,
    /// The newest release, when it is newer than the installed version.
    pub newer: Option<&'a str>,
    pub open: Option<PinRow>,
    /// The newest row for `newer`: a failed or cancelled one keeps its own pin.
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
    let cancel = "overlord upgrade --cancel".to_owned();
    let place = s.job.map_or("here", UpgradeJob::place);
    if let Some(open) = &s.open {
        if let Some(requested) = open.requested_ts {
            return pin(
                None,
                Level::Low,
                &format!(
                    "Overlord upgrade to {} running {place} since {}",
                    open.target,
                    hhmm(requested)
                ),
                "",
            );
        }
        return pin(
            Some(cancel),
            Level::Medium,
            &format!(
                "Overlord upgrades itself to {} at {}",
                open.target,
                hhmm(open.fire_ts.unwrap_or(s.now))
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
    if outcome.starts_with("cancelled") {
        return pin(
            manual,
            Level::Low,
            &format!("Overlord upgrade to {newer} {outcome}, not fired"),
            "",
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
mod tests {
    use std::path::PathBuf;
    use std::sync::LazyLock;

    use super::*;

    static MAC: LazyLock<UpgradeJob> = LazyLock::new(|| UpgradeJob::Launchd {
        state: PathBuf::from("/s"),
        label: "io.spare-cycles.overlord.upgrade".into(),
    });
    static APT: LazyLock<UpgradeJob> = LazyLock::new(|| UpgradeJob::Apt {
        dir: PathBuf::from("/var/lib/overlord-upgrade"),
    });

    fn state(newer: Option<&str>, open: Option<PinRow>, last: Option<PinRow>) -> PinState<'_> {
        PinState {
            installed: Some("0.3.0"),
            newer,
            open,
            last,
            now: 0.0,
            job: Some(&MAC),
        }
    }

    fn row(requested: Option<f64>, outcome: Option<&str>) -> PinRow {
        PinRow {
            requested_ts: requested,
            target: "0.4.0".into(),
            fire_ts: Some(600.0),
            outcome: outcome.map(str::to_owned),
        }
    }

    fn text(w: &Want) -> (&str, Option<&str>) {
        match w {
            Want::Pin(p) => (p.title.as_str(), p.cmd.as_deref()),
            Want::Close => panic!("closed"),
        }
    }

    #[test]
    fn a_newer_release_offers_the_upgrade_and_none_closes_the_pin() {
        let w = pin_for(&state(Some("0.4.0"), None, None));
        assert_eq!(
            text(&w),
            (
                "Overlord 0.4.0 is released (installed 0.3.0)",
                Some("overlord upgrade --ref 0.4.0")
            )
        );
        assert_eq!(pin_for(&state(None, None, None)), Want::Close);
    }

    #[test]
    fn a_host_that_installs_releases_itself_gets_the_announcement_without_a_command() {
        let w = pin_for(&PinState {
            job: None,
            ..state(Some("0.4.0"), None, None)
        });
        assert_eq!(
            text(&w),
            ("Overlord 0.4.0 is released (installed 0.3.0)", None)
        );
    }

    #[test]
    fn the_countdown_offers_cancel_and_the_run_offers_nothing() {
        let armed = pin_for(&state(Some("0.4.0"), Some(row(None, None)), None));
        assert_eq!(text(&armed).1, Some("overlord upgrade --cancel"));
        assert!(
            text(&armed)
                .0
                .starts_with("Overlord upgrades itself to 0.4.0 at ")
        );
        let running = pin_for(&state(Some("0.4.0"), Some(row(Some(5.0), None)), None));
        assert_eq!(text(&running).1, None);
    }

    #[test]
    fn a_failure_names_why_and_the_log_and_offers_the_retry() {
        let w = pin_for(&state(
            Some("0.4.0"),
            None,
            Some(row(Some(5.0), Some("failed: exit 1"))),
        ));
        assert_eq!(
            text(&w),
            (
                "Overlord upgrade to 0.4.0 failed on the Mac",
                Some("overlord upgrade --ref 0.4.0")
            )
        );
        let Want::Pin(p) = &w else { panic!("closed") };
        assert_eq!(p.text, "exit 1\n\nLog: `/s/logs/upgrade.log`");
    }

    #[test]
    fn an_apt_server_names_itself_and_its_units_log_and_offers_the_retry() {
        let failed = Some(row(Some(5.0), Some("failed: exit 100")));
        let w = pin_for(&PinState {
            job: Some(&APT),
            ..state(Some("0.4.0"), None, failed)
        });
        assert_eq!(
            text(&w),
            (
                "Overlord upgrade to 0.4.0 failed on the server",
                Some("overlord upgrade --ref 0.4.0")
            )
        );
        let Want::Pin(p) = &w else { panic!("closed") };
        assert_eq!(
            p.text,
            "exit 100\n\nLog: `/var/lib/overlord-upgrade/upgrade.log`"
        );
        let running = pin_for(&PinState {
            job: Some(&APT),
            ..state(Some("0.4.0"), Some(row(Some(5.0), None)), None)
        });
        assert!(
            text(&running)
                .0
                .starts_with("Overlord upgrade to 0.4.0 running on the server since "),
            "{}",
            text(&running).0
        );
    }
}
