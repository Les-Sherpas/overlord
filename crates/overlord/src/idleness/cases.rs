//! The named cases a `wait` card can hold (spec "Named 2c cases"), and the syntax checks every verb shares: targets,
//! datetimes, windows, probe fields. Nothing here reads the network or the database.

use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::ZonedDateTime;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use overlord_core::Error;
use regex::Regex;

/// A named case. The `blockers.name` column holds [`Case::name`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Case {
    PrChecksDone,
    TrunkChecksDone,
    RunDone,
    PrMerged,
    OutsidePrMerged,
    NodeOnline,
    OverlordLive,
    DatetimeReached,
    WindowOpened,
    /// A fixed delay elapses ([`TIMEOUT_MIN_SECONDS`] to [`TIMEOUT_MAX_SECONDS`]), then the holder is woken to look again:
    /// the wait of a ticket session that has nothing it can watch. Its target is the delay (`30m`), its `next_ts` when it
    /// elapses.
    Timeout,
    /// The holder's own omp work settles: no sub-agent (omp `task` child) of its session runs and omp reports no
    /// background job pending (`get_state.hasPendingAsyncWork`).
    LocalJobsDone,
    /// An exact, authorized Slack message observation, not a scheduled read.
    SlackReply,
    Probe(String),
}

/// What kind of proof ends a case; the settling code is grouped the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Ci,
    Merge,
    Infra,
    Time,
    /// The holder session's own omp state.
    Session,
    Event,
    Probe,
}

/// Whether a case takes a `--target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetRule {
    Required,
    Optional,
    None,
}

/// Prefix of a probe case's stored name.
const PROBE_PREFIX: &str = "probe:";

impl Case {
    /// The built-in names without `wait-`, in the spec's table order.
    pub const BUILT_IN: [&'static str; 12] = [
        "pr-checks-done",
        "trunk-checks-done",
        "run-done",
        "pr-merged",
        "outside-pr-merged",
        "node-online",
        "overlord-live",
        "datetime-reached",
        "window-opened",
        "timeout",
        "local-jobs-done",
        crate::slack_reply::CASE,
    ];

    /// `pr-checks-done` is [`Case::PrChecksDone`]; `probe:<name>` is [`Case::Probe`]. Anything else is refused,
    /// naming the built-in cases.
    pub fn parse(name: &str) -> Result<Case, Error> {
        if let Some(probe) = name.strip_prefix(PROBE_PREFIX) {
            return if probe.is_empty() {
                Err(Error::refused(
                    "`probe:` needs the probe's name after the colon: `probe:<name>`".to_owned(),
                ))
            } else {
                Ok(Case::Probe(probe.to_owned()))
            };
        }
        Ok(match name {
            "pr-checks-done" => Case::PrChecksDone,
            "trunk-checks-done" => Case::TrunkChecksDone,
            "run-done" => Case::RunDone,
            "pr-merged" => Case::PrMerged,
            "outside-pr-merged" => Case::OutsidePrMerged,
            "node-online" => Case::NodeOnline,
            "overlord-live" => Case::OverlordLive,
            "datetime-reached" => Case::DatetimeReached,
            "window-opened" => Case::WindowOpened,
            "timeout" => Case::Timeout,
            "local-jobs-done" => Case::LocalJobsDone,
            crate::slack_reply::CASE => Case::SlackReply,
            other => {
                return Err(Error::refused(format!(
                    "no wait case `{other}`: the cases are {}, or `probe:<name>` for your own check",
                    Case::BUILT_IN.join(", ")
                )));
            }
        })
    }

    /// The `blockers.name` value: `pr-checks-done`, `probe:<name>`.
    pub fn name(&self) -> String {
        match self {
            Case::PrChecksDone => "pr-checks-done".to_owned(),
            Case::TrunkChecksDone => "trunk-checks-done".to_owned(),
            Case::RunDone => "run-done".to_owned(),
            Case::PrMerged => "pr-merged".to_owned(),
            Case::OutsidePrMerged => "outside-pr-merged".to_owned(),
            Case::NodeOnline => "node-online".to_owned(),
            Case::OverlordLive => "overlord-live".to_owned(),
            Case::DatetimeReached => "datetime-reached".to_owned(),
            Case::WindowOpened => "window-opened".to_owned(),
            Case::Timeout => "timeout".to_owned(),
            Case::LocalJobsDone => "local-jobs-done".to_owned(),
            Case::SlackReply => crate::slack_reply::CASE.to_owned(),
            Case::Probe(name) => format!("{PROBE_PREFIX}{name}"),
        }
    }

