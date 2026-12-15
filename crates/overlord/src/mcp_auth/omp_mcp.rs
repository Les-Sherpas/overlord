//! MCP logins are omp's: its credential store (`agent.db`), its refresh on connect, its login flow. This module drives
//! omp through its typed RPC (`omp --mode rpc`), one contained process each time, and reads only the frames omp's wire
//! schema defines (`packages/coding-agent/src/modes/rpc/wire/mcp.ts` of the Les-Sherpas omp fork, from
//! 19.4.9-spare.2): no text omp prints for people is read.
//!
//! - [`ask`]: whether each server connects, from omp's `mcp_test` answer (omp renews an expiring token before it
//!   connects, and answers `needs_login` when the server refused it with an authentication challenge);
//! - [`OmpLogin`]: omp's own login (`mcp_reauth` with `openBrowser: false`): its authorization URL at once, then the one
//!   `mcp_reauth_result` frame that ends it. omp listens for the browser's redirect on this machine's loopback
//!   (`oauth.callbackPort` of the entry, else omp's default) for as long as the login runs.

use std::collections::HashMap;
use std::process::Stdio;
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Env, Error};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use super::login::{LoginEnd, LoginRunner, StartedLogin};
use crate::config::stored::TITLES_MODEL_DEFAULT;
use crate::model::failure_reason;
use crate::omp::{Contained, OVERLORD_EXE_VAR, contained, omp_program, overlord_exe};
use crate::rpc::backend::BoxFuture;

/// How long omp may take to connect and answer for every server asked about.
const OMP_BOUND: Duration = Duration::from_secs(60);

/// omp's settings for this process: its MCP servers run in it, not in omp's shared daemon.
const OVERLAY: &str = "mcp:\n  shared: false\n";

/// The omp that has the typed MCP commands, named in what a run says when omp refuses them.
const TYPED_OMP: &str = "omp ≥ 19.4.9-spare.2 (the Les-Sherpas fork)";

/// What omp's connection to a server says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// It connected: no login needed. `tools`: how many tools omp listed for it, when it said.
    Open { tools: Option<u32> },
    /// It refused with an authentication challenge: it needs a login.
    NeedsLogin,
    /// Anything else: omp's words.
    Failed(String),
}

/// A stdout frame of `omp --mode rpc` this module reads (wire schema `RpcResponse`, `McpReauthResultEvent`); every
/// other frame (`ready`, notifications) is `Other`.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Frame {
    Response(Response),
    McpReauthResult(McpReauthResultEvent),
    #[serde(other)]
    Other,
}

/// omp's answer to one command: `data` on success, `error` (display text) on a refusal.
#[derive(Debug, Deserialize)]
struct Response {
    command: String,
    success: bool,
    #[serde(default)]
    data: Option<Value>,
    #[serde(default)]
    error: Option<String>,
}

/// Wire `McpTestFailure` / `McpReauthFailure`: `message` is display text; nothing here branches on `code`.
#[derive(Debug, Deserialize)]
struct Failure {
    message: String,
}

/// Wire `mcp_test` result.
#[derive(Debug, Deserialize)]
struct McpTestData {
    servers: Vec<McpServerTest>,
}

/// Wire `McpServerTest`.
#[derive(Debug, Deserialize)]
struct McpServerTest {
    name: String,
    state: McpTestState,
    #[serde(default)]
    tools: Option<u32>,
    #[serde(default)]
    reason: Option<Failure>,
}

/// Wire `McpTestState`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum McpTestState {
    Open,
    NeedsLogin,
    Failed,
}

/// Wire `mcp_reauth` result.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpReauthStart {
    state: McpReauthStartState,
    #[serde(default)]
    authorization_url: Option<String>,
    #[serde(default)]
    reason: Option<Failure>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum McpReauthStartState {
    Started,
    Failed,
}

