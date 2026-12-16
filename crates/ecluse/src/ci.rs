//! Whether a commit's required checks passed. A check is a commit status (Woodpecker posts one per workflow, context
//! `ci/woodpecker/push/<workflow>` on a queue branch) or a check run (GitHub Actions, named after its job): both are
//! read, the latest of each name kept, so one queue serves Woodpecker and Actions repositories alike.
//!
//! Required names are matched whole, `*` standing for any run of characters (`ci/woodpecker/push/colocated/*`). The
//! phase 0 spike saw Woodpecker post several `pending` statuses before the final one, and every status is posted by
//! the account the repository was activated with, not by an App: a check is judged by name and latest state only.

use serde_json::Value;

use crate::config::CHECK_NAME;
use crate::model::{CheckState, CheckStatus};

/// What the required checks say about a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Green,
    /// The required names with no finished check yet.
    Pending(Vec<String>),
    /// The red checks, with their links.
    Red(Vec<CheckState>),
}

/// `required` judged on `seen`; empty `required`: every check seen but écluse's own, and at least one. A red check is
/// a verdict even while others run: the entry is ejected at once.
pub fn verdict(required: &[String], seen: &[CheckState]) -> Verdict {
    let relevant: Vec<&CheckState> = seen.iter().filter(|c| c.name != CHECK_NAME).collect();
    let red: Vec<CheckState> = relevant
        .iter()
        .filter(|c| {
            c.status == CheckStatus::Failure
                && (required.is_empty() || required.iter().any(|p| matches(p, &c.name)))
        })
        .map(|c| (*c).clone())
        .collect();
    if !red.is_empty() {
        return Verdict::Red(red);
    }
    let pending: Vec<String> = if required.is_empty() {
        if relevant.is_empty() {
            vec!["any check".to_owned()]
        } else {
            relevant
                .iter()
                .filter(|c| c.status == CheckStatus::Pending)
                .map(|c| c.name.clone())
                .collect()
        }
    } else {
        required
            .iter()
            .filter(|p| {
                let of: Vec<&&CheckState> =
                    relevant.iter().filter(|c| matches(p, &c.name)).collect();
                of.is_empty() || of.iter().any(|c| c.status == CheckStatus::Pending)
            })
            .cloned()
            .collect()
    };
    if pending.is_empty() {
        Verdict::Green
    } else {
        Verdict::Pending(pending)
    }
}

