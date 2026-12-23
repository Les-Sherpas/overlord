//! A fake GitHub's REST reads (`gh api --include <path>`, `merge::gh_rest`) answered from what a test wrote in `gh pr
//! view` and `gh pr list` shapes, so a test keeps saying what a pull request is once and every reader sees the same.

use overlord_core::exec::Ran;
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};

/// Where a fake finds what it answers.
pub(crate) trait PrSource {
    /// Pull request `number` of `repo` as `gh pr view --json` shows it; `None`: GitHub knows none.
    fn view(&self, repo: &str, number: i64) -> Option<Value>;
    /// The pull requests whose head is `branch`, newest first, as `gh pr list --json` shows them.
    fn on_branch(&self, repo: &str, branch: &str) -> Vec<Value>;
    /// `repo`'s open pull requests as `gh pr list --state open --json` shows them; `None`: the read fails.
    fn open(&self, repo: &str) -> Option<Vec<Value>>;
    /// Every pull request the test wrote, for the checks of a head.
    fn every_view(&self) -> Vec<Value>;
    /// `GET repos/<repo>`'s reply; `None`: 404.
    fn repo(&self, repo: &str) -> Option<Value>;
}

/// The path a `gh api --include` GET reads; `None` for any other call (a write, `gh pr …`, a read without headers).
pub(crate) fn rest_get_path(argv: &[String]) -> Option<&str> {
    let rest = argv.strip_prefix(&["gh".to_owned(), "api".to_owned(), "--include".to_owned()])?;
    if rest.iter().any(|a| a == "-X" || a == "-f" || a == "-F") {
        return None;
    }
    rest.last().map(String::as_str)
}

/// `gh api --include` printing `status` with `body`.
pub(crate) fn printed(status: u16, body: &str) -> Ran {
    let ok = (200..300).contains(&status);
    Ran {
        code: i32::from(!ok),
        out: format!("HTTP/2.0 {status} X\r\nContent-Type: application/json\r\n\r\n{body}"),
        err: if ok {
            String::new()
        } else {
            format!("gh: HTTP {status}")
        },
        ..Ran::default()
    }
}

fn text<'a>(v: &'a Value, field: &str) -> &'a str {
    v.get(field).and_then(Value::as_str).unwrap_or_default()
}

/// A synthetic `gh pr view` in REST's shape. Absent IDs use the fixture's repository ID; `baseRepositoryId` and
/// `headRepositoryId` can each override it with an integer or emit a null repo with an explicit null.
fn rest_pr(view: &Value, number: i64, repo_id: Option<i64>) -> Value {
    let end_repo = |field| {
        view.get(field)
            .map_or(repo_id, Value::as_i64)
            .map(|id| json!({ "id": id }))
    };
    let state = text(view, "state");
    let merged = state.eq_ignore_ascii_case("MERGED");
    let mergeable = match text(view, "mergeable") {
        "CONFLICTING" => json!(false),
        "UNKNOWN" => Value::Null,
        _ => json!(true),
    };
    let merge_state = match text(view, "mergeStateStatus") {
        "" => "clean".to_owned(),
        s => s.to_ascii_lowercase(),
    };
    json!({
        "number": view.get("number").cloned().unwrap_or_else(|| json!(number)),
        "state": if state.eq_ignore_ascii_case("OPEN") || state.is_empty() { "open" } else { "closed" },
        "title": text(view, "title"),
        "body": view.get("body").cloned().unwrap_or(Value::Null),
        "merged_at": merged.then_some("2026-12-18T08:00:00Z"),
        "merge_commit_sha": view.pointer("/mergeCommit/oid").cloned().unwrap_or(Value::Null),
        "head": { "ref": text(view, "headRefName"), "sha": text(view, "headRefOid"), "repo": end_repo("headRepositoryId") },
        "base": { "ref": text(view, "baseRefName"), "sha": text(view, "baseRefOid"), "repo": end_repo("baseRepositoryId") },
        "draft": view.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
        "mergeable": mergeable,
        "mergeable_state": merge_state,
        "node_id": view.get("id").cloned().unwrap_or_else(|| json!(format!("PR_{number}"))),
        "additions": view.get("additions").cloned().unwrap_or(json!(0)),
        "deletions": view.get("deletions").cloned().unwrap_or(json!(0)),
        "changed_files": view.get("changedFiles").cloned().unwrap_or(json!(0)),
    })
}

fn lower(v: Option<&Value>) -> Value {
    v.and_then(Value::as_str)
        .map_or(Value::Null, |s| json!(s.to_ascii_lowercase()))
}

