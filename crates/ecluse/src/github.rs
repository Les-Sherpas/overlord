//! What écluse asks GitHub, behind [`Forge`] so the engine runs against a fake in tests. [`GithubApp`] is the real
//! one: GitHub's REST API as the App `les-sherpas-ecluse`, an installation token per repository (1 h, renewed ten
//! minutes before it ends), holding only what the queue needs.

use std::collections::HashMap;
use std::path::Path;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use overlord_core::Error;
use overlord_github_app_key::AppKey;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

use crate::ci;
use crate::config::CHECK_NAME;
use crate::model::{CheckState, Pull, RepoName};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// GitHub's answer to a merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeAnswer {
    /// Merged: the commit GitHub made.
    Merged(String),
    /// 409: the pull request's head is not the one asked.
    HeadMoved(String),
    /// 405 or 422: GitHub will not merge it (a conflict, a ruleset, a review it requires), in its words.
    NotMergeable(String),
    /// Anything else (5xx, a timeout): asked again next pass. A merge whose answer never came may have happened: the
    /// next pass reads the pull request and finds it merged.
    Failed(String),
}

/// What écluse's check run on a pull request's head says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    /// `queued`, `in_progress` or `completed`.
    pub status: &'static str,
    /// For a completed run: `success`, `failure` or `neutral`.
    pub conclusion: Option<&'static str>,
    pub title: String,
    pub summary: String,
}

pub trait Forge: Send + Sync {
    /// The installation token git authenticates with; `None`: no authentication (a local test remote).
    fn git_token<'a>(&'a self, repo: &'a RepoName) -> BoxFuture<'a, Result<Option<String>, Error>>;
    /// The open pull requests on `base`.
    fn open_pulls<'a>(
        &'a self,
        repo: &'a RepoName,
        base: &'a str,
    ) -> BoxFuture<'a, Result<Vec<Pull>, Error>>;
    fn pull<'a>(&'a self, repo: &'a RepoName, number: u64) -> BoxFuture<'a, Result<Pull, Error>>;
    /// Every check on `sha` (statuses and check runs).
    fn checks<'a>(
        &'a self,
        repo: &'a RepoName,
        sha: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CheckState>, Error>>;
    /// Squash-merge pull request `number` if its head still is `head`, with that commit title and message (empty:
    /// GitHub's default).
    fn merge<'a>(
        &'a self,
        repo: &'a RepoName,
        number: u64,
        head: &'a str,
        title: &'a str,
        message: &'a str,
    ) -> BoxFuture<'a, MergeAnswer>;
    /// Create écluse's check run on `head` (`id` `None`) or update run `id`; the run's id.
    fn check_run<'a>(
        &'a self,
        repo: &'a RepoName,
        head: &'a str,
        id: Option<u64>,
        run: &'a CheckRun,
    ) -> BoxFuture<'a, Result<u64, Error>>;
    fn comment<'a>(
        &'a self,
        repo: &'a RepoName,
        number: u64,
        body: &'a str,
    ) -> BoxFuture<'a, Result<(), Error>>;
    /// Take `label` off pull request `number`; one not on it is no error.
    fn remove_label<'a>(
        &'a self,
        repo: &'a RepoName,
        number: u64,
        label: &'a str,
    ) -> BoxFuture<'a, Result<(), Error>>;
}

/// A pull request from GitHub's JSON (`GET /pulls`, `GET /pulls/{n}`).
pub fn pull_of(v: &Value) -> Result<Pull, Error> {
    let s = |field: &Value, what: &str| {
        field
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::internal(format!("GitHub's pull request has no {what}")))
    };
    Ok(Pull {
        number: v["number"]
            .as_u64()
            .ok_or_else(|| Error::internal("GitHub's pull request has no number"))?,
        open: v["state"].as_str() == Some("open"),
        merged: v["merged"].as_bool().unwrap_or(false) || v["merged_at"].is_string(),
        draft: v["draft"].as_bool().unwrap_or(false),
        head_sha: s(v.pointer("/head/sha").unwrap_or(&Value::Null), "head sha")?,
        base_ref: s(v.pointer("/base/ref").unwrap_or(&Value::Null), "base")?,
        title: v["title"].as_str().unwrap_or_default().to_owned(),
        body: v["body"].as_str().unwrap_or_default().to_owned(),
        labels: v["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| l["name"].as_str().map(str::to_owned))
            .collect(),
        merge_commit_sha: v["merge_commit_sha"]
            .as_str()
            .filter(|_| v["merged_at"].is_string())
            .map(str::to_owned),
    })
}