/// Whether `name` matches `pattern`, `*` any run of characters.
pub fn matches(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(first) = parts.next() else {
        return pattern == name;
    };
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = rest.get(at + part.len()..).unwrap_or_default(),
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

/// The checks of GitHub's combined status (`GET /commits/{sha}/status`: the latest status per context) and its check
/// runs (`GET /commits/{sha}/check-runs`), the latest run kept per name.
pub fn from_github(combined_status: &Value, check_runs: &Value) -> Vec<CheckState> {
    let mut out: Vec<CheckState> = Vec::new();
    for s in combined_status["statuses"].as_array().into_iter().flatten() {
        let Some(name) = s["context"].as_str() else {
            continue;
        };
        let status = match s["state"].as_str() {
            Some("success") => CheckStatus::Success,
            Some("failure" | "error") => CheckStatus::Failure,
            _ => CheckStatus::Pending,
        };
        out.push(CheckState {
            name: name.to_owned(),
            status,
            url: s["target_url"].as_str().map(str::to_owned),
        });
    }
    let mut runs: Vec<&Value> = check_runs["check_runs"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    // Newest first, so the first run of a name is the one kept (a rerun replaces its earlier attempt).
    runs.sort_by(|a, b| b["id"].as_u64().cmp(&a["id"].as_u64()));
    for r in runs {
        let Some(name) = r["name"].as_str() else {
            continue;
        };
        if out.iter().any(|c| c.name == name) {
            continue;
        }
        let status = if r["status"].as_str() == Some("completed") {
            match r["conclusion"].as_str() {
                Some("success" | "neutral" | "skipped") => CheckStatus::Success,
                _ => CheckStatus::Failure,
            }
        } else {
            CheckStatus::Pending
        };
        out.push(CheckState {
            name: name.to_owned(),
            status,
            url: r["html_url"].as_str().map(str::to_owned),
        });
    }
    out
}

/// The red checks as one line: `name (url), name`.
pub fn describe(red: &[CheckState]) -> String {
    red.iter()
        .map(|c| match &c.url {
            Some(u) => format!("{} ({u})", c.name),
            None => c.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use serde_json::json;

    use super::*;

    fn check(name: &str, status: CheckStatus) -> CheckState {
        CheckState {
            name: name.to_owned(),
            status,
            url: None,
        }
    }

    #[test]
    fn a_glob_matches_whole_names() {
        assert!(matches(
            "ci/woodpecker/push/*",
            "ci/woodpecker/push/colocated/1"
        ));
        assert!(matches("ci/*/push/lint", "ci/woodpecker/push/lint"));
        assert!(matches("lint", "lint"));
        assert!(!matches("lint", "lint-extra"));
        assert!(!matches("ci/woodpecker/push/*", "ci/woodpecker/pr/lint"));
        assert!(matches("*", "anything"));
        assert!(!matches("a*b*c", "a-c-b"));
    }

    #[test]
    fn every_required_name_must_be_seen_green() {
        let req = vec![
            "ci/woodpecker/push/lint".to_owned(),
            "ci/woodpecker/push/test".to_owned(),
        ];
        let lint = check("ci/woodpecker/push/lint", CheckStatus::Success);
        assert_eq!(
            verdict(&req, std::slice::from_ref(&lint)),
            Verdict::Pending(vec!["ci/woodpecker/push/test".to_owned()]),
            "a required check not yet posted is pending, never green"
        );
        let test = check("ci/woodpecker/push/test", CheckStatus::Success);
        assert_eq!(verdict(&req, &[lint.clone(), test]), Verdict::Green);
        let red = check("ci/woodpecker/push/test", CheckStatus::Failure);
        assert_eq!(verdict(&req, &[lint, red.clone()]), Verdict::Red(vec![red]));
    }

    #[test]
    fn a_red_check_ejects_while_others_still_run_and_unrequired_ones_never_count() {
        let req = vec!["ci/woodpecker/push/*".to_owned()];
        let seen = [
            check("ci/woodpecker/push/a", CheckStatus::Pending),
            check("ci/woodpecker/push/b", CheckStatus::Failure),
            check("ci/woodpecker/push/macos", CheckStatus::Success),
            check("deploy", CheckStatus::Failure),
        ];
        assert_eq!(verdict(&req, &seen), Verdict::Red(vec![seen[1].clone()]));
        let only_unrequired = [
            check("deploy", CheckStatus::Failure),
            check("ci/woodpecker/push/a", CheckStatus::Success),
        ];
        assert_eq!(verdict(&req, &only_unrequired), Verdict::Green);
    }

    #[test]
    fn with_nothing_required_every_check_counts_and_none_at_all_is_pending() {
        assert_eq!(
            verdict(&[], &[]),
            Verdict::Pending(vec!["any check".to_owned()])
        );
        assert_eq!(
            verdict(&[], &[check(CHECK_NAME, CheckStatus::Success)]),
            Verdict::Pending(vec!["any check".to_owned()]),
            "écluse's own check run is never a verdict on itself"
        );
        assert_eq!(
            verdict(&[], &[check("ci", CheckStatus::Success)]),
            Verdict::Green
        );
        assert_eq!(
            verdict(
                &[],
                &[
                    check("ci", CheckStatus::Success),
                    check("b", CheckStatus::Pending)
                ]
            ),
            Verdict::Pending(vec!["b".to_owned()])
        );
    }

    #[test]
    fn github_statuses_and_check_runs_fold_into_one_list_latest_run_first() {
        let status = json!({"statuses": [
            {"context": "ci/woodpecker/push/lint", "state": "success", "target_url": "https://ci/1"},
            {"context": "ci/woodpecker/push/test", "state": "error"},
            {"context": "ci/woodpecker/push/e2e", "state": "pending"}
        ]});
        let runs = json!({"check_runs": [
            {"id": 1, "name": "rust", "status": "completed", "conclusion": "failure"},
            {"id": 2, "name": "rust", "status": "completed", "conclusion": "success", "html_url": "https://gh/2"},
            {"id": 3, "name": "web", "status": "in_progress", "conclusion": null},
            {"id": 4, "name": "docs", "status": "completed", "conclusion": "skipped"},
            {"id": 5, "name": "leaks", "status": "completed", "conclusion": "cancelled"}
        ]});
        let got = from_github(&status, &runs);
        let by = |n: &str| got.iter().find(|c| c.name == n).unwrap().status;
        assert_eq!(by("ci/woodpecker/push/lint"), CheckStatus::Success);
        assert_eq!(by("ci/woodpecker/push/test"), CheckStatus::Failure);
        assert_eq!(by("ci/woodpecker/push/e2e"), CheckStatus::Pending);
        assert_eq!(
            by("rust"),
            CheckStatus::Success,
            "the rerun that passed replaces the failed attempt"
        );
        assert_eq!(by("web"), CheckStatus::Pending);
        assert_eq!(by("docs"), CheckStatus::Success);
        assert_eq!(by("leaks"), CheckStatus::Failure);
        assert_eq!(got.len(), 7);
        let red = [CheckState {
            name: "x".into(),
            status: CheckStatus::Failure,
            url: Some("https://u".into()),
        }];
        assert_eq!(describe(&red), "x (https://u)");
    }
}