/// The check runs and statuses of `rollup` (`statusCheckRollup`) in REST's shapes: an item with a `status` is a check
/// run, any other a commit status.
fn rest_checks(rollup: &[Value]) -> (Value, Value) {
    let mut runs = Vec::new();
    let mut statuses = Vec::new();
    for item in rollup {
        let name = item
            .get("name")
            .or_else(|| item.get("context"))
            .cloned()
            .unwrap_or(Value::Null);
        if item.get("status").is_some_and(|s| !s.is_null()) {
            runs.push(json!({
                "name": name,
                "status": lower(item.get("status")),
                "conclusion": lower(item.get("conclusion")),
                "details_url": item.get("detailsUrl").cloned().unwrap_or(Value::Null),
                "started_at": item.get("startedAt").cloned().unwrap_or(Value::Null),
                "completed_at": item.get("completedAt").cloned().unwrap_or(Value::Null),
            }));
        } else if !name.is_null() {
            statuses.push(json!({
                "context": name,
                "state": lower(item.get("state")),
                "target_url": item.get("targetUrl").or_else(|| item.get("detailsUrl")).cloned().unwrap_or(Value::Null),
                "created_at": item.get("startedAt").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    (
        json!({ "total_count": runs.len(), "check_runs": runs }),
        json!({ "statuses": statuses }),
    )
}

/// The query parameter `name` of `query`, decoded.
fn param(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == name).then(|| percent_decode_str(v).decode_utf8_lossy().into_owned())
    })
}

/// What a fake GitHub answers the REST read of `path` from `source`; `None` for a path it does not serve.
pub(crate) fn rest_answer(path: &str, source: &dyn PrSource) -> Option<Ran> {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let rest = path.strip_prefix("repos/")?;
    let mut parts = rest.splitn(3, '/');
    let repo = format!("{}/{}", parts.next()?, parts.next()?);
    let tail = parts.next().unwrap_or_default();
    let segments: Vec<&str> = tail.split('/').collect();
    let repo_id = || source.repo(&repo).and_then(|v| v.get("id")?.as_i64());
    Some(match segments.as_slice() {
        [""] => source.repo(&repo).map_or_else(
            || printed(404, r#"{"message":"Not Found"}"#),
            |v| printed(200, &v.to_string()),
        ),
        ["pulls"] => {
            if let Some(head) = param(query, "head") {
                let branch = head
                    .split_once(':')
                    .map_or(head.as_str(), |(_, b)| b)
                    .to_owned();
                let want_open = param(query, "state").as_deref() == Some("open");
                let id = repo_id();
                let found: Vec<Value> = source
                    .on_branch(&repo, &branch)
                    .iter()
                    .filter(|v| !want_open || matches!(text(v, "state"), "" | "OPEN"))
                    .take(1)
                    .map(|v| {
                        let mut v = v.clone();
                        if text(&v, "headRefName").is_empty() {
                            v["headRefName"] = json!(branch);
                        }
                        rest_pr(&v, 0, id)
                    })
                    .collect();
                printed(200, &Value::Array(found).to_string())
            } else {
                match source.open(&repo) {
                    Some(open) => {
                        let id = repo_id();
                        let list: Vec<Value> = open.iter().map(|v| rest_pr(v, 0, id)).collect();
                        printed(200, &Value::Array(list).to_string())
                    }
                    None => printed(502, ""),
                }
            }
        }
        ["pulls", n] => {
            let number: i64 = n.parse().ok()?;
            source.view(&repo, number).map_or_else(
                || printed(404, r#"{"message":"Not Found"}"#),
                |v| printed(200, &rest_pr(&v, number, repo_id()).to_string()),
            )
        }
        ["pulls", n, "files"] => {
            let number: i64 = n.parse().ok()?;
            let files: Vec<Value> = source
                .view(&repo, number)
                .and_then(|v| v.get("files").and_then(Value::as_array).cloned())
                .unwrap_or_default()
                .iter()
                .map(|f| json!({ "filename": f.get("path").cloned().unwrap_or(Value::Null) }))
                .collect();
            printed(200, &Value::Array(files).to_string())
        }
        ["commits", sha, kind @ ("check-runs" | "status")] => {
            let rollup: Vec<Value> = source
                .every_view()
                .into_iter()
                .find(|v| {
                    let head = text(v, "headRefOid");
                    head == *sha || crate::sha::same_commit(head, sha)
                })
                .and_then(|v| {
                    v.get("statusCheckRollup")
                        .and_then(Value::as_array)
                        .cloned()
                })
                .unwrap_or_default();
            let (runs, statuses) = rest_checks(&rollup);
            printed(
                200,
                &if *kind == "check-runs" {
                    runs
                } else {
                    statuses
                }
                .to_string(),
            )
        }
        _ => return None,
    })
}
