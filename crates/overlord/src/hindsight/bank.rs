//! Overlord memory in the user's Hindsight server: one bank per workspace key, never the user's
//! `personal` or `work` banks.
//!
//! Endpoint and bearer come from the `hindsight` entry of `<agent dir>/mcp.json`, the one sessions use as MCP tools:
//! its URL is `<api>/mcp/<bank>/`, and its Authorization header is a `!` shell command resolved at call time, so the
//! key never lands in this code, the db, mail or logs.
//!
//! TS's module-level `useMcpConfig` is [`Bank::config`]: a test builds its own [`Bank`] over its mcp.json, production
//! reads [`mcp_config_path`]. A failing call is [`Error::Internal`] (TS's plain `Error`);
//! [`as_verb`] makes it the verb's refusal.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use overlord_core::compare::compare_strings;
use overlord_core::http::{HttpClient, encode_uri_component};
use overlord_core::json::{js_trim, slice_utf16, stringify};
use overlord_core::{Env, Error, Exec};
use serde_json::{Map, Value, json};

use crate::mcp::{mcp_config_path, mcp_server};

/// The mcp.json entry the bank talks to.
pub const SERVER: &str = "hindsight";
/// Hooks: a dispatch must not stall on a slow recall.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// `overlord memory`: a recall waits on the server's embedding call, whose tail reached 40 s.
pub const VERB_TIMEOUT: Duration = Duration::from_secs(120);
pub const CONTEXT_FACTS: usize = 8;

/// How much of a failing reply's body the error quotes, in UTF-16 code units (`raw.slice(0, 200)`).
const BODY_QUOTE_MAX: usize = 200;

/// `/perso/overlord` → `overlord-perso-overlord`.
pub fn bank_id(key: &str) -> String {
    format!("overlord-{}", key.trim_matches('/').replace('/', "-"))
}

/// The bank's id as one URL path segment: a key may hold `?`, `#` or a space.
fn bank_path(key: &str) -> String {
    encode_uri_component(&bank_id(key))
}

/// The API base (the server URL before `/mcp/`) and its headers, `!` values resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub api: String,
    pub headers: Vec<(String, String)>,
}

/// The `hindsight` server of the config at `config`, resolved at call time; `overlord_exe` is the header commands'
/// `OVERLORD_EXE`.
pub fn endpoint(config: &Path, exec: &dyn Exec, overlord_exe: &str) -> Result<Endpoint, Error> {
    let server =
        mcp_server(SERVER, config, exec, overlord_exe).map_err(|e| Error::internal(e.message()))?;
    let api = server
        .url
        .split("/mcp/")
        .next()
        .unwrap_or(&server.url)
        .to_owned();
    Ok(Endpoint {
        api,
        headers: server.headers,
    })
}

/// The bank's client: where the config is, how its header commands run (and the `OVERLORD_EXE` they see), and the
/// HTTP client.
#[derive(Debug, Clone)]
pub struct Bank {
    pub http: HttpClient,
    pub exec: Arc<dyn Exec>,
    pub config: PathBuf,
    pub overlord_exe: String,
}

impl Bank {
    /// Production: `<agent dir>/mcp.json`.
    pub fn of(env: &Env, exec: Arc<dyn Exec>) -> Result<Bank, Error> {
        Ok(Bank {
            http: HttpClient::new(env)?,
            exec,
            config: mcp_config_path(env),
            overlord_exe: crate::omp::overlord_exe(env),
        })
    }

    async fn endpoint(&self) -> Result<Endpoint, Error> {
        let (config, exec) = (self.config.clone(), Arc::clone(&self.exec));
        let overlord_exe = self.overlord_exe.clone();
        tokio::task::spawn_blocking(move || endpoint(&config, exec.as_ref(), &overlord_exe))
            .await
            .map_err(Error::internal)?
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Value, Error> {
        let Endpoint { api, headers } = self.endpoint().await?;
        let mut sent: Vec<(&str, &str)> = headers
            .iter()
            .filter(|(name, _)| {
                !name.eq_ignore_ascii_case("content-type")
                    && !name.eq_ignore_ascii_case("user-agent")
            })
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        // Cloudflare answers 403 / error 1010 to a generic User-Agent.
        sent.push(("Content-Type", "application/json"));
        sent.push(("User-Agent", "overlord/1"));
        let reply = self
            .http
            .send(
                method,
                &format!("{api}/v1/default/banks/{path}"),
                &sent,
                body.map(stringify),
                Some(timeout),
            )
            .await
            .map_err(|e| Error::internal(format!("hindsight {method} {path}: {e}")))?;
        if !reply.ok() {
            let shown = stringify(&Value::from(slice_utf16(&reply.body, BODY_QUOTE_MAX)));
            return Err(Error::internal(format!(
                "hindsight {method} {path}: HTTP {} {shown}",
                reply.status
            )));
        }
        if js_trim(&reply.body).is_empty() {
            return Ok(json!({}));
        }
        Ok(serde_json::from_str(&reply.body)?)
    }

    /// Create the workspace's bank, or update its name and mission (idempotent).
    pub async fn ensure_bank(&self, key: &str) -> Result<Value, Error> {
        let body = json!({
            "name": format!("workspace {key}"),
            "mission": format!(
                "Shared memory of the {key} agent swarm working for the user: subject outcomes, \
                 lead decisions, the user's answers, approved channel facts, and facts about the user."
            ),
        });
        self.request("PUT", &bank_path(key), Some(&body), TIMEOUT)
            .await
    }

    /// Store `items`. Extraction is an LLM call: without `wait` the server answers before it runs.
    pub async fn retain(
        &self,
        key: &str,
        items: Vec<Value>,
        wait: bool,
        timeout: Duration,
    ) -> Result<Value, Error> {
        let body = json!({ "async": !wait, "items": items });
        self.request(
            "POST",
            &format!("{}/memories", bank_path(key)),
            Some(&body),
            timeout,
        )
        .await
    }

    /// The `results` of a recall (absent: none). `tags` filter only when some are given.
    pub async fn recall(
        &self,
        key: &str,
        query: &str,
        tags: &[String],
        max_tokens: i64,
        timeout: Duration,
    ) -> Result<Vec<Map<String, Value>>, Error> {
        let mut body = Map::new();
        body.insert("max_tokens".to_owned(), Value::from(max_tokens));
        body.insert("query".to_owned(), Value::from(query));
        if !tags.is_empty() {
            body.insert("tags".to_owned(), json!(tags));
            body.insert("tags_match".to_owned(), Value::from("any"));
        }
        let path = format!("{}/memories/recall", bank_path(key));
        let out = self
            .request("POST", &path, Some(&Value::Object(body)), timeout)
            .await?;
        results_of(&out).map_err(|why| Error::internal(format!("hindsight POST {path}: {why}")))
    }
}

/// `resultsSchema.parse(out).results ?? []`: an object whose `results`, when present, is a list of objects.
fn results_of(out: &Value) -> Result<Vec<Map<String, Value>>, String> {
    let Value::Object(fields) = out else {
        return Err("unexpected reply: expected an object".to_owned());
    };
    match fields.get("results") {
        None => Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|r| match r {
                Value::Object(record) => Ok(record.clone()),
                _ => Err("unexpected reply: results: expected a list of objects".to_owned()),
            })
            .collect(),
        Some(_) => Err("unexpected reply: results: expected a list".to_owned()),
    }
}