    /// The slug the user reads: `wait-pr-checks-done`, `wait-<probe name>`.
    pub fn slug(&self) -> String {
        match self {
            Case::Probe(name) => format!("wait-{name}"),
            other => format!("wait-{}", other.name()),
        }
    }

    pub fn family(&self) -> Family {
        match self {
            Case::PrChecksDone | Case::TrunkChecksDone | Case::RunDone => Family::Ci,
            Case::PrMerged | Case::OutsidePrMerged => Family::Merge,
            Case::NodeOnline | Case::OverlordLive => Family::Infra,
            Case::DatetimeReached | Case::WindowOpened | Case::Timeout => Family::Time,
            Case::LocalJobsDone => Family::Session,
            Case::SlackReply => Family::Event,
            Case::Probe(_) => Family::Probe,
        }
    }

    /// Whether a card of this case requires a non-null `next_ts` to ever wake: time-based waits (`datetime-reached`,
    /// `window-opened`, `timeout`) carry their wake moment in `next_ts`, and runnable probes carry their next poll
    /// time in `next_ts`.
    pub fn requires_next_ts(&self) -> bool {
        matches!(
            self,
            Case::DatetimeReached | Case::WindowOpened | Case::Timeout | Case::Probe(_)
        )
    }

    /// Whether this case's wake comes from an external event or clock rather than a fact the blockers engine polls on
    /// every round.
    pub fn is_scheduled_future(&self) -> bool {
        matches!(
            self,
            Case::DatetimeReached | Case::WindowOpened | Case::Timeout
        )
    }

    pub fn target_rule(&self) -> TargetRule {
        match self {
            Case::PrChecksDone => TargetRule::Optional,
            Case::TrunkChecksDone
            | Case::RunDone
            | Case::OutsidePrMerged
            | Case::NodeOnline
            | Case::OverlordLive
            | Case::DatetimeReached
            | Case::WindowOpened
            | Case::SlackReply
            | Case::Timeout => TargetRule::Required,
            // The verb fills the target itself: the pid of the omp child the jobs run in.
            Case::PrMerged | Case::LocalJobsDone | Case::Probe(_) => TargetRule::None,
        }
    }

    /// What `--target` is, for a refusal that has to say what to give.
    fn target_help(&self) -> &'static str {
        match self {
            Case::PrChecksDone | Case::TrunkChecksDone | Case::OutsidePrMerged => {
                "a pull request URL (https://github.com/<owner>/<repo>/pull/<n>)"
            }
            Case::RunDone => {
                "a GitHub Actions run URL (https://github.com/<owner>/<repo>/actions/runs/<id>)"
            }
            Case::NodeOnline => "a node's name",
            Case::OverlordLive => "an Overlord commit sha (7 to 40 hex digits)",
            Case::DatetimeReached => "an ISO 8601 time with an offset, e.g. 2026-12-22T09:00+01:00",
            Case::Timeout => "a delay from 10m to 60m (or 1h), like 30m",
            Case::SlackReply => crate::slack_reply::TARGET_HELP,
            Case::WindowOpened => {
                "a window: 2026-12-20T02:00+01:00/2026-12-20T04:00+01:00, or Mon-Thu 09:00-17:00 Europe/Paris"
            }
            Case::PrMerged | Case::LocalJobsDone | Case::Probe(_) => "nothing",
        }
    }
}

static PR_URL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^https://github\.com/([^/\s]+)/([^/\s#?]+)/pull/(\d+)(?:[/#?]\S*)?$").ok()
});
static RUN_URL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^https://github\.com/([^/\s]+)/([^/\s#?]+)/actions/runs/(\d+)(?:[/#?]\S*)?$").ok()
});

/// `base` as `https://github.com/<o>/<r>/<kind>/<n>`, the number without leading zeros; none when it is not that shape.
fn canonical(re: &LazyLock<Option<Regex>>, kind: &str, text: &str) -> Option<String> {
    let caps = re.as_ref()?.captures(text)?;
    let n: u64 = caps.get(3)?.as_str().parse().ok()?;
    Some(format!(
        "https://github.com/{}/{}/{kind}/{n}",
        caps.get(1)?.as_str(),
        caps.get(2)?.as_str()
    ))
}

