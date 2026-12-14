//! Conventional Commit subjects, as release-please reads them: a squash merge's commit is the one line release-please
//! turns into a changelog entry, so every squash merge on a repository of a configured owner lands with
//! `<type>(<scope>)!: <description> (#<n>)`. Any other repository keeps its own conventions.
//!
//! The types are release-please's own (`splitMessages` in googleapis/release-please `src/commit.ts`): it shows `feat`,
//! `fix`, `perf` and `revert` in the changelog and reads the rest without listing them. A train's carried pull
//! requests ride in the squash body as `BEGIN_NESTED_COMMIT` blocks, each its own changelog entry.

use std::fmt;

/// What a squash merge is refused with while `merge.conventional-owners` has never been set: an empty value is the
/// answer "none", no value is no answer.
pub const OWNERS_UNSET: &str = "set merge.conventional-owners: the owners whose PR titles must be Conventional Commits, or empty for none";

/// Whether a squash merge into `repo` (`owner/name`) must carry a Conventional Commit subject: a repository of one of
/// `owners` (GitHub owners, compared in any case), where release-please writes the changelog from those subjects. No
/// owners: none.
pub fn required_for(repo: &str, owners: &[String]) -> bool {
    repo.split_once('/').is_some_and(|(owner, _)| {
        owners
            .iter()
            .any(|listed| listed.eq_ignore_ascii_case(owner))
    })
}

/// The commit types release-please splits a message on.
pub const TYPES: [&str; 11] = [
    "feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert",
];

/// A subject read as a Conventional Commit header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header<'a> {
    pub kind: &'a str,
    pub scope: Option<&'a str>,
    pub breaking: bool,
    pub description: &'a str,
}

/// Where a pull request's changelog line was read: its title, or a `Changelog:` line of its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineOf {
    Title,
    Changelog,
}

/// A subject that is no Conventional Commit header; its `Display` states the rule and the fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotConventional {
    /// The pull request it was read from, and where in it; `None` for a bare subject.
    pub pr: Option<(i64, LineOf)>,
    pub subject: String,
}

impl fmt::Display for NotConventional {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.pr {
            Some((pr, LineOf::Title)) => write!(f, "#{pr}'s title ")?,
            Some((pr, LineOf::Changelog)) => write!(f, "#{pr}'s body line `{CHANGELOG}` ")?,
            None => {}
        }
        write!(
            f,
            "{:?} is no Conventional Commit subject: write it `<type>(<scope>): <description>`, type one of {}, \
             `!` before the `:` for a breaking change",
            self.subject,
            TYPES.join(", ")
        )
    }
}

impl std::error::Error for NotConventional {}

/// `subject` read as `<type>(<scope>)!: <description>`: a type of [`TYPES`], an optional non-empty scope without
/// parentheses, an optional `!`, then `: ` and a non-empty description, on one line.
pub fn parse(subject: &str) -> Result<Header<'_>, NotConventional> {
    let refused = || NotConventional {
        pr: None,
        subject: subject.to_owned(),
    };
    if subject.contains(['\n', '\r']) {
        return Err(refused());
    }
    let (head, description) = subject.split_once(": ").ok_or_else(refused)?;
    let description = description.trim();
    if description.is_empty() {
        return Err(refused());
    }
    let (head, breaking) = match head.strip_suffix('!') {
        Some(head) => (head, true),
        None => (head, false),
    };
    let (kind, scope) = match head.split_once('(') {
        Some((kind, rest)) => {
            let scope = rest.strip_suffix(')').ok_or_else(refused)?;
            if scope.trim().is_empty() || scope.contains(['(', ')']) {
                return Err(refused());
            }
            (kind, Some(scope))
        }
        None => (head, None),
    };
    if !TYPES.contains(&kind) {
        return Err(refused());
    }
    Ok(Header {
        kind,
        scope,
        breaking,
        description,
    })
}

/// A pull request as its squash merge reads it: its number, title and body.
#[derive(Debug, Clone, Copy)]
pub struct MergedPr<'a> {
    pub number: i64,
    pub title: &'a str,
    pub body: &'a str,
}