/// The App's files in the state dir, as `scripts/github-app/exchange.sh --app ecluse` writes them.
pub const APP_FILE: &str = "github-app.json";
pub const APP_KEY_FILE: &str = "github-app.pem";

const API_ROOT: &str = "https://api.github.com";
/// A token is used again only while it has this long to live.
const REUSE_MARGIN_SECONDS: i64 = 600;
/// What a path segment may hold unencoded (a label name or branch goes into a URL).
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.');

/// The App and its HTTP client.
#[derive(Debug)]
pub struct GithubApp {
    app_id: String,
    key: AppKey,
    http: reqwest::Client,
    api: String,
    tokens: Mutex<HashMap<String, (String, i64)>>,
}

impl GithubApp {
    /// The App whose files are in `dir` (the state dir, or the Secret mount `--app-dir` names); refused, naming
    /// `exchange.sh`, when they are not there.
    pub fn from_dir(dir: &Path) -> Result<GithubApp, Error> {
        let info_path = dir.join(APP_FILE);
        let key_path = dir.join(APP_KEY_FILE);
        let missing = |p: &Path| {
            Error::refused(format!(
                "{} is missing: register the App (scripts/github-app/exchange.sh --app ecluse <code>)",
                p.display()
            ))
        };
        let info = std::fs::read_to_string(&info_path).map_err(|_| missing(&info_path))?;
        let pem = std::fs::read_to_string(&key_path).map_err(|_| missing(&key_path))?;
        let info: Value = serde_json::from_str(&info)
            .map_err(|e| Error::refused(format!("{}: {e}", info_path.display())))?;
        let app_id = info
            .get("app_id")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::refused(format!("{} has no app_id", info_path.display())))?
            .to_owned();
        Ok(GithubApp {
            app_id,
            key: AppKey::from_pem(&pem)?,
            http: reqwest::Client::builder()
                .user_agent("ecluse")
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .map_err(Error::internal)?,
            api: API_ROOT.to_owned(),
            tokens: Mutex::new(HashMap::new()),
        })
    }

    fn now() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    }

    /// An installation token for `repo` alone.
    async fn token(&self, repo: &RepoName) -> Result<String, Error> {
        let now = Self::now();
        if let Some((token, expires)) = self.lock_tokens().get(&repo.key()).cloned()
            && expires - now > REUSE_MARGIN_SECONDS
        {
            return Ok(token);
        }
        let jwt = self.key.jwt(&self.app_id, now)?;
        let installation = self
            .send(
                &jwt,
                "Bearer",
                reqwest::Method::GET,
                &format!("/repos/{repo}/installation"),
                None,
            )
            .await?;
        if installation.0 == 404 {
            return Err(Error::refused(format!(
                "the écluse App is not installed on {repo}: install it on that repository"
            )));
        }
        let id = ok(&installation, "read the App's installation")?["id"]
            .as_u64()
            .ok_or_else(|| Error::internal("GitHub's installation has no id"))?;
        let body = json!({
            "repositories": [repo.name()],
            "permissions": {"contents": "write", "pull_requests": "write", "checks": "write", "statuses": "read", "metadata": "read"},
        });
        let answer = self
            .send(
                &jwt,
                "Bearer",
                reqwest::Method::POST,
                &format!("/app/installations/{id}/access_tokens"),
                Some(body),
            )
            .await?;
        let v = ok(&answer, "mint an installation token")?;
        let token = v["token"]
            .as_str()
            .ok_or_else(|| Error::internal("GitHub's installation token answer has no token"))?
            .to_owned();
        let expires = v["expires_at"]
            .as_str()
            .and_then(|t| t.parse::<jiff::Timestamp>().ok())
            .map_or(now + 3000, jiff::Timestamp::as_second);
        self.lock_tokens()
            .insert(repo.key(), (token.clone(), expires));
        Ok(token)
    }

    fn lock_tokens(&self) -> std::sync::MutexGuard<'_, HashMap<String, (String, i64)>> {
        self.tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn send(
        &self,
        credential: &str,
        scheme: &str,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), Error> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.api))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("Authorization", format!("{scheme} {credential}"));
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| Error::Unanswered(format!("GitHub {path}: {e}")))?;
        let status = resp.status().as_u16();
        let text = resp
            .text()
            .await
            .map_err(|e| Error::Unanswered(format!("GitHub {path}: {e}")))?;
        let value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        Ok((status, value))
    }

    async fn call(
        &self,
        repo: &RepoName,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), Error> {
        let token = self.token(repo).await?;
        self.send(&token, "token", method, path, body).await
    }
}