/// Check the syntax of a case's `target` and return it as stored (a URL canonical, a sha lowercase). No network and no
/// database: whether the PR, run or node exists is the verb's own check.
pub fn check_target(case: &Case, target: Option<&str>, now: f64) -> Result<Option<String>, Error> {
    let target = target.map(str::trim).filter(|t| !t.is_empty());
    let rule = case.target_rule();
    let refuse = |why: &str| {
        Error::refused(format!(
            "{} {why}: --target is {}",
            case.slug(),
            case.target_help()
        ))
    };
    let Some(target) = target else {
        return match rule {
            TargetRule::Required => Err(refuse("needs a --target")),
            TargetRule::Optional | TargetRule::None => Ok(None),
        };
    };
    if rule == TargetRule::None {
        return Err(Error::refused(format!(
            "{} takes no --target: drop it",
            case.slug()
        )));
    }
    let stored = match case {
        Case::PrChecksDone | Case::TrunkChecksDone | Case::OutsidePrMerged => {
            canonical(&PR_URL, "pull", target)
                .ok_or_else(|| refuse("got a target that is no pull request URL"))?
        }
        Case::RunDone => canonical(&RUN_URL, "actions/runs", target)
            .ok_or_else(|| refuse("got a target that is no Actions run URL"))?,
        Case::NodeOnline => target.to_owned(),
        Case::OverlordLive => {
            if !super::readers::is_sha(target) {
                return Err(refuse("got a target that is no commit sha"));
            }
            target.to_ascii_lowercase()
        }
        Case::DatetimeReached => {
            if parse_datetime(target)? <= now {
                return Err(refuse("got a moment already past: a past time never waits"));
            }
            target.to_owned()
        }
        Case::WindowOpened => {
            if parse_window(target)?.next(now).is_none() {
                return Err(refuse("got a window that has already closed"));
            }
            target.to_owned()
        }
        Case::Timeout => format!("{}m", parse_timeout(target)? / 60),
        Case::SlackReply => crate::slack_reply::check_target(target, now)?.to_owned(),
        Case::PrMerged | Case::LocalJobsDone | Case::Probe(_) => {
            return Ok(None);
        }
    };
    Ok(Some(stored))
}

/// An ISO 8601 time with an offset (`2026-12-22T09:00+01:00`) or a zone (`2026-12-22T09:00[Europe/Paris]`), as unix
/// seconds. A time with neither is refused: which clock it means is the point.
pub fn parse_datetime(text: &str) -> Result<f64, Error> {
    let text = text.trim();
    let moment = text
        .parse::<ZonedDateTime>()
        .map(|z| z.timestamp())
        .or_else(|_| text.parse::<Timestamp>())
        .map_err(|_| {
            Error::refused(format!(
                "`{text}` is no ISO 8601 time with an offset or zone: write 2026-12-22T09:00+01:00 or 2026-12-22T09:00[Europe/Paris]"
            ))
        })?;
    Ok(seconds(moment))
}

fn seconds(t: Timestamp) -> f64 {
    t.as_duration().as_secs_f64().floor()
}

/// A window a wait ends at the opening of.
#[derive(Debug, Clone, PartialEq)]
pub enum Window {
    Once {
        open: f64,
        close: f64,
    },
    /// Every listed day (`days[0]` is Monday), from `open` to `close` on the wall clock of `zone`.
    Weekly {
        days: [bool; 7],
        open: Time,
        close: Time,
        zone: String,
    },
}

const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

fn day_index(name: &str) -> Option<usize> {
    let lower = name.to_ascii_lowercase();
    DAY_NAMES.iter().position(|d| lower.starts_with(d))
}

/// `Mon`, `Mon-Thu` (a range may wrap: `Sat-Mon`) or a comma list of those.
fn parse_days(text: &str) -> Option<[bool; 7]> {
    let mut days = [false; 7];
    for part in text.split(',') {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (day_index(a)?, day_index(b)?);
                let mut d = a;
                loop {
                    *days.get_mut(d)? = true;
                    if d == b {
                        break;
                    }
                    d = (d + 1) % 7;
                }
            }
            None => *days.get_mut(day_index(part)?)? = true,
        }
    }
    Some(days)
}

