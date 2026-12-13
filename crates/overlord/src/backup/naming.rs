//! Archive names and retention, `overlord-<UTC stamp>.tar.gz.age`, the newest hourlies and
//! dailies kept.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::LazyLock;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp};
use overlord_core::compare::compare_strings;
use regex::Regex;

use super::Failure;

/// The most hourlies kept: the last two days, whatever `backup.keep` says.
pub const KEEP_HOURLY: usize = 48;

/// The newest hourlies kept, and the newest daily of each of this many UTC days, from `backup.keep`
/// (`overlordd.json`, a whole number of seconds, 30 d by default: 48 hourlies and 30 dailies).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    pub hourly: usize,
    pub daily: usize,
}

impl Retention {
    /// `backup.keep` in seconds: the hourlies it covers, at most [`KEEP_HOURLY`], and the days it covers; at least
    /// one of each, so a small value never prunes every archive.
    pub fn of(seconds: i64) -> Retention {
        let hours = usize::try_from(seconds / 3600).unwrap_or(usize::MAX);
        let days = usize::try_from(seconds / 86_400).unwrap_or(usize::MAX);
        Retention {
            hourly: hours.clamp(1, KEEP_HOURLY),
            daily: days.max(1),
        }
    }
}
pub const PREFIX: &str = "overlord-";
pub const SUFFIX: &str = ".tar.gz.age";

static STAMP: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^(\d{4})(\d\d)(\d\d)T(\d\d)(\d\d)(\d\d)Z$").ok());

/// `20260120T080000Z`, UTC, as the archive name carries it; JS's `NaN` fields when no `Date` holds the instant.
pub fn stamp(now: f64) -> String {
    SignedDuration::try_from_secs_f64(now.floor())
        .ok()
        .and_then(|d| Timestamp::from_duration(d).ok())
        .map_or_else(
            || "NaNNaNNaNTNaNNaNNaNZ".to_owned(),
            |t| t.strftime("%Y%m%dT%H%M%SZ").to_string(),
        )
}

/// The UTC instant an archive name carries; fields past their range roll over, as `Date.UTC` does.
pub fn stamp_of(name: &str) -> Result<Timestamp, Failure> {
    let refuse = || Failure::Backup(format!("not an archive name: {name}"));
    let middle = name
        .get(PREFIX.len()..name.len().saturating_sub(SUFFIX.len()))
        .unwrap_or("");
    let caps = STAMP
        .as_ref()
        .and_then(|re| re.captures(middle))
        .ok_or_else(refuse)?;
    let field = |i: usize| -> Result<i64, Failure> {
        caps.get(i)
            .and_then(|m| m.as_str().parse::<i64>().ok())
            .ok_or_else(refuse)
    };
    // `Date.UTC` reads a year 0..=99 as 1900 + year.
    let year = field(1).map(|y| if y <= 99 { 1900 + y } else { y })?;
    let year = i16::try_from(year).map_err(|_| refuse())?;
    let (months, days) = (field(2)? - 1, field(3)? - 1);
    let (hours, minutes, seconds) = (field(4)?, field(5)?, field(6)?);
    let span = Span::new()
        .try_months(months)
        .and_then(|s| s.try_days(days))
        .and_then(|s| s.try_hours(hours))
        .and_then(|s| s.try_minutes(minutes))
        .and_then(|s| s.try_seconds(seconds))
        .map_err(|_| refuse())?;
    Date::new(year, 1, 1)
        .and_then(|jan1| jan1.at(0, 0, 0, 0).checked_add(span))
        .and_then(|at| TimeZone::UTC.to_timestamp(at))
        .map_err(|_| refuse())
}

/// Newest first: plain string order, reversed (TS `newestFirst`).
pub fn newest_first(a: &str, b: &str) -> Ordering {
    compare_strings(b, a)
}

/// Archive names outside `keep`: the newest hourlies, plus the newest of each of the daily's UTC days. A name that
/// only looks like an archive, its stamp unreadable, is neither kept nor pruned.
pub fn to_prune(names: &[String], keep: Retention) -> Vec<String> {
    let mut snaps: Vec<(&String, Timestamp)> = names
        .iter()
        .filter(|n| n.starts_with(PREFIX) && n.ends_with(SUFFIX))
        .filter_map(|n| stamp_of(n).ok().map(|at| (n, at)))
        .collect();
    snaps.sort_by(|a, b| newest_first(a.0, b.0));
    let mut kept: HashSet<&str> = snaps
        .iter()
        .take(keep.hourly)
        .map(|(n, _)| n.as_str())
        .collect();
    let mut days: Vec<String> = Vec::new();
    for (name, at) in &snaps {
        let day = at.strftime("%Y-%m-%d").to_string();
        if !days.contains(&day) {
            days.push(day);
            if days.len() <= keep.daily {
                kept.insert(name.as_str());
            }
        }
    }
    snaps
        .into_iter()
        .filter(|(n, _)| !kept.contains(n.as_str()))
        .map(|(n, _)| n.clone())
        .collect()
}
