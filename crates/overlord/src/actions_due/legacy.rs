//! The legacy list `~/.local/share/suivi-projets/a-toi.md`, read-only: one action per line,
//! `- [type] verb + object · deadline · link · créé DD/MM[ · more]`. Many lines outlived what they asked: a line whose link
//! is a GitHub pull request or issue that GitHub reports merged or closed is marked probably done ([`mark_done`]).

use serde::Serialize;
use utoipa::ToSchema;

/// Where the legacy list sits under the home directory.
pub const LEGACY_FILE: &str = ".local/share/suivi-projets/a-toi.md";

/// A GitHub pull request or issue a line links to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GithubRef {
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

impl GithubRef {
    /// `https://github.com/<owner>/<repo>/(pull|issues)/<n>` (anything after the number ignored), else none. Owner and
    /// repository are checked to GitHub's characters, so the URL rebuilt from them is safe inside a GraphQL string.
    pub fn parse(link: &str) -> Option<GithubRef> {
        let rest = link.trim().strip_prefix("https://github.com/")?;
        let mut parts = rest.split('/');
        let owner = parts.next()?;
        let repo = parts.next()?;
        if !matches!(parts.next()?, "pull" | "issues") {
            return None;
        }
        let digits: String = parts
            .next()?
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        let named = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        (named(owner) && named(repo)).then_some(())?;
        Some(GithubRef {
            owner: owner.to_owned(),
            repo: repo.to_owned(),
            number: digits.parse().ok().filter(|n| *n > 0)?,
        })
    }

    /// The canonical URL GraphQL's `resource(url:)` takes; `issues/` resolves a pull request too.
    pub fn url(&self) -> String {
        format!(
            "https://github.com/{}/{}/issues/{}",
            self.owner, self.repo, self.number
        )
    }
}

/// One line of the legacy list.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct LegacyLine {
    /// `faire`, `décider`, `approuver`, `envoyer` (as written, `faire, délégué` included).
    pub kind: String,
    pub what: String,
    /// The section heading above the line (`Cette semaine`, `Sans échéance`…); empty before any.
    pub section: String,
    /// The deadline as written; null for `—` or none.
    #[schema(required = true)]
    pub deadline: Option<String>,
    /// The first `DD/MM` of the deadline, end of that day UTC, in the year that puts it nearest `now`; null without one.
    #[schema(required = true)]
    pub due_ts: Option<f64>,
    /// A URL or a path as written; null for `—` or none.
    #[schema(required = true)]
    pub link: Option<String>,
    /// `créé DD/MM`'s day, epoch seconds; null without one.
    #[schema(required = true)]
    pub created_ts: Option<f64>,
    /// What follows the creation date (`go donné le 08/12`…), joined; empty without.
    pub note: String,
    /// GitHub's state of the linked pull request or issue (`OPEN`, `MERGED`, `CLOSED`); null when the link is none or
    /// was not read.
    #[schema(required = true)]
    pub link_state: Option<String>,
    /// The linked pull request or issue is merged or closed: the line most likely outlived what it asked.
    pub probably_done: bool,
}

const DAY: f64 = 86_400.0;

/// The first `D/M` or `DD/MM` in `text` (a run of digits and one slash, standing alone), as (day, month).
fn day_month(text: &str) -> Option<(i8, i8)> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '/'))
        .filter_map(|token| token.split_once('/'))
        .find_map(|(day, month)| {
            let short = |s: &str| (1..=2).contains(&s.len()) && !s.contains('/');
            if !short(day) || !short(month) {
                return None;
            }
            let (day, month) = (day.parse::<i8>().ok()?, month.parse::<i8>().ok()?);
            ((1..=31).contains(&day) && (1..=12).contains(&month)).then_some((day, month))
        })
}

/// Whole epoch seconds as the wire's `f64`.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "epoch seconds of this century: exact in an f64"
)]
pub(crate) fn seconds(ts: i64) -> f64 {
    ts as f64
}