/// `text` split at its first `/` outside `[...]`.
fn split_outside_brackets(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0_u32;
    for (i, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            '/' if depth == 0 => {
                let (a, b) = text.split_at(i);
                return Some((a, b.strip_prefix('/')?));
            }
            _ => {}
        }
    }
    None
}

/// A one-time window `<time>/<time>`, or a weekly one: `Mon-Thu 09:00-17:00 Europe/Paris`.
pub fn parse_window(text: &str) -> Result<Window, Error> {
    let text = text.trim();
    let bad = |why: &str| {
        Error::refused(format!(
            "`{text}` is no window ({why}): write 2026-12-20T02:00+01:00/2026-12-20T04:00+01:00, or Mon-Thu 09:00-17:00 Europe/Paris"
        ))
    };
    // A one-time window starts with a date; a weekly one with day names, and its zone holds a `/` too. The split is
    // the first `/` outside a `[Zone/Name]` suffix.
    let once = text
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| split_outside_brackets(text))
        .flatten();
    if let Some((a, b)) = once {
        let (open, close) = (parse_datetime(a)?, parse_datetime(b)?);
        if close <= open {
            return Err(bad("it closes before it opens"));
        }
        return Ok(Window::Once { open, close });
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let [days, hours, zone] = words.as_slice() else {
        return Err(bad("expected days, hours and a time zone"));
    };
    let days = parse_days(days).ok_or_else(|| bad("the days are Mon, Mon-Thu or Mon,Wed"))?;
    let (open, close) = hours
        .split_once('-')
        .ok_or_else(|| bad("the hours are 09:00-17:00"))?;
    let open: Time = open.parse().map_err(|_| bad("the hours are 09:00-17:00"))?;
    let close: Time = close
        .parse()
        .map_err(|_| bad("the hours are 09:00-17:00"))?;
    if close <= open {
        return Err(bad(
            "it closes before it opens; split an overnight window in two",
        ));
    }
    TimeZone::get(zone).map_err(|_| bad(&format!("no time zone {zone}")))?;
    Ok(Window::Weekly {
        days,
        open,
        close,
        zone: (*zone).to_owned(),
    })
}

impl Window {
    /// The first `(open, close)`, unix seconds, whose close is after `now`: a window in progress is returned too, its
    /// open already past. `None` once a one-time window has closed.
    pub fn next(&self, now: f64) -> Option<(f64, f64)> {
        match self {
            Window::Once { open, close } => (*close > now).then_some((*open, *close)),
            Window::Weekly {
                days,
                open,
                close,
                zone,
            } => {
                let tz = TimeZone::get(zone).ok()?;
                let since = jiff::SignedDuration::try_from_secs_f64(now.floor()).ok()?;
                let start = Timestamp::from_duration(since).ok()?;
                let first: Date = start.to_zoned_datetime(tz.clone()).date();
                let mut date = first;
                // A window of any listed day starts within a week; the extra day covers one still open today.
                for _ in 0..8 {
                    let day = usize::from(date.weekday().to_monday_zero_offset().unsigned_abs());
                    if days.get(day) == Some(&true) {
                        let at = |t: Time| {
                            tz.to_timestamp(DateTime::from_parts(date, t))
                                .ok()
                                .map(seconds)
                        };
                        if let (Some(o), Some(c)) = (at(*open), at(*close))
                            && c > now
                        {
                            return Some((o, c));
                        }
                    }
                    date = date.tomorrow().ok()?;
                }
                None
            }
        }
    }
}

/// The shortest `timeout` wait: below it, a session keeps working or watches a real condition.
pub const TIMEOUT_MIN_SECONDS: u32 = 600;
/// The longest `timeout` wait: past it, what the session waits for is a real condition it must name.
pub const TIMEOUT_MAX_SECONDS: u32 = 3600;

static TIMEOUT: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^(\d+)([mh])$").ok());

/// A `timeout` delay, `<n>m` or `<n>h`, in seconds: from 10 minutes to 1 hour, refused outside with the range.
pub fn parse_timeout(text: &str) -> Result<u32, Error> {
    let text = text.trim();
    let secs = TIMEOUT
        .as_ref()
        .and_then(|re| re.captures(text))
        .and_then(|c| {
            let n: u32 = c.get(1)?.as_str().parse().ok()?;
            n.checked_mul(if c.get(2)?.as_str() == "h" { 3600 } else { 60 })
        });
    match secs {
        Some(s) if (TIMEOUT_MIN_SECONDS..=TIMEOUT_MAX_SECONDS).contains(&s) => Ok(s),
        _ => Err(Error::refused(format!(
            "`{text}` is no timeout: a timeout lasts from 10m to 60m (1h), written <n>m or 1h, like 30m. Longer, wait on a real condition instead"
        ))),
    }
}

