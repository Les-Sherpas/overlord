//! What overlordd asks of the Woodpecker server itself, with the perso secret `WOODPECKER_TOKEN` (a personal token of a
//! user with push access to the repository): restart a pipeline, list a pipeline's failed steps, read a step's log. The
//! verdict itself comes from GitHub's commit statuses ([`super::github`]); these are only what the statuses cannot give.
//! The main-CI watch reads them for a red main, the slots pass ([`crate::merge::ci_red`]) for a red pull request head.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::http::HttpClient;
use overlord_core::{Env, Error};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::body::{SET_TOKEN, excerpt};
use super::github::PipelineRef;
use crate::secrets::{OVERLORD_SECRETS, read_secret};

/// A Woodpecker server and the token its API is called with.
pub struct WoodpeckerApi {
    pub http: HttpClient,
    /// `https://ci.example`, no trailing slash.
    pub server: String,
    pub token: String,
}

// By hand: a derived Debug would print the token.
impl std::fmt::Debug for WoodpeckerApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WoodpeckerApi")
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

/// The first failed step of one failed workflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedStep {
    /// The workflow's name (`linux-rust`), as its commit status names it.
    pub workflow: String,
    pub step: String,
    pub step_id: u64,
}

#[derive(Deserialize)]
struct PipelineJson {
    number: u64,
    #[serde(default)]
    workflows: Vec<WorkflowJson>,
}

#[derive(Deserialize)]
struct WorkflowJson {
    name: String,
    state: String,
    #[serde(default)]
    children: Vec<StepJson>,
}

#[derive(Deserialize)]
struct StepJson {
    id: u64,
    name: String,
    state: String,
}

#[derive(Deserialize)]
struct LogEntryJson {
    /// The line's bytes, base64 (Go's `[]byte`).
    #[serde(default)]
    data: Option<String>,
    /// 0 stdout, 1 stderr; 2 exit code, 3 metadata, 4 progress are not log text.
    #[serde(rename = "type", default)]
    kind: u8,
}

fn failed(state: &str) -> bool {
    matches!(state, "failure" | "error")
}

impl WoodpeckerApi {
    /// The API of `server` (`https://ci.example`, no trailing slash) with the perso secret `WOODPECKER_TOKEN`, read now;
    /// `None` when it is not set.
    pub fn open(env: &Env, server: &str, now: f64) -> Result<Option<WoodpeckerApi>, Error> {
        let Some(token) = read_secret(env, &OVERLORD_SECRETS.woodpecker_token, now)? else {
            return Ok(None);
        };
        Ok(Some(WoodpeckerApi {
            http: HttpClient::new(env)?,
            server: server.to_owned(),
            token: token.trim().to_owned(),
        }))
    }

    async fn call<T: DeserializeOwned>(&self, method: &str, path: &str) -> Result<T, Error> {
        let url = format!("{}/api/{path}", self.server);
        let auth = format!("Bearer {}", self.token);
        let reply = self
            .http
            .request(method, &url, &[("Authorization", &auth)], None)
            .await
            .map_err(|e| Error::internal(format!("woodpecker {method} {url}: {e}")))?;
        serde_json::from_value(reply).map_err(|e| {
            Error::internal(format!("woodpecker {method} {url}: malformed reply: {e}"))
        })
    }

    /// Restart a finished pipeline: Woodpecker runs it again as a new pipeline, whose number this returns.
    pub async fn restart(&self, pipeline: PipelineRef) -> Result<u64, Error> {
        let path = format!("repos/{}/pipelines/{}", pipeline.repo_id, pipeline.number);
        let restarted: PipelineJson = self.call("POST", &path).await?;
        Ok(restarted.number)
    }

    /// The first failed step of each failed workflow of the pipeline.
    pub async fn failed_steps(&self, pipeline: PipelineRef) -> Result<Vec<FailedStep>, Error> {
        let path = format!("repos/{}/pipelines/{}", pipeline.repo_id, pipeline.number);
        let read: PipelineJson = self.call("GET", &path).await?;
        Ok(read
            .workflows
            .into_iter()
            .filter(|w| failed(&w.state))
            .filter_map(|w| {
                let step = w.children.into_iter().find(|s| failed(&s.state))?;
                Some(FailedStep {
                    workflow: w.name,
                    step: step.name,
                    step_id: step.id,
                })
            })
            .collect())
    }

    /// One step's log text, its lines joined.
    pub async fn step_log(&self, pipeline: PipelineRef, step_id: u64) -> Result<String, Error> {
        let path = format!(
            "repos/{}/logs/{}/{step_id}",
            pipeline.repo_id, pipeline.number
        );
        let entries: Vec<LogEntryJson> = self.call("GET", &path).await?;
        let mut lines = Vec::new();
        for data in entries
            .into_iter()
            .filter(|e| e.kind <= 1)
            .filter_map(|e| e.data)
        {
            let bytes = STANDARD.decode(&data).map_err(|e| {
                Error::internal(format!("woodpecker log {path}: a line is not base64: {e}"))
            })?;
            lines.push(
                String::from_utf8_lossy(&bytes)
                    .trim_end_matches('\n')
                    .to_owned(),
            );
        }
        Ok(lines.join("\n"))
    }
}

/// The first failed step of `workflow` in `pipeline` and at most `lines` lines of that step's log around its cause
/// ([`excerpt`]), read from Woodpecker; what could not be read is said instead of the log, and no step is named.
pub async fn failed_step_log(
    woodpecker: Option<&WoodpeckerApi>,
    workflow: &str,
    pipeline: PipelineRef,
    lines: usize,
) -> (Option<String>, String) {
    let Some(api) = woodpecker else {
        return (
            None,
            format!("(log unavailable: overlordd has no Woodpecker token. {SET_TOKEN})"),
        );
    };
    let steps = match api.failed_steps(pipeline).await {
        Ok(steps) => steps,
        Err(e) => return (None, format!("(log unavailable: {})", e.message())),
    };
    let Some(step) = steps.into_iter().find(|s| s.workflow == workflow) else {
        return (
            None,
            "(log unavailable: Woodpecker lists no failed step in this workflow)".to_owned(),
        );
    };
    let log = match api.step_log(pipeline, step.step_id).await {
        Ok(log) => excerpt(&log, lines),
        Err(e) => format!("(log unavailable: {})", e.message()),
    };
    (Some(step.step), log)
}