/// Wire `McpReauthResultEvent`: exactly one follows a `started` answer.
#[derive(Debug, Deserialize)]
struct McpReauthResultEvent {
    name: String,
    state: McpReauthEndState,
    #[serde(default)]
    reason: Option<Failure>,
    #[serde(default)]
    connection: Option<McpConnectionState>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum McpReauthEndState {
    Completed,
    Failed,
}

/// Wire `McpConnectionState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum McpConnectionState {
    Connected,
    Connecting,
    Disconnected,
}

/// One stdout line as a frame; a line the wire schema does not describe is an error naming it.
fn frame_of(line: &str) -> Result<Frame, String> {
    serde_json::from_str(line)
        .map_err(|e| format!("omp printed a frame its wire schema does not describe ({e}): {line}"))
}

/// omp's answer for each of `servers` (names in `mcp.json`), by name. A name omp gave no answer for is a
/// [`Probe::Failed`] saying so.
pub async fn ask(env: &Env, exec: &dyn Exec, servers: &[String]) -> HashMap<String, Probe> {
    if servers.is_empty() {
        return HashMap::new();
    }
    let (kept, mut answers): (Vec<&String>, HashMap<String, Probe>) = (
        servers.iter().filter(|name| !name.contains(',')).collect(),
        servers
            .iter()
            .filter(|name| name.contains(','))
            .map(|name| {
                (
                    name.clone(),
                    Probe::Failed("omp's --only-mcp cannot name a server with a comma".to_owned()),
                )
            })
            .collect(),
    );
    if kept.is_empty() {
        return answers;
    }
    let ran = match run(env, exec, &kept).await {
        Ok(ran) => ran,
        Err(e) => {
            let why = e.message().to_owned();
            answers.extend(
                kept.into_iter()
                    .map(|n| (n.clone(), Probe::Failed(why.clone()))),
            );
            return answers;
        }
    };
    let silent = if ran.timed_out {
        format!("omp did not answer within {} s", OMP_BOUND.as_secs())
    } else {
        failure_reason(&ran.err, ran.code)
    };
    let mut said = match tested(&ran.out) {
        Ok(said) => said,
        Err(why) => {
            answers.extend(
                kept.into_iter()
                    .map(|n| (n.clone(), Probe::Failed(why.clone()))),
            );
            return answers;
        }
    };
    for name in kept {
        let probe = said
            .remove(name.as_str())
            .unwrap_or_else(|| Probe::Failed(format!("omp gave no answer for {name}: {silent}")));
        answers.insert(name.clone(), probe);
    }
    answers
}

async fn run(
    env: &Env,
    exec: &dyn Exec,
    servers: &[&String],
) -> Result<overlord_core::exec::Ran, Error> {
    let program = omp_program(env);
    let dir = tempfile::Builder::new()
        .prefix("overlord-mcp-test-")
        .tempdir_in(env.tmpdir())
        .map_err(|e| Error::internal(format!("a temp dir for omp: {e}")))?;
    let overlay = dir.path().join("overlay.yml");
    std::fs::write(&overlay, OVERLAY)
        .map_err(|e| Error::internal(format!("an overlay for omp: {e}")))?;
    let names = servers
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let command = serde_json::json!({"id": "mcp_test", "type": "mcp_test", "names": servers});
    let Contained { env: vars, unset } = contained(env);
    let mut call = Call::new(std::iter::once(program.clone()).chain(omp_argv(&overlay, &names)))
        .cwd(dir.path())
        .stdin(format!("{command}\n"))
        // `mcp_test` runs beside omp's input loop, which cancels it once stdin ends: stdin stays open until it answered.
        .stdin_until(answered)
        .timeout(OMP_BOUND)
        .env_add(OVERLORD_EXE_VAR, overlord_exe(env))
        .env_add("OMP_MCP_STARTUP_TIMEOUT_MS", "0");
    for (name, value) in vars {
        call = call.env_add(&name, value);
    }
    for name in unset {
        call = call.env_remove(name);
    }
    let ran = exec.run_async(&call).await;
    if ran.program_missing() {
        return Err(Error::internal(crate::omp::omp_not_found(&program)));
    }
    Ok(ran)
}