/// What `gh pr merge --squash` is given: `--subject` and `--body` (empty: none to give).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SquashMessage {
    pub subject: String,
    pub body: String,
}

/// The body line that adds a changelog entry of its own to a pull request: `Changelog: <type>(<scope>): <description>`,
/// for a DB migration or a flow change the title does not name.
pub const CHANGELOG: &str = "Changelog:";

/// `line (#n)`: a Conventional Commit header read from `pr` at `of`, with the reference GitHub's own squash subject
/// ends with (release-please links it), never doubled.
fn entry(pr: &MergedPr<'_>, line: &str, of: LineOf) -> Result<String, NotConventional> {
    let line = line.trim();
    parse(line).map_err(|e| NotConventional {
        pr: Some((pr.number, of)),
        ..e
    })?;
    let reference = format!("(#{})", pr.number);
    if line.ends_with(&reference) {
        Ok(line.to_owned())
    } else {
        Ok(format!("{line} {reference}"))
    }
}

/// The squash subject of `pr`: its title, a Conventional Commit header, then `(#n)`.
pub fn squash_subject(pr: &MergedPr<'_>) -> Result<String, NotConventional> {
    entry(pr, pr.title, LineOf::Title)
}

/// The `BREAKING CHANGE:` (or `BREAKING-CHANGE:`) footer lines of a pull request's body, as written.
pub fn breaking_footers(body: &str) -> Vec<&str> {
    body.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("BREAKING CHANGE:") || l.starts_with("BREAKING-CHANGE:"))
        .collect()
}

/// The changelog entries `pr`'s body adds with its [`CHANGELOG`] lines, each as a nested commit.
fn changelog_blocks(pr: &MergedPr<'_>) -> Result<Vec<String>, NotConventional> {
    pr.body
        .lines()
        .filter_map(|l| l.trim().strip_prefix(CHANGELOG))
        .map(|line| entry(pr, line, LineOf::Changelog).map(|e| nested(&[e.as_str()])))
        .collect()
}

/// `lines` as one release-please nested commit: its own changelog entry inside the squash body.
fn nested(lines: &[&str]) -> String {
    format!(
        "BEGIN_NESTED_COMMIT\n{}\nEND_NESTED_COMMIT",
        lines.join("\n")
    )
}