/// `(day, month)` at the end of that day UTC, in the year (now's, or one either side) nearest `now`.
fn nearest(day: i8, month: i8, now: f64) -> Option<f64> {
    let utc = jiff::tz::Offset::UTC;
    let year = utc
        .to_datetime(
            jiff::Timestamp::from_duration(jiff::SignedDuration::try_from_secs_f64(now).ok()?)
                .ok()?,
        )
        .year();
    [year - 1, year, year + 1]
        .into_iter()
        .filter_map(|y| {
            let end = jiff::civil::Date::new(y, month, day)
                .ok()?
                .at(23, 59, 59, 0);
            Some(seconds(utc.to_timestamp(end).ok()?.as_second()))
        })
        .min_by(|a, b| (a - now).abs().total_cmp(&(b - now).abs()))
}

/// When a line's deadline falls: its first `DD/MM`, else none (`janvier`, `MEP`, `—`).
pub fn due_of(deadline: &str, now: f64) -> Option<f64> {
    let (day, month) = day_month(deadline)?;
    nearest(day, month, now)
}

/// `—`, `-` and the empty text say none.
fn given(text: &str) -> Option<String> {
    let t = text.trim();
    (!t.is_empty() && t != "—" && t != "-").then(|| t.to_owned())
}

/// One line of the list, else none (a heading, a comment, a blank).
pub fn parse_line(line: &str, section: &str, now: f64) -> Option<LegacyLine> {
    let rest = line.trim_start().strip_prefix("- [")?;
    let (kind, rest) = rest.split_once(']')?;
    let parts: Vec<&str> = rest.split(" · ").collect();
    let what = parts.first()?.trim().to_owned();
    if what.is_empty() {
        return None;
    }
    let created_at = parts.iter().position(|p| p.trim().starts_with("créé "));
    let fields = parts
        .get(1..created_at.unwrap_or(parts.len()))
        .unwrap_or_default();
    let deadline = fields.first().and_then(|text| given(text));
    let target = fields.get(1).and_then(|text| given(text));
    let created_ts = created_at
        .and_then(|i| parts.get(i))
        .and_then(|c| day_month(c))
        .and_then(|(d, m)| nearest(d, m, now))
        // A creation date is never ahead: `nearest` may have put it in the next year.
        .map(|ts| if ts > now + DAY { ts - 365.0 * DAY } else { ts });
    let note = created_at.map_or_else(String::new, |i| {
        parts
            .iter()
            .skip(i + 1)
            .map(|p| p.trim())
            .collect::<Vec<_>>()
            .join(" · ")
    });
    Some(LegacyLine {
        kind: kind.trim().to_owned(),
        due_ts: deadline.as_deref().and_then(|d| due_of(d, now)),
        what,
        section: section.to_owned(),
        deadline,
        link: target,
        created_ts,
        note,
        link_state: None,
        probably_done: false,
    })
}

/// Every action line of the file's text, in its order, under its `## ` section.
pub fn parse(text: &str, now: f64) -> Vec<LegacyLine> {
    let mut section = String::new();
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            heading.trim().clone_into(&mut section);
        } else if let Some(parsed) = parse_line(line, &section, now) {
            out.push(parsed);
        }
    }
    out
}