/// Whether omp's complete stdout lines so far hold its `mcp_test` response (or a line its wire schema does not describe,
/// which ends the run as well).
fn answered(stdout: &[u8]) -> bool {
    let complete = stdout
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(&[][..], |end| stdout.get(..end).unwrap_or_default());
    !matches!(tested(&String::from_utf8_lossy(complete)), Ok(said) if said.is_empty())
}

/// The servers omp's `mcp_test` response speaks of, by name; no response yet is an empty map. A refused command or a
/// response the wire schema does not describe is the error every server gets.
fn tested(stdout: &str) -> Result<HashMap<String, Probe>, String> {
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        let Frame::Response(response) = frame_of(line)? else {
            continue;
        };
        if response.command != "mcp_test" {
            continue;
        }
        if !response.success {
            return Err(refused("mcp_test", response.error));
        }
        let data: McpTestData = serde_json::from_value(response.data.unwrap_or_default())
            .map_err(|e| format!("omp's mcp_test answer does not fit its wire schema: {e}"))?;
        return Ok(data
            .servers
            .into_iter()
            .map(|server| {
                let probe =
                    match server.state {
                        McpTestState::Open => Probe::Open {
                            tools: server.tools,
                        },
                        McpTestState::NeedsLogin => Probe::NeedsLogin,
                        McpTestState::Failed => Probe::Failed(server.reason.map_or_else(
                            || "omp gave no reason".to_owned(),
                            |reason| reason.message,
                        )),
                    };
                (server.name, probe)
            })
            .collect());
    }
    Ok(HashMap::new())
}

/// What a command omp refused says: its error, verbatim, and the omp that has the command.
fn refused(command: &str, error: Option<String>) -> String {
    format!(
        "omp refused {command} ({TYPED_OMP} has it): {}",
        error.unwrap_or_else(|| "no reason given".to_owned())
    )
}

/// How long omp may take to answer `mcp_reauth`: its start, the server's discovery.
const URL_BOUND: Duration = Duration::from_secs(60);
/// omp waits five minutes for the browser; this waits a little longer for its verdict.
const LOGIN_BOUND: Duration = Duration::from_secs(330);

/// What one stdout line of a login's omp says.
#[derive(Debug, PartialEq, Eq)]
enum LoginFrame {
    /// omp waits at this authorization URL.
    Started(String),
    /// omp could not start the login: its words.
    Refused(String),
    /// The login ended.
    Ended(LoginEnd),
    /// Nothing about this login.
    Other,
}

/// How one stdout line bears on the login to `name`.
fn login_frame(line: &str, name: &str) -> Result<LoginFrame, String> {
    if line.trim().is_empty() {
        return Ok(LoginFrame::Other);
    }
    Ok(match frame_of(line)? {
        Frame::Response(response) if response.command == "mcp_reauth" => {
            if !response.success {
                return Ok(LoginFrame::Refused(refused("mcp_reauth", response.error)));
            }
            let start: McpReauthStart = serde_json::from_value(response.data.unwrap_or_default())
                .map_err(|e| {
                format!("omp's mcp_reauth answer does not fit its wire schema: {e}")
            })?;
            match (start.state, start.authorization_url) {
                (McpReauthStartState::Started, Some(url)) => LoginFrame::Started(url),
                (McpReauthStartState::Started, None) => {
                    return Err("omp started the login without an authorization URL".to_owned());
                }
                (McpReauthStartState::Failed, _) => LoginFrame::Refused(start.reason.map_or_else(
                    || "omp could not start the login".to_owned(),
                    |reason| reason.message,
                )),
            }
        }
        Frame::McpReauthResult(result) if result.name == name => {
            LoginFrame::Ended(match result.state {
                McpReauthEndState::Completed => LoginEnd::Done {
                    connected: result.connection == Some(McpConnectionState::Connected),
                },
                McpReauthEndState::Failed => LoginEnd::Failed(
                    result
                        .reason
                        .map_or_else(|| "omp gave no reason".to_owned(), |reason| reason.message),
                ),
            })
        }
        _ => LoginFrame::Other,
    })
}