/// The squash merge of `pr`, carrying `carried` (a merge train's pull requests, else none). Its subject is `pr`'s title;
/// its body `pr`'s breaking-change footers, a nested commit per `Changelog:` line of `pr`'s body, then per carried pull
/// request a nested commit of its title and footers and one per `Changelog:` line of its own. Refused with the first
/// line that is no Conventional Commit header.
pub fn squash_message(
    pr: &MergedPr<'_>,
    carried: &[MergedPr<'_>],
) -> Result<SquashMessage, NotConventional> {
    let subject = squash_subject(pr)?;
    let mut parts: Vec<String> = Vec::new();
    let own = breaking_footers(pr.body);
    if !own.is_empty() {
        parts.push(own.join("\n"));
    }
    parts.extend(nested_commits(pr, carried)?);
    Ok(SquashMessage {
        subject,
        body: parts.join("\n\n"),
    })
}

/// The release-please nested commits of [`squash_message`]'s body: one per `Changelog:` line of `pr`'s body, then per
/// carried pull request one of its title and footers and one per `Changelog:` line of its own.
pub fn nested_commits(
    pr: &MergedPr<'_>,
    carried: &[MergedPr<'_>],
) -> Result<Vec<String>, NotConventional> {
    let mut parts = changelog_blocks(pr)?;
    for c in carried {
        let title = squash_subject(c)?;
        let mut lines = vec![title.as_str()];
        lines.extend(breaking_footers(c.body));
        parts.push(nested(&lines));
        parts.extend(changelog_blocks(c)?);
    }
    Ok(parts)
}

/// The pull request body GitHub's merge queue must squash with: the queue takes no commit message, it squashes with the
/// repository's default (the pull request's title and body), so the nested commits [`squash_message`] would have put in
/// the body are written into the pull request's own body instead. `body` with every nested commit it holds replaced by
/// `nested`, appended; `None` when `body` already is that.
pub fn queue_body(body: &str, nested: &[String]) -> Option<String> {
    let mut kept: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in body.lines() {
        match line.trim() {
            "BEGIN_NESTED_COMMIT" => inside = true,
            "END_NESTED_COMMIT" if inside => inside = false,
            _ if inside => {}
            _ => kept.push(line),
        }
    }
    let kept = kept.join("\n");
    let kept = kept.trim_end();
    let wanted = match (kept.is_empty(), nested.is_empty()) {
        (_, true) => kept.to_owned(),
        (true, false) => nested.join("\n\n"),
        (false, false) => format!("{kept}\n\n{}", nested.join("\n\n")),
    };
    (wanted != body.replace("\r\n", "\n").trim_end()).then_some(wanted)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::{
        Header, LineOf, MergedPr, nested_commits, parse, queue_body, required_for, squash_message,
        squash_subject,
    };

    #[test]
    fn the_queue_body_appends_the_nested_commits_once_and_replaces_stale_ones() {
        let own = pr(
            20,
            "feat(merge): queue",
            "Lands through the queue.\r\nTicket: q\r\nChangelog: fix(db): migration 90",
        );
        let nested = nested_commits(&own, &[pr(12, "fix(web): tab", "")]).unwrap();
        let body = queue_body(own.body, &nested).unwrap();
        assert_eq!(
            body,
            "Lands through the queue.\nTicket: q\nChangelog: fix(db): migration 90\n\n\
             BEGIN_NESTED_COMMIT\nfix(db): migration 90 (#20)\nEND_NESTED_COMMIT\n\n\
             BEGIN_NESTED_COMMIT\nfix(web): tab (#12)\nEND_NESTED_COMMIT"
        );
        assert_eq!(queue_body(&body, &nested), None, "written once");
        let fewer = nested_commits(
            &pr(20, "feat(merge): queue", "Changelog: fix(db): migration 91"),
            &[],
        )
        .unwrap();
        assert_eq!(
            queue_body(&body, &fewer).unwrap(),
            "Lands through the queue.\nTicket: q\nChangelog: fix(db): migration 90\n\n\
             BEGIN_NESTED_COMMIT\nfix(db): migration 91 (#20)\nEND_NESTED_COMMIT"
        );
        assert_eq!(
            queue_body(&body, &[]).unwrap(),
            "Lands through the queue.\nTicket: q\nChangelog: fix(db): migration 90"
        );
        assert_eq!(
            queue_body("plain\r\nbody\r\n", &[]),
            None,
            "nothing to add leaves the body alone"
        );
    }

    #[test]
    fn conventional_subjects_are_required_on_the_listed_owners_repositories_only() {
        let owners = ["acme".to_owned(), "Widgets".to_owned()];
        for repo in ["acme/app", "ACME/tool", "widgets/lib"] {
            assert!(required_for(repo, &owners), "{repo}");
        }
        for repo in ["other/acme", "acme", "acme-labs/app"] {
            assert!(!required_for(repo, &owners), "{repo}");
        }
    }

    #[test]
    fn no_listed_owner_means_no_conventional_subject_is_required() {
        assert!(!required_for("acme/app", &[]));
    }

    fn pr<'a>(number: i64, title: &'a str, body: &'a str) -> MergedPr<'a> {
        MergedPr {
            number,
            title,
            body,
        }
    }

    #[test]
    fn a_conventional_header_reads_its_type_scope_breaking_mark_and_description() {
        assert_eq!(
            parse("feat(merge)!: slots replace tickets").unwrap(),
            Header {
                kind: "feat",
                scope: Some("merge"),
                breaking: true,
                description: "slots replace tickets",
            }
        );
        assert_eq!(
            parse("fix: no slot left behind").unwrap(),
            Header {
                kind: "fix",
                scope: None,
                breaking: false,
                description: "no slot left behind",
            }
        );
        assert!(parse("ci!: drop GitHub Actions").unwrap().breaking);
    }

    #[test]
    fn a_title_that_is_no_conventional_header_is_refused_with_the_rule() {
        for title in [
            "Task detail: reversed milestone timeline",
            "Merge slots: order early, get a slot number, be called",
            "Remove the strike system, keep the guard refusals",
            "feature: unknown type",
            "Feat: capitalised type",
            "feat:no space",
            "feat: ",
            "feat(): empty scope",
            "feat(a(b)): nested scope",
            "feat(scope: unclosed",
            "feat: two\nlines",
            "",
        ] {
            let refused = parse(title).expect_err(title);
            let text = refused.to_string();
            assert!(
                text.contains("is no Conventional Commit subject")
                    && text.contains("feat, fix, docs"),
                "{text}"
            );
        }
    }

    #[test]
    fn the_squash_subject_is_the_title_with_its_pull_request_reference_once() {
        assert_eq!(
            squash_subject(&pr(1069, "  feat(merge): merge slots ", "")).unwrap(),
            "feat(merge): merge slots (#1069)"
        );
        assert_eq!(
            squash_subject(&pr(7, "fix: x (#7)", "")).unwrap(),
            "fix: x (#7)"
        );
        assert!(squash_subject(&pr(7, "Merge slots", "")).is_err());
    }

    #[test]
    fn the_squash_body_carries_breaking_footers_changelog_lines_and_a_train_s_pull_requests_as_nested_commits()
     {
        let own = "Adds slots.\n\nBREAKING CHANGE: `merge request` is gone, use `merge order`\n\
                   Changelog: feat(db): migration 53 turns merge tickets into slots\nRefs #3";
        let message = squash_message(
            &pr(20, "feat(merge)!: merge train", own),
            &[
                pr(12, "fix(web): dock tab", "no footer"),
                pr(
                    13,
                    "feat!: schema 54",
                    "  BREAKING-CHANGE: migration 54 drops merge_ticket\n  Changelog: fix(merge): a call reads the title (#13)",
                ),
            ],
        )
        .unwrap();
        assert_eq!(message.subject, "feat(merge)!: merge train (#20)");
        assert_eq!(
            message.body,
            "BREAKING CHANGE: `merge request` is gone, use `merge order`\n\n\
             BEGIN_NESTED_COMMIT\nfeat(db): migration 53 turns merge tickets into slots (#20)\nEND_NESTED_COMMIT\n\n\
             BEGIN_NESTED_COMMIT\nfix(web): dock tab (#12)\nEND_NESTED_COMMIT\n\n\
             BEGIN_NESTED_COMMIT\nfeat!: schema 54 (#13)\nBREAKING-CHANGE: migration 54 drops merge_ticket\nEND_NESTED_COMMIT\n\n\
             BEGIN_NESTED_COMMIT\nfix(merge): a call reads the title (#13)\nEND_NESTED_COMMIT"
        );
        assert_eq!(
            squash_message(&pr(5, "docs: readme", "plain body"), &[])
                .unwrap()
                .body,
            ""
        );
    }

    #[test]
    fn a_title_or_changelog_line_that_is_no_conventional_header_is_refused_naming_where_it_was_read()
     {
        let refused = squash_message(
            &pr(20, "feat: train", ""),
            &[pr(12, "fix: ok", ""), pr(13, "Dock tabs", "")],
        )
        .unwrap_err();
        assert_eq!(
            (refused.pr, refused.subject.as_str()),
            (Some((13, LineOf::Title)), "Dock tabs")
        );
        assert!(
            refused
                .to_string()
                .starts_with("#13's title \"Dock tabs\" is no")
        );
        let refused =
            squash_message(&pr(5, "feat: x", "Changelog: migration 54"), &[]).unwrap_err();
        assert_eq!(refused.pr, Some((5, LineOf::Changelog)));
        assert!(
            refused
                .to_string()
                .starts_with("#5's body line `Changelog:` \"migration 54\" is no"),
            "{refused}"
        );
    }
}