static EVERY: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^(\d+)([mhd])$").ok());

/// `<n>m`, `<n>h` or `<n>d` in seconds, from 5 minutes to 24 hours.
pub fn parse_every(text: &str) -> Result<f64, Error> {
    let text = text.trim();
    let secs = EVERY
        .as_ref()
        .and_then(|re| re.captures(text))
        .and_then(|c| {
            let n: u64 = c.get(1)?.as_str().parse().ok()?;
            let unit = match c.get(2)?.as_str() {
                "m" => 60,
                "h" => 3600,
                _ => 86_400,
            };
            n.checked_mul(unit)
        });
    match secs {
        Some(s) if (300..=86_400).contains(&s) => u32::try_from(s)
            .map(f64::from)
            .map_err(|_| Error::internal("an interval of at most a day fits a u32")),
        _ => Err(Error::refused(format!(
            "`{text}` is no probe interval: --every is <n>m, <n>h or <n>d, from 5m to 24h (or 1d)"
        ))),
    }
}

/// What runs a probe script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpreter {
    Bash,
    Sh,
    Python3,
    Bun,
}

/// The interpreter of a script's shebang (`#!/bin/bash`, `#!/usr/bin/env python3`); anything else is refused.
pub fn interpreter_of(script: &str) -> Result<Interpreter, Error> {
    let line = script.lines().next().unwrap_or("");
    let Some(rest) = line.strip_prefix("#!") else {
        return Err(Error::refused(
            "a probe script starts with a shebang line: #!/bin/bash, #!/bin/sh, #!/usr/bin/env python3 or #!/usr/bin/env bun"
                .to_owned(),
        ));
    };
    let mut words = rest.split_whitespace();
    let mut program = words.next().unwrap_or("");
    if program.rsplit('/').next() == Some("env") {
        program = words.find(|w| !w.starts_with('-')).unwrap_or("");
    }
    match program.rsplit('/').next().unwrap_or("") {
        "bash" => Ok(Interpreter::Bash),
        "sh" => Ok(Interpreter::Sh),
        "python3" => Ok(Interpreter::Python3),
        "bun" => Ok(Interpreter::Bun),
        _ => Err(Error::refused(format!(
            "a probe script runs under bash, sh, python3 or bun, not `{}`",
            line.trim()
        ))),
    }
}

/// A probe, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeSpec {
    pub name: String,
    pub description: String,
    pub script: String,
    pub interpreter: Interpreter,
    pub first_ts: f64,
    pub every_s: f64,
}

static KEBAB: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)+$").ok());

const SEVEN_DAYS: f64 = 7.0 * 86_400.0;