/// [`LoginRunner`] through a contained `omp --mode rpc` per login.
#[derive(Debug, Clone, Copy, Default)]
pub struct OmpLogin;

impl LoginRunner for OmpLogin {
    fn start<'a>(&'a self, env: &'a Env, name: &'a str) -> BoxFuture<'a, StartedLogin> {
        Box::pin(start_login(env, name))
    }
}

/// omp's output, a line at a time.
type OmpLines = tokio::io::Lines<BufReader<tokio::process::ChildStdout>>;

/// A login's omp, started and asked for the login: the child, its stdin (open for as long as the login runs) and its
/// output.
struct LoginChild {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: OmpLines,
}

/// Start omp's login to the server `name` of `mcp.json`: the authorization URL omp answers, once it does, and the
/// login's end. omp opens no browser (`openBrowser: false`); its stdin stays open, and omp keeps the login, until the
/// end is read or dropped (dropping it kills that omp).
async fn start_login(env: &Env, name: &str) -> Result<StartedLogin, Error> {
    if name.contains(',') {
        return Err(Error::refused(
            "omp's --only-mcp cannot name a server with a comma",
        ));
    }
    let dir = tempfile::Builder::new()
        .prefix("overlord-mcp-login-")
        .tempdir_in(env.tmpdir())
        .map_err(|e| Error::internal(format!("a temp dir for omp: {e}")))?;
    let LoginChild {
        child,
        stdin,
        mut lines,
    } = spawn_login_child(env, name, dir.path()).await?;
    let authorization_url = await_authorization_url(&mut lines, name).await?;
    let name = name.to_owned();
    let ended = Box::pin(async move {
        // The temp dir, the child and its stdin live until the login ends: omp cancels a login whose stdin closed.
        let _keep = (dir, stdin);
        let mut child = child;
        let end = await_login_end(lines, &name).await;
        child.start_kill().ok();
        end
    });
    Ok(StartedLogin {
        authorization_url,
        ended,
    })
}

/// A contained `omp --mode rpc` in `dir` connecting only `name`, sent the `mcp_reauth` frame.
async fn spawn_login_child(
    env: &Env,
    name: &str,
    dir: &std::path::Path,
) -> Result<LoginChild, Error> {
    let overlay = dir.join("overlay.yml");
    std::fs::write(&overlay, OVERLAY)
        .map_err(|e| Error::internal(format!("an overlay for omp: {e}")))?;
    let program = omp_program(env);
    let Contained { env: vars, unset } = contained(env);
    let mut command = tokio::process::Command::new(&program);
    command
        .args(omp_argv(&overlay, name))
        .env_clear()
        .envs(env.vars())
        .envs(vars)
        .env(OVERLORD_EXE_VAR, overlord_exe(env))
        .env("OMP_MCP_STARTUP_TIMEOUT_MS", "0")
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for name in unset {
        command.env_remove(name);
    }
    let mut child = command.spawn().map_err(|e| {
        Error::internal(format!(
            "omp ({program}) did not start: {e}; {}",
            crate::omp::OMP_INSTALL
        ))
    })?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Error::internal("omp's pipes were not opened"));
    };
    let frame = serde_json::json!({"id": "mcp_reauth", "type": "mcp_reauth", "name": name, "openBrowser": false});
    stdin
        .write_all(format!("{frame}\n").as_bytes())
        .await
        .map_err(|e| Error::internal(format!("omp's stdin: {e}")))?;
    Ok(LoginChild {
        child,
        stdin,
        lines: BufReader::new(stdout).lines(),
    })
}