/// `memory init` prints the bank id first, then whatever `ensure_bank` answered.
pub fn bank_summary(key: &str, value: Value) -> Result<Value, Error> {
    let Value::Object(fields) = value else {
        return Err(Error::internal(
            "hindsight: the bank's reply is not an object",
        ));
    };
    let mut out = Map::new();
    out.insert("bank".to_owned(), Value::from(bank_id(key)));
    out.extend(fields);
    Ok(Value::Object(out))
}

const RECALL_FIELDS: [&str; 5] = ["text", "type", "tags", "occurred_start", "document_id"];

/// Python's `r.get(k)` test: an empty list is just as absent as `""`, `0` and `false` (an empty object is kept).
fn present(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::String(text) => !text.is_empty(),
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::Array(list) => !list.is_empty(),
        Value::Bool(true) | Value::Object(_) => true,
    }
}

/// What `overlord memory recall` prints: the fields that are set, in this order.
pub fn recall_fields(results: &[Map<String, Value>]) -> Vec<Value> {
    results
        .iter()
        .map(|r| {
            let mut out = Map::new();
            for field in RECALL_FIELDS {
                if let Some(value) = r.get(field).filter(|v| present(v)) {
                    out.insert(field.to_owned(), value.clone());
                }
            }
            Value::Object(out)
        })
        .collect()
}

/// `memory retain`'s options over its `--file`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ItemOptions<'a> {
    pub document_id: Option<&'a str>,
    pub context: Option<&'a str>,
    pub tag: &'a [String],
}

/// `itemsFrom` after the read: `text` is either plain text (one item) or a JSON list of items.
pub fn items_from(text: &str, opts: &ItemOptions<'_>) -> Result<Vec<Value>, Error> {
    let source = match serde_json::from_str::<Value>(text) {
        Ok(Value::Array(list)) => list,
        _ => vec![json!({ "content": text })],
    };
    let mut items = source
        .into_iter()
        .map(|item| match item {
            Value::Object(fields) => Ok(fields),
            _ => Err(Error::refused("--file: every item is a JSON object")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let single = items.len() == 1;
    for item in &mut items {
        if let Some(id) = opts.document_id.filter(|id| !id.is_empty())
            && single
            && !item.contains_key("document_id")
        {
            item.insert("document_id".to_owned(), Value::from(id));
        }
        if let Some(context) = opts.context.filter(|c| !c.is_empty())
            && !item.contains_key("context")
        {
            item.insert("context".to_owned(), Value::from(context));
        }
        let mut tags: Vec<String> = Vec::new();
        let own = match item.get("tags") {
            Some(Value::Array(list)) => list.as_slice(),
            _ => &[],
        };
        let own = own.iter().filter_map(Value::as_str).map(str::to_owned);
        for tag in own.chain(opts.tag.iter().cloned()) {
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        tags.sort_by(|a, b| compare_strings(a, b));
        item.insert("tags".to_owned(), json!(tags));
    }
    Ok(items.into_iter().map(Value::Object).collect())
}

/// Hooks stay off for test keys (`/test/…`) and when `OVERLORD_HINDSIGHT=off`, so suites never reach the server.
pub fn hooks_enabled(env: &Env, key: &str) -> bool {
    env.get("OVERLORD_HINDSIGHT") != Some("off") && !key.starts_with("/test/")
}

/// A network or server failure becomes the verb's `{"error": …}` instead of a traceback.
pub fn as_verb(e: Error) -> Error {
    if e.is_refusal() {
        e
    } else {
        Error::refused(e.message())
    }
}