/// Each line's link state from `states` (by reference), and probably done once merged or closed.
pub fn mark_done(lines: &mut [LegacyLine], states: &[(GithubRef, String)]) {
    for line in lines {
        let Some(link) = line.link.as_deref().and_then(GithubRef::parse) else {
            continue;
        };
        if let Some((_, state)) = states.iter().find(|(r, _)| *r == link) {
            line.probably_done = matches!(state.as_str(), "MERGED" | "CLOSED");
            line.link_state = Some(state.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        reason = "a test names what failed by panicking"
    )]
    use super::*;

    /// 2026-12-10T12:00:00Z.
    const NOW: f64 = 1_796_904_000.0;

    #[test]
    fn a_full_line_gives_its_kind_deadline_link_creation_and_note() {
        let line = parse_line(
            "- [faire] Compte auto des leads : poser la clé · MEP · https://github.com/Les-Sherpas/sherpas-api/pull/5561 · créé 27/11 · go donné le 08/12 (D21)",
            "Sans échéance",
            NOW,
        )
        .expect("a line");
        assert_eq!(line.kind, "faire");
        assert_eq!(line.what, "Compte auto des leads : poser la clé");
        assert_eq!(line.deadline.as_deref(), Some("MEP"));
        assert_eq!(line.due_ts, None, "MEP names no day");
        assert_eq!(
            line.link.as_deref(),
            Some("https://github.com/Les-Sherpas/sherpas-api/pull/5561")
        );
        assert_eq!(line.note, "go donné le 08/12 (D21)");
        assert_eq!(line.section, "Sans échéance");
        let created = line.created_ts.expect("a creation day");
        assert!(
            (NOW - created - 13.5 * DAY).abs() < DAY,
            "27/11 is 13 days before 10/12"
        );
    }

    #[test]
    fn dashes_say_no_deadline_and_no_link_and_a_line_without_link_keeps_its_creation() {
        let line = parse_line(
            "- [faire] Remettre la veille · 26/11 matin · — · créé 25/11",
            "",
            NOW,
        )
        .expect("a line");
        assert_eq!(
            (line.link, line.deadline.as_deref()),
            (None, Some("26/11 matin"))
        );
        let line = parse_line(
            "- [faire] remises volume : allumage · janvier · créé 25/11",
            "",
            NOW,
        )
        .expect("a line");
        assert_eq!(
            (line.deadline.as_deref(), line.link, line.due_ts),
            (Some("janvier"), None, None)
        );
        assert!(line.created_ts.is_some());
    }

    #[test]
    fn a_deadline_lands_in_the_year_nearest_now() {
        let december = due_of("lun. 30/11", NOW).expect("a day");
        assert!(
            december < NOW && NOW - december < 11.0 * DAY,
            "30/11 is ten days past"
        );
        let january = due_of("05/01", NOW).expect("a day");
        assert!(
            january > NOW && january - NOW < 27.0 * DAY,
            "05/01 is next January"
        );
        assert_eq!(due_of("version 2.0.3", NOW), None, "no day/month pair");
        assert_eq!(due_of("123/45", NOW), None);
    }

    #[test]
    fn headings_comments_and_blanks_are_no_lines() {
        let text = "## Cette semaine\n# comment\n\n- [envoyer] brouillon à Florian · — · DM Florian · créé 27/11\n## Plus tard\n- [décider] Pixel Meta · — · passation lp · créé 27/11\n";
        let lines = parse(text, NOW);
        assert_eq!(
            lines
                .iter()
                .map(|l| (l.section.as_str(), l.kind.as_str()))
                .collect::<Vec<_>>(),
            [("Cette semaine", "envoyer"), ("Plus tard", "décider")]
        );
    }

    #[test]
    fn a_github_link_parses_to_its_reference_and_nothing_else_does() {
        assert_eq!(
            GithubRef::parse(
                "https://github.com/Les-Sherpas/sherpas-infrastructure/pull/495#issuecomment-1"
            ),
            Some(GithubRef {
                owner: "Les-Sherpas".to_owned(),
                repo: "sherpas-infrastructure".to_owned(),
                number: 495
            })
        );
        for other in [
            "passation/edu-adresses.md",
            "https://mail.google.com/mail/#all/1a2",
            "https://github.com/Les-Sherpas/sherpas-api/commit/abc",
            "https://github.com/Les\"x/repo/pull/1",
        ] {
            assert_eq!(GithubRef::parse(other), None, "{other}");
        }
    }

    #[test]
    fn a_merged_or_closed_link_marks_its_line_probably_done_an_open_one_does_not() {
        let mut lines = parse(
            "- [faire] a · — · https://github.com/O/r/pull/1 · créé 01/12\n- [faire] b · — · https://github.com/O/r/issues/2 · créé 01/12\n- [faire] c · — · https://github.com/O/r/pull/3 · créé 01/12\n- [faire] d · — · passation/x · créé 01/12\n",
            NOW,
        );
        let at = |n| GithubRef {
            owner: "O".to_owned(),
            repo: "r".to_owned(),
            number: n,
        };
        mark_done(
            &mut lines,
            &[
                (at(1), "MERGED".to_owned()),
                (at(2), "CLOSED".to_owned()),
                (at(3), "OPEN".to_owned()),
            ],
        );
        assert_eq!(
            lines
                .iter()
                .map(|l| (l.probably_done, l.link_state.as_deref()))
                .collect::<Vec<_>>(),
            [
                (true, Some("MERGED")),
                (true, Some("CLOSED")),
                (false, Some("OPEN")),
                (false, None)
            ]
        );
    }
}