/// The authorization URL omp answers `mcp_reauth` with, within [`URL_BOUND`]; its refusal, an unreadable output or an
/// omp that ends first are errors.
async fn await_authorization_url(lines: &mut OmpLines, name: &str) -> Result<String, Error> {
    tokio::time::timeout(URL_BOUND, async {
        while let Some(line) = lines
            .next_line()
            .await
            .map_err(|e| Error::internal(format!("omp's output: {e}")))?
        {
            match login_frame(&line, name).map_err(Error::internal)? {
                LoginFrame::Started(url) => return Ok(url),
                LoginFrame::Refused(why) => return Err(Error::refused(format!("{name}: {why}"))),
                LoginFrame::Ended(_) | LoginFrame::Other => {}
            }
        }
        Err(Error::internal("omp ended before it answered mcp_reauth"))
    })
    .await
    .map_err(|_| {
        Error::internal(format!(
            "omp did not answer mcp_reauth within {} s",
            URL_BOUND.as_secs()
        ))
    })?
}

/// How the login ends, as omp reports it within [`LOGIN_BOUND`]; anything else (no end, an omp that ends first, a frame
/// that does not fit) is a failed login, never an error.
async fn await_login_end(mut lines: OmpLines, name: &str) -> LoginEnd {
    tokio::time::timeout(LOGIN_BOUND, async {
        while let Ok(Some(line)) = lines.next_line().await {
            match login_frame(&line, name) {
                Ok(LoginFrame::Ended(end)) => return end,
                Err(why) => return LoginEnd::Failed(why),
                Ok(_) => {}
            }
        }
        LoginEnd::Failed("omp ended before the login finished".to_owned())
    })
    .await
    .unwrap_or_else(|_| {
        LoginEnd::Failed(format!(
            "omp did not end the login within {} s",
            LOGIN_BOUND.as_secs()
        ))
    })
}