/// A probe's fields. The name is lowercase kebab of at least two words, its last word the event that ends the wait
/// (ending in `ed`, or `done`, `online`, `live`), and no built-in case's name. `first` is an ISO time at most 7 days
/// ahead; absent or past, it is `now`.
pub fn check_probe(
    name: &str,
    description: &str,
    script: &str,
    first: Option<&str>,
    every: &str,
    now: f64,
) -> Result<ProbeSpec, Error> {
    let shaped = KEBAB.as_ref().is_some_and(|re| re.is_match(name));
    let event = name.rsplit('-').next().unwrap_or("");
    if !shaped || !(event.ends_with("ed") || ["done", "online", "live"].contains(&event)) {
        return Err(Error::refused(format!(
            "probe name `{name}` must read as the event that ends the wait: lowercase words joined by `-`, the last one past tense (…-published, …-merged, …-reached) or done, online, live"
        )));
    }
    if Case::BUILT_IN.contains(&name) {
        return Err(Error::refused(format!(
            "`{name}` is a built-in case: use `--case {name}`, not a probe"
        )));
    }
    let description = description.trim();
    if description.is_empty() || description.contains('\n') {
        return Err(Error::refused(
            "a probe needs a --description: one sentence a person understands".to_owned(),
        ));
    }
    let interpreter = interpreter_of(script)?;
    let first_ts = match first.map(str::trim).filter(|f| !f.is_empty()) {
        None => now,
        Some(f) => {
            let ts = parse_datetime(f)?;
            if ts > now + SEVEN_DAYS {
                return Err(Error::refused(format!(
                    "--first `{f}` is more than 7 days ahead: a probe starts within a week"
                )));
            }
            ts.max(now)
        }
    };
    Ok(ProbeSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        script: script.to_owned(),
        interpreter,
        first_ts,
        every_s: parse_every(every)?,
    })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    /// 2026-12-18T10:00+01:00, a Friday morning in Paris.
    fn friday() -> f64 {
        parse_datetime("2026-12-18T10:00+01:00").unwrap()
    }

    #[test]
    fn every_built_in_name_round_trips_and_a_probe_keeps_its_name() {
        for name in Case::BUILT_IN {
            let case = Case::parse(name).unwrap();
            assert_eq!(case.name(), name);
            assert_eq!(case.slug(), format!("wait-{name}"));
        }
        let probe = Case::parse("probe:skill-published").unwrap();
        assert_eq!(probe, Case::Probe("skill-published".to_owned()));
        assert_eq!(probe.name(), "probe:skill-published");
        assert_eq!(probe.slug(), "wait-skill-published");
        assert_eq!(probe.family(), Family::Probe);
        assert!(Case::parse("probe:").is_err());
    }

    #[test]
    fn a_target_is_checked_by_its_case_and_stored_canonical() {
        let now = friday();
        let pr = Some("https://github.com/o/r/pull/007/files");
        assert_eq!(
            check_target(&Case::PrChecksDone, pr, now)
                .unwrap()
                .as_deref(),
            Some("https://github.com/o/r/pull/7")
        );
        assert_eq!(check_target(&Case::PrChecksDone, None, now).unwrap(), None);
        assert!(check_target(&Case::PrChecksDone, Some("nope"), now).is_err());
        assert!(check_target(&Case::RunDone, None, now).is_err());
        assert_eq!(
            check_target(
                &Case::RunDone,
                Some("https://github.com/o/r/actions/runs/9/attempts/2"),
                now
            )
            .unwrap()
            .as_deref(),
            Some("https://github.com/o/r/actions/runs/9")
        );
        assert_eq!(
            check_target(&Case::OverlordLive, Some("ABCDEF1"), now)
                .unwrap()
                .as_deref(),
            Some("abcdef1")
        );
        assert!(check_target(&Case::OverlordLive, Some("xyz"), now).is_err());
        assert!(check_target(&Case::NodeOnline, Some("  "), now).is_err());
        let extra = check_target(&Case::PrMerged, Some("x"), now).unwrap_err();
        assert!(extra.message().contains("takes no --target"));
    }

    #[test]
    fn a_past_datetime_and_a_closed_window_are_refused() {
        let now = friday();
        assert!(check_target(&Case::DatetimeReached, Some("2026-12-01T09:00+01:00"), now).is_err());
        assert!(check_target(&Case::DatetimeReached, Some("2026-12-22T09:00+01:00"), now).is_ok());
        let closed = "2026-12-01T02:00+01:00/2026-12-01T04:00+01:00";
        assert!(check_target(&Case::WindowOpened, Some(closed), now).is_err());
        let open = "2026-12-20T02:00+01:00/2026-12-20T04:00+01:00";
        assert!(check_target(&Case::WindowOpened, Some(open), now).is_ok());
    }

    #[test]
    fn a_weekly_window_opens_next_monday_after_a_friday_and_a_closed_one_off_window_never() {
        let w = parse_window("Mon-Thu 09:00-17:00 Europe/Paris").unwrap();
        let monday = |h: &str| parse_datetime(&format!("2026-12-21T{h}+01:00")).unwrap();
        assert_eq!(w.next(friday()), Some((monday("09:00"), monday("17:00"))));
        // Inside Thursday's window: that window, its opening already past.
        let thursday = parse_datetime("2026-12-17T10:00+01:00").unwrap();
        let (open, close) = w.next(thursday).unwrap();
        assert!(open < thursday && thursday < close);
        // Past Thursday's close: Monday.
        let evening = parse_datetime("2026-12-17T18:00+01:00").unwrap();
        assert_eq!(w.next(evening), Some((monday("09:00"), monday("17:00"))));
        let once = parse_window("2026-12-01T02:00+01:00/2026-12-01T04:00+01:00").unwrap();
        assert_eq!(once.next(friday()), None);
    }

    #[test]
    fn a_one_time_window_in_the_zone_form_splits_outside_its_brackets() {
        let zoned =
            parse_window("2026-12-20T02:00[Europe/Paris]/2026-12-20T04:00[Europe/Paris]").unwrap();
        let plain = parse_window("2026-12-20T02:00+01:00/2026-12-20T04:00+01:00").unwrap();
        assert_eq!(zoned, plain);
    }

    #[test]
    fn a_window_that_is_malformed_backwards_or_in_an_unknown_zone_is_refused() {
        for bad in [
            "Mon-Thu 09:00-17:00",
            "Funday 09:00-17:00 Europe/Paris",
            "Mon 17:00-09:00 Europe/Paris",
            "Mon 09:00-17:00 Mars/Olympus",
            "2026-12-20T04:00+01:00/2026-12-20T02:00+01:00",
        ] {
            assert!(parse_window(bad).is_err(), "{bad}");
        }
        let wrap = parse_window("Sat-Mon 09:00-17:00 Europe/Paris").unwrap();
        let Window::Weekly { days, .. } = wrap else {
            panic!("weekly")
        };
        assert_eq!(days, [true, false, false, false, false, true, true]);
    }

    #[test]
    fn a_probe_interval_is_five_minutes_to_a_day() {
        assert_eq!(parse_every("15m").unwrap(), 900.0);
        assert_eq!(parse_every("2h").unwrap(), 7200.0);
        assert_eq!(parse_every("1d").unwrap(), 86_400.0);
        for bad in ["4m", "25h", "2d", "15", "m", "1.5h"] {
            assert!(parse_every(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_shebang_names_the_interpreter_and_only_four_are_taken() {
        assert_eq!(interpreter_of("#!/bin/bash\nx").unwrap(), Interpreter::Bash);
        assert_eq!(interpreter_of("#!/bin/sh").unwrap(), Interpreter::Sh);
        assert_eq!(
            interpreter_of("#!/usr/bin/env python3\n").unwrap(),
            Interpreter::Python3
        );
        assert_eq!(
            interpreter_of("#!/usr/bin/env -S bun run\n").unwrap(),
            Interpreter::Bun
        );
        assert!(interpreter_of("#!/usr/bin/env node\nx").is_err());
        assert!(interpreter_of("echo hi").is_err());
    }

    #[test]
    fn a_probe_name_reads_as_an_event_and_is_no_built_in() {
        let now = friday();
        let ok = |name: &str| {
            check_probe(
                name,
                "The skill is out.",
                "#!/bin/sh\nexit 1",
                None,
                "15m",
                now,
            )
        };
        let spec = ok("posthog-skill-version-published").unwrap();
        assert_eq!(
            (spec.first_ts, spec.every_s, spec.interpreter),
            (now, 900.0, Interpreter::Sh)
        );
        assert!(ok("pr-checks-done").is_err());
        assert!(ok("posthog-skill").is_err());
        assert!(ok("published").is_err());
        assert!(ok("Skill-Published").is_err());
        assert!(ok("deploy-live").is_ok());
    }

    #[test]
    fn a_probe_start_is_within_a_week_and_a_past_one_starts_now() {
        let now = friday();
        let at =
            |first: &str| check_probe("a-thing-done", "d.", "#!/bin/sh\n", Some(first), "5m", now);
        assert!(at("2026-12-30T09:00+01:00").is_err());
        assert_eq!(
            at("2026-12-20T09:00+01:00").unwrap().first_ts,
            parse_datetime("2026-12-20T09:00+01:00").unwrap()
        );
        assert_eq!(at("2026-12-01T09:00+01:00").unwrap().first_ts, now);
        assert!(check_probe("a-thing-done", "two\nlines", "#!/bin/sh\n", None, "5m", now).is_err());
        assert!(
            check_probe(
                "a-thing-done",
                "d.",
                "#!/usr/bin/env node\n",
                None,
                "5m",
                now
            )
            .is_err()
        );
        assert!(check_probe("a-thing-done", "d.", "#!/bin/sh\n", None, "1m", now).is_err());
    }
}