/// The JSON of a 2xx answer, else a refusal naming what was being done and GitHub's message.
fn ok<'a>(answer: &'a (u16, Value), doing: &str) -> Result<&'a Value, Error> {
    if (200..300).contains(&answer.0) {
        Ok(&answer.1)
    } else {
        Err(Error::refused(format!(
            "GitHub refused to {doing}: {} {}",
            answer.0,
            message(&answer.1)
        )))
    }
}

fn message(v: &Value) -> String {
    v["message"]
        .as_str()
        .map_or_else(|| v.to_string(), str::to_owned)
}

impl Forge for GithubApp {
    fn git_token<'a>(&'a self, repo: &'a RepoName) -> BoxFuture<'a, Result<Option<String>, Error>> {
        Box::pin(async move { self.token(repo).await.map(Some) })
    }

    fn open_pulls<'a>(
        &'a self,
        repo: &'a RepoName,
        base: &'a str,
    ) -> BoxFuture<'a, Result<Vec<Pull>, Error>> {
        Box::pin(async move {
            let base_q = utf8_percent_encode(base, SEGMENT);
            let mut out = Vec::new();
            for page in 1..=10 {
                let path = format!(
                    "/repos/{repo}/pulls?state=open&base={base_q}&per_page=100&page={page}"
                );
                let answer = self.call(repo, reqwest::Method::GET, &path, None).await?;
                let items = ok(&answer, "list pull requests")?
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let n = items.len();
                for item in &items {
                    out.push(pull_of(item)?);
                }
                if n < 100 {
                    break;
                }
            }
            Ok(out)
        })
    }

    fn pull<'a>(&'a self, repo: &'a RepoName, number: u64) -> BoxFuture<'a, Result<Pull, Error>> {
        Box::pin(async move {
            let answer = self
                .call(
                    repo,
                    reqwest::Method::GET,
                    &format!("/repos/{repo}/pulls/{number}"),
                    None,
                )
                .await?;
            pull_of(ok(&answer, &format!("read pull request #{number}"))?)
        })
    }

    fn checks<'a>(
        &'a self,
        repo: &'a RepoName,
        sha: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CheckState>, Error>> {
        Box::pin(async move {
            let status = self
                .call(
                    repo,
                    reqwest::Method::GET,
                    &format!("/repos/{repo}/commits/{sha}/status?per_page=100"),
                    None,
                )
                .await?;
            let runs = self
                .call(
                    repo,
                    reqwest::Method::GET,
                    &format!("/repos/{repo}/commits/{sha}/check-runs?per_page=100"),
                    None,
                )
                .await?;
            Ok(ci::from_github(
                ok(&status, "read statuses")?,
                ok(&runs, "read check runs")?,
            ))
        })
    }

    fn merge<'a>(
        &'a self,
        repo: &'a RepoName,
        number: u64,
        head: &'a str,
        title: &'a str,
        message_text: &'a str,
    ) -> BoxFuture<'a, MergeAnswer> {
        Box::pin(async move {
            let body = if message_text.is_empty() {
                json!({"merge_method": "squash", "sha": head, "commit_title": title})
            } else {
                json!({"merge_method": "squash", "sha": head, "commit_title": title, "commit_message": message_text})
            };
            let path = format!("/repos/{repo}/pulls/{number}/merge");
            match self
                .call(repo, reqwest::Method::PUT, &path, Some(body))
                .await
            {
                Err(e) => MergeAnswer::Failed(e.message().to_owned()),
                Ok((200, v)) => match v.get("sha").and_then(Value::as_str) {
                    Some(sha) => MergeAnswer::Merged(sha.to_owned()),
                    None => MergeAnswer::Failed(format!(
                        "GitHub merged #{number} but named no commit: {v}"
                    )),
                },
                Ok((409, v)) => MergeAnswer::HeadMoved(message(&v)),
                Ok((405 | 422, v)) => MergeAnswer::NotMergeable(message(&v)),
                Ok((status, v)) => MergeAnswer::Failed(format!("{status} {}", message(&v))),
            }
        })
    }

    fn check_run<'a>(
        &'a self,
        repo: &'a RepoName,
        head: &'a str,
        id: Option<u64>,
        run: &'a CheckRun,
    ) -> BoxFuture<'a, Result<u64, Error>> {
        Box::pin(async move {
            let output = json!({"title": run.title, "summary": run.summary});
            let body = match run.conclusion {
                Some(c) => {
                    json!({"name": CHECK_NAME, "head_sha": head, "status": run.status, "conclusion": c, "output": output})
                }
                None => {
                    json!({"name": CHECK_NAME, "head_sha": head, "status": run.status, "output": output})
                }
            };
            let answer = match id {
                Some(id) => {
                    self.call(
                        repo,
                        reqwest::Method::PATCH,
                        &format!("/repos/{repo}/check-runs/{id}"),
                        Some(body),
                    )
                    .await?
                }
                None => {
                    self.call(
                        repo,
                        reqwest::Method::POST,
                        &format!("/repos/{repo}/check-runs"),
                        Some(body),
                    )
                    .await?
                }
            };
            ok(&answer, "write écluse's check run")?["id"]
                .as_u64()
                .ok_or_else(|| Error::internal("GitHub's check run has no id"))
        })
    }

    fn comment<'a>(
        &'a self,
        repo: &'a RepoName,
        number: u64,
        body: &'a str,
    ) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let path = format!("/repos/{repo}/issues/{number}/comments");
            let answer = self
                .call(
                    repo,
                    reqwest::Method::POST,
                    &path,
                    Some(json!({"body": body})),
                )
                .await?;
            ok(&answer, "comment").map(drop)
        })
    }

    fn remove_label<'a>(
        &'a self,
        repo: &'a RepoName,
        number: u64,
        label: &'a str,
    ) -> BoxFuture<'a, Result<(), Error>> {
        Box::pin(async move {
            let path = format!(
                "/repos/{repo}/issues/{number}/labels/{}",
                utf8_percent_encode(label, SEGMENT)
            );
            let answer = self
                .call(repo, reqwest::Method::DELETE, &path, None)
                .await?;
            if answer.0 == 404 {
                return Ok(());
            }
            ok(&answer, "remove the label").map(drop)
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_pull_request_reads_from_githubs_json() {
        let v = json!({
            "number": 12, "state": "open", "draft": false, "merged_at": null,
            "head": {"sha": "abc"}, "base": {"ref": "main"},
            "title": "feat(x): y", "body": null,
            "labels": [{"name": "queue"}, {"name": "bug"}],
            "merge_commit_sha": "test-merge-sha"
        });
        let p = pull_of(&v).unwrap();
        assert!(p.open && !p.merged && !p.draft);
        assert_eq!(
            (p.number, p.head_sha.as_str(), p.base_ref.as_str()),
            (12, "abc", "main")
        );
        assert_eq!(p.labels, ["queue", "bug"]);
        assert_eq!(
            p.merge_commit_sha, None,
            "an open pull request's merge_commit_sha is GitHub's test merge"
        );
        let merged = json!({"number": 1, "state": "closed", "merged_at": "2026-12-16T10:00:00Z",
            "head": {"sha": "h"}, "base": {"ref": "main"}, "merge_commit_sha": "m"});
        let p = pull_of(&merged).unwrap();
        assert!(p.merged && !p.open);
        assert_eq!(p.merge_commit_sha.as_deref(), Some("m"));
        assert!(pull_of(&json!({"number": 1})).is_err());
    }

    #[test]
    fn a_missing_app_names_the_registration_step() {
        let tmp = tempfile::tempdir().unwrap();
        let e = GithubApp::from_dir(tmp.path()).unwrap_err();
        assert!(
            e.message().contains("exchange.sh --app ecluse"),
            "{}",
            e.message()
        );
    }
}