/// The flags every contained omp here starts with (see [`ask`]), connecting only `server`.
fn omp_argv(overlay: &std::path::Path, server: &str) -> Vec<String> {
    [
        "--mode",
        "rpc",
        "--no-session",
        "--model",
        TITLES_MODEL_DEFAULT,
        "--config",
        &overlay.to_string_lossy(),
        "--no-extensions",
        "--no-skills",
        "--no-rules",
        "--no-context-files",
        "--no-lsp",
        "--no-title",
        "--only-mcp",
        server,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// omp's `mcp_test` response for `servers` (wire `McpServerTest` objects), as one stdout line after its `ready` frame.
#[cfg(test)]
pub(crate) fn omp_tested(servers: &[Value]) -> String {
    [
        serde_json::json!({"type": "ready", "protocolVersion": 1}),
        serde_json::json!({"id": "mcp_test", "type": "response", "command": "mcp_test", "success": true, "data": {"servers": servers}}),
    ]
    .map(|frame| frame.to_string())
    .join("\n")
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used)]
mod tests {
    use super::{LoginEnd, LoginFrame, Probe, answered, login_frame, omp_tested, tested};
    use serde_json::json;

    #[test]
    fn omps_mcp_test_answer_reads_as_open_needs_login_or_its_reason_by_server() {
        let out = omp_tested(&[
            json!({"name": "google-maps", "state": "open", "tools": 18}),
            json!({"name": "notion-perso", "state": "needs_login", "reason": {"code": "auth_required", "message": "HTTP 401"}}),
            json!({"name": "down", "state": "failed", "reason": {"code": "connect_failed", "message": "fetch failed"}}),
        ]);
        let said = tested(&out).unwrap();
        assert_eq!(said["google-maps"], Probe::Open { tools: Some(18) });
        assert_eq!(said["notion-perso"], Probe::NeedsLogin);
        assert_eq!(said["down"], Probe::Failed("fetch failed".to_owned()));
        assert_eq!(said.len(), 3);
    }

    #[test]
    fn an_omp_without_mcp_test_or_a_frame_off_the_schema_fails_every_server_with_omps_words() {
        let old = json!({"id": "mcp_test", "type": "response", "command": "mcp_test", "success": false, "error": "Unknown command: mcp_test"});
        let why = tested(&old.to_string()).unwrap_err();
        assert!(why.contains("Unknown command: mcp_test"), "{why}");
        assert!(why.contains("19.4.9-spare.2"), "{why}");
        let off = json!({"type": "response", "command": "mcp_test", "success": true, "data": {"servers": [{"name": "x", "state": "half"}]}});
        assert!(
            tested(&off.to_string())
                .unwrap_err()
                .contains("wire schema")
        );
        assert!(tested("not json").unwrap_err().contains("not json"));
        assert!(tested(r#"{"type":"ready"}"#).unwrap().is_empty());
    }

    #[test]
    fn stdin_stays_open_until_omps_mcp_test_response_line_is_whole() {
        let response = omp_tested(&[json!({"name": "cal", "state": "open", "tools": 1})]);
        let (ready, _) = response.split_once('\n').unwrap();
        assert!(!answered(b""));
        assert!(
            !answered(format!("{ready}\n").as_bytes()),
            "omp is up, no answer yet"
        );
        let cut = &response[..response.len() - 5];
        assert!(!answered(cut.as_bytes()), "half a line is no answer");
        assert!(answered(format!("{response}\n").as_bytes()));
        assert!(answered(
            b"{\"type\":\"response\",\"command\":\"mcp_test\",\"success\":false}\n"
        ));
    }

    #[test]
    fn a_logins_frames_give_its_url_then_its_end_and_only_for_its_own_server() {
        let url = "https://auth.example/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A3334%2Fcallback&state=abc";
        let started = json!({"id": "mcp_reauth", "type": "response", "command": "mcp_reauth", "success": true, "data": {"name": "cal", "state": "started", "authorizationUrl": url}});
        assert_eq!(
            login_frame(&started.to_string(), "cal").unwrap(),
            LoginFrame::Started(url.to_owned())
        );
        let cannot = json!({"type": "response", "command": "mcp_reauth", "success": true, "data": {"name": "cal", "state": "failed", "reason": {"code": "oauth_not_required", "message": "Server connection succeeded without OAuth"}}});
        assert_eq!(
            login_frame(&cannot.to_string(), "cal").unwrap(),
            LoginFrame::Refused("Server connection succeeded without OAuth".to_owned())
        );
        let done = json!({"type": "mcp_reauth_result", "name": "cal", "state": "completed", "connection": "connected"});
        assert_eq!(
            login_frame(&done.to_string(), "cal").unwrap(),
            LoginFrame::Ended(LoginEnd::Done { connected: true })
        );
        let done_offline =
            json!({"type": "mcp_reauth_result", "name": "cal", "state": "completed"});
        assert_eq!(
            login_frame(&done_offline.to_string(), "cal").unwrap(),
            LoginFrame::Ended(LoginEnd::Done { connected: false })
        );
        let failed = json!({"type": "mcp_reauth_result", "name": "cal", "state": "failed", "reason": {"code": "unknown", "message": "OAuth flow timed out"}});
        assert_eq!(
            login_frame(&failed.to_string(), "cal").unwrap(),
            LoginFrame::Ended(LoginEnd::Failed("OAuth flow timed out".to_owned()))
        );
        assert_eq!(
            login_frame(&failed.to_string(), "other").unwrap(),
            LoginFrame::Other
        );
        assert_eq!(
            login_frame(r#"{"type":"ready","protocolVersion":1}"#, "cal").unwrap(),
            LoginFrame::Other
        );
    }
}
