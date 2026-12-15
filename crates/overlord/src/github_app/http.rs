//! The one seam to api.github.com the minter uses, so tests answer it with a fake GitHub.

use std::fmt::Debug;
use std::time::Duration;

use overlord_core::http::HttpClient;
use overlord_core::{Env, Error};
use serde_json::Value;

use crate::rpc::backend::BoxFuture;

/// GitHub's API root.
pub const API_ROOT: &str = "https://api.github.com";
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq)]
pub struct GithubRequest {
    pub post: bool,
    /// Without the API root, e.g. `/app/installations/7/access_tokens`.
    pub path: String,
    /// The App's JWT.
    pub bearer: String,
    pub body: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GithubResponse {
    pub status: u16,
    /// `Null` when GitHub's body was empty or not JSON.
    pub body: Value,
}

pub trait GithubHttp: Send + Sync + Debug {
    fn send(&self, request: GithubRequest) -> BoxFuture<'_, GithubResponse>;
}

/// api.github.com through overlord's [`HttpClient`]: the environment's routes answer it in a test (a fake GitHub on
/// `https://api.github.com`), and a sealed test environment never reaches the network.
#[derive(Debug)]
pub struct EnvGithub {
    client: HttpClient,
}

impl EnvGithub {
    pub fn new(env: &Env) -> Result<EnvGithub, Error> {
        Ok(EnvGithub {
            client: HttpClient::new(env)?,
        })
    }
}

impl GithubHttp for EnvGithub {
    fn send(&self, request: GithubRequest) -> BoxFuture<'_, GithubResponse> {
        Box::pin(async move {
            let url = format!("{API_ROOT}{}", request.path);
            let authorization = format!("Bearer {}", request.bearer);
            let headers = [
                ("authorization", authorization.as_str()),
                ("accept", "application/vnd.github+json"),
                ("x-github-api-version", "2022-11-28"),
                ("content-type", "application/json"),
            ];
            let reply = self
                .client
                .raw(
                    if request.post { "POST" } else { "GET" },
                    &url,
                    &headers,
                    request.body.as_ref().map(Value::to_string),
                    Some(TIMEOUT),
                )
                .await
                .map_err(|e| {
                    Error::Unanswered(format!("GitHub did not answer {}: {e}", request.path))
                })?;
            Ok(GithubResponse {
                status: reply.status,
                body: serde_json::from_str(&reply.body).unwrap_or(Value::Null),
            })
        })
    }
}

/// api.github.com over TLS.
#[derive(Debug)]
pub struct ReqwestGithub {
    client: reqwest::Client,
    root: String,
}

impl ReqwestGithub {
    pub fn new(root: &str) -> Result<ReqwestGithub, Error> {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .user_agent("overlord")
            .build()
            .map_err(Error::internal)?;
        Ok(ReqwestGithub {
            client,
            root: root.trim_end_matches('/').to_owned(),
        })
    }
}

impl GithubHttp for ReqwestGithub {
    fn send(&self, request: GithubRequest) -> BoxFuture<'_, GithubResponse> {
        Box::pin(async move {
            let url = format!("{}{}", self.root, request.path);
            let builder = if request.post {
                self.client.post(&url)
            } else {
                self.client.get(&url)
            };
            let builder = builder
                .bearer_auth(&request.bearer)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28");
            let builder = match &request.body {
                Some(body) => builder.json(body),
                None => builder,
            };
            let response = builder.send().await.map_err(|e| {
                Error::Unanswered(format!("GitHub did not answer {}: {e}", request.path))
            })?;
            let status = response.status().as_u16();
            let text = response.text().await.map_err(|e| {
                Error::Unanswered(format!("GitHub's answer to {} was cut: {e}", request.path))
            })?;
            Ok(GithubResponse {
                status,
                body: serde_json::from_str(&text).unwrap_or(Value::Null),
            })
        })
    }
}
