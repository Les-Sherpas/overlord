//! `overlord` as overlordd's client: every verb but the `Local` and `LocalOrTool` ones (`cli::access`) runs on
//! overlordd, through `POST /api/verb`, as the principal the client's token proves. The CLI parses argv against its own
//! tree (help and usage stay offline), reads on its own side what the verb consumes (stdin, the files its options name,
//! its working directory, its checkout's `origin`), sends them with the argv, and prints what overlordd answers, byte
//! for byte, exiting with the verb's code. It never opens overlordd's state: [`StateDir::forbid`] makes any path that
//! tries fail.
//!
//! Where overlordd is: `OVERLORD_URL` and `OVERLORD_TOKEN` (a session's spawn hands it both), else the client file
//! `~/.config/overlord/client.json` (`{"url", "token"}`, written by `overlord client enroll`). The client file names
//! the live overlordd, so a process pointed at a state dir of its own (`OVERLORD_STATE_DIR`, a test's or a smoke run's)
//! never falls back to it.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::cli::{Resolved, help_width, resolve, terminal_columns};
use overlord_core::exec::Exec;
use overlord_core::physical_path::physical_path;
use overlord_core::state::{CLIENT_FILE_TAIL, StateDir, live_state_dir};
use overlord_core::{Env, Error, RealExec};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::cli::Registry;
use crate::cli::access::{Access, access_of, client_inputs};

/// The wire protocol a client and overlordd speak at `POST /api/verb`: sent as [`CLI_HEADER`]; overlordd refuses
/// another number, naming both. Bumped only when the request or the answer changes shape.
pub const CLI_PROTOCOL: u32 = 1;
/// The header carrying [`CLI_PROTOCOL`].
pub const CLI_HEADER: &str = "x-overlord-cli";

/// How long a verb may run on overlordd (`dispatch`, `wait-joined` hold the request), from
/// `client.verb-timeout-seconds` (`overlordd.json`): a verb has to read one setting, and the bare CLI holds no
/// workspace to read a stored one from.
pub(crate) fn verb_timeout(env: &Env) -> Duration {
    let default = crate::config::daemon::VERB_TIMEOUT_DEFAULT;
    let seconds =
        crate::config::daemon::daemon_number(env, crate::config::daemon::VERB_TIMEOUT, default)
            .unwrap_or(default);
    #[allow(
        clippy::as_conversions,
        clippy::cast_sign_loss,
        reason = "a whole number of seconds, refused below 1 when it is set"
    )]
    Duration::from_secs(seconds.max(1) as u64)
}

/// Where the client reaches overlordd, and the token it proves itself with.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub url: String,
    pub token: String,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The token never reaches a log line, a panic or a test failure.
        f.debug_struct("Endpoint")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// `~/.config/overlord/client.json`.
pub fn client_file(env: &Env) -> Option<PathBuf> {
    let home = env.get("HOME")?;
    Some(Path::new(home).join(CLIENT_FILE_TAIL))
}

/// The session a session overlord started names (`OVERLORD_SESSION`); none in the user's shell.
pub fn env_session(env: &Env) -> Option<&str> {
    env.get("OVERLORD_SESSION")
}

/// `OVERLORD_URL` with `OVERLORD_TOKEN`, else the client file; refused when neither names overlordd. A session's
/// own environment ([`env_session`]) never falls back to the client file: its token is the user's. Nor does a process
/// whose `OVERLORD_STATE_DIR` is not the live state dir: the client file reaches the live overlordd, and a test or a
/// smoke run that wrote there left workspaces in the live db (`/test/workspace`, `/smoke`).
pub fn endpoint(env: &Env) -> Result<Endpoint, Error> {
    if let (Some(url), Some(token)) = (env.get("OVERLORD_URL"), env.get("OVERLORD_TOKEN")) {
        return Ok(Endpoint {
            url: url.to_owned(),
            token: token.to_owned(),
        });
    }
    if let Some(session) = env_session(env) {
        return Err(Error::refused(format!(
            "{session}'s session holds no token (OVERLORD_URL and OVERLORD_TOKEN unset), and a session never runs as the user's client: the session predates its token, so the main session or the user respawns it (`overlord session restart`)"
        )));
    }
    if let Some(dir) = env.get("OVERLORD_STATE_DIR") {
        let live = live_state_dir(env);
        if physical_path(Path::new(dir)) != physical_path(&live) {
            return Err(Error::refused(format!(
                "OVERLORD_STATE_DIR is {dir}, not the live state dir ({}): the client never falls back to the client file, which reaches the live overlordd. Start that state dir's overlordd and set OVERLORD_URL and OVERLORD_TOKEN to it, or unset OVERLORD_STATE_DIR",
                live.display()
            )));
        }
    }
    let file = client_file(env);
    let text = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
    match text {
        Some(text) => serde_json::from_str(&text).map_err(|e| {
            Error::refused(format!(
                "{}: not a client file ({e}): `overlord client enroll` writes it again",
                file.map_or_else(String::new, |f| f.display().to_string())
            ))
        }),
        None => Err(Error::refused(
            "no overlordd to reach: set OVERLORD_URL and OVERLORD_TOKEN, or run `overlord client enroll` on overlordd's host",
        )),
    }
}

/// `overlord <argv>`: help and usage offline, a `local` leaf in this process, any other on overlordd.
pub fn main(registry: &Registry, argv: &[String], env: &Env) -> i32 {
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    run(
        registry,
        argv,
        env,
        &mut std::io::stdin(),
        &mut out,
        &mut err,
        true,
    )
}

/// [`main`] over the given streams. `own_process` is whether this process is the client alone: it then forbids its own
/// state dir for a verb that runs on overlordd (a test runs the client beside its server and passes false).
pub fn run(
    registry: &Registry,
    argv: &[String],
    env: &Env,
    stdin: &mut dyn std::io::Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
    own_process: bool,
) -> i32 {
    let width = help_width(env, terminal_columns());
    // `overlord lavish` is a plain command, not a leaf of the verb tree: it has no access class, no MCP tool and
    // nothing in the guard's table, and runs here with the client's own token.
    // `overlord git-credential` and `overlord gh-shim` are plain commands too: a session's git and gh call them for a
    // GitHub token, with the session's own token.
    match argv.first().map(String::as_str) {
        Some("lavish") => {
            return crate::cli::lavish::run(env, argv.get(1..).unwrap_or_default(), out, err);
        }
        Some("git-credential") => {
            return crate::cli::github::git_credential(
                env,
                argv.get(1..).unwrap_or_default(),
                stdin,
                out,
                err,
            );
        }
        Some("gh-shim") => {
            return crate::cli::github::gh_shim(env, argv.get(1..).unwrap_or_default(), err);
        }
        _ => {}
    }
    // Help and usage errors are the registry's to print, offline.
    let Resolved::Run {
        path, args: parsed, ..
    } = resolve(registry.root(), "overlord", argv, width)
    else {
        return registry.run(argv, env, out, err);
    };
    let shown = path.get(1..).unwrap_or_default().join(" ");
    if matches!(access_of(&shown), Some(Access::Local | Access::LocalOrTool)) {
        return registry.run(argv, env, out, err);
    }
    if own_process {
        StateDir::forbid();
    }
    let exec: Arc<dyn Exec> = Arc::new(RealExec::new(env.clone()));
    let ran = endpoint(env).and_then(|endpoint| {
        let cwd = std::env::current_dir()?;
        let body = request(&shown, &parsed, argv, exec.as_ref(), &cwd, stdin)?;
        call(&endpoint, &body, env, verb_timeout(env))
    });
    match ran {
        Ok(ran) => {
            let _ = err.write_all(ran.stderr.as_bytes());
            let _ = err.flush();
            match out
                .write_all(ran.stdout.as_bytes())
                .and_then(|()| out.flush())
            {
                Ok(()) => ran.code,
                Err(_) => 1,
            }
        }
        Err(e) => {
            let said = json!({ "error": e.message() });
            let _ = writeln!(out, "{}", overlord_core::json::dumps(&said));
            1
        }
    }
}

/// The body of `POST /api/verb`: the argv, and what the leaf at `path` reads on the client's side (`stdin`, the files
/// its options name, `cwd` and its checkout's `origin`).
fn request(
    path: &str,
    parsed: &overlord_core::cli::argv::ParsedArgs,
    argv: &[String],
    exec: &dyn Exec,
    cwd: &Path,
    stdin_reader: &mut dyn std::io::Read,
) -> Result<Value, Error> {
    let wants = client_inputs(path);
    let mut stdin: Option<Vec<u8>> = None;
    let mut read_stdin = || -> Result<Vec<u8>, Error> {
        if let Some(bytes) = &stdin {
            return Ok(bytes.clone());
        }
        let mut bytes = Vec::new();
        stdin_reader.read_to_end(&mut bytes)?;
        stdin = Some(bytes.clone());
        Ok(bytes)
    };
    let mut files = BTreeMap::new();
    for option in wants.files {
        let Some(given) = parsed.str(option) else {
            continue;
        };
        if given == "-" {
            read_stdin()?;
        } else {
            let bytes =
                std::fs::read(given).map_err(|e| Error::internal(format!("{given}: {e}")))?;
            files.insert(given.to_owned(), STANDARD.encode(bytes));
        }
    }
    if wants.stdin || wants.stdin_flag.is_some_and(|flag| parsed.flag(flag)) {
        read_stdin()?;
    }
    if wants.secret {
        let text = if rustix::termios::isatty(std::io::stdin()) {
            let name = parsed.str("name").unwrap_or_default();
            crate::cli::secret::prompt_hidden(&format!("value for {name} (not echoed): "))?
                .into_bytes()
        } else {
            read_stdin()?
        };
        stdin = Some(text);
    }
    let mut body = Map::new();
    body.insert("argv".into(), json!(argv));
    body.insert("cwd".into(), Value::from(cwd.to_string_lossy()));
    if let Some(bytes) = stdin {
        body.insert("stdin".into(), Value::from(STANDARD.encode(bytes)));
    }
    if !files.is_empty() {
        body.insert("files".into(), json!(files));
    }
    if wants.origin
        && parsed.str("repo").is_none()
        && let Some(url) = overlord_core::github::origin_url(exec, cwd)
    {
        body.insert("origin".into(), Value::from(url));
    }
    Ok(Value::Object(body))
}

/// What overlordd answered for the verb.
#[derive(Debug, Deserialize)]
struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

/// `overlord <argv>` on overlordd for code in this process (the guard's facts), with no client input: its exit code
/// and stdout. Refused when no endpoint names overlordd or overlordd refuses the request.
pub fn run_remote(env: &Env, argv: &[String], timeout: Duration) -> Result<(i32, String), Error> {
    let endpoint = endpoint(env)?;
    let ran = call(&endpoint, &json!({ "argv": argv }), env, timeout)?;
    Ok((ran.code, ran.stdout))
}

/// One request to overlordd's API as the client's own token proves it (`OVERLORD_URL`, `OVERLORD_TOKEN`, else the client
/// file): its status and JSON body (`Value::Null` when the body is not JSON). For commands that are not verbs. Its
/// runtime runs on a thread of its own, as [`call`]'s does.
pub fn api_request(
    env: &Env,
    method: &str,
    path: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<(u16, Value), Error> {
    let endpoint = endpoint(env)?;
    let url = format!("{}{path}", endpoint.url.trim_end_matches('/'));
    let auth = format!("Bearer {}", endpoint.token);
    let headers = [
        ("authorization", auth.as_str()),
        ("content-type", "application/json"),
    ];
    let client = overlord_core::http::HttpClient::new(env)?;
    let text = body.map(Value::to_string);
    let reply = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(client.raw(method, &url, &headers, text.clone(), Some(timeout)))
                    .map_err(|e| {
                        Error::refused(format!("overlordd unreachable at {}: {e}", endpoint.url))
                    })
            })
            .join()
            .unwrap_or_else(|_| Err(Error::internal("the request thread panicked")))
    })?;
    Ok((
        reply.status,
        serde_json::from_str(&reply.body).unwrap_or(Value::Null),
    ))
}

/// One `POST <url>/api/verb`, bounded by `timeout`; a refusal of the request itself (a wrong token, a protocol
/// overlordd does not speak) is the error. Its runtime runs on a thread of its own, so it serves any caller: a sync
/// handler, or code already under a runtime.
fn call(endpoint: &Endpoint, body: &Value, env: &Env, timeout: Duration) -> Result<Ran, Error> {
    let url = format!("{}/api/verb", endpoint.url.trim_end_matches('/'));
    let auth = format!("Bearer {}", endpoint.token);
    let protocol = CLI_PROTOCOL.to_string();
    let headers = [
        ("authorization", auth.as_str()),
        ("content-type", "application/json"),
        (CLI_HEADER, protocol.as_str()),
    ];
    let client = overlord_core::http::HttpClient::new(env)?;
    let reply = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(client.raw(
                        "POST",
                        &url,
                        &headers,
                        Some(body.to_string()),
                        Some(timeout),
                    ))
                    .map_err(|e| {
                        Error::refused(format!("overlordd unreachable at {}: {e}", endpoint.url))
                    })
            })
            .join()
            .unwrap_or_else(|_| Err(Error::internal("the verb's request thread panicked")))
    })?;
    if reply.status != 200 {
        let said = serde_json::from_str::<Value>(&reply.body)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| format!("HTTP {}", reply.status));
        return Err(Error::refused(format!(
            "overlordd refused the verb: {said}"
        )));
    }
    serde_json::from_str(&reply.body)
        .map_err(|e| Error::internal(format!("overlordd's answer is not a verb's run: {e}")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use overlord_core::cli::argv::ParsedArgs;
    use overlord_core::cli::{Resolved, resolve};
    use overlord_core::exec::{FakeExec, Ran};
    use overlord_core::{Env, Error};
    use serde_json::{Value, json};

    use super::{Endpoint, client_file, endpoint, request};

    /// The leaf `argv` resolves to (`dispatch`, `merge order`), its parsed options, and `argv` itself.
    fn leaf(argv: &[&str]) -> (String, ParsedArgs, Vec<String>) {
        let registry = crate::cli::registry(&Env::empty()).unwrap();
        let argv: Vec<String> = argv.iter().map(|s| (*s).to_owned()).collect();
        let (words, parsed) = match resolve(registry.root(), "overlord", &argv, 100) {
            Resolved::Run { path, args, .. } => Some((path, args)),
            _ => None,
        }
        .unwrap();
        (words.get(1..).unwrap_or_default().join(" "), parsed, argv)
    }

    fn dispatch(body_file: &str) -> Vec<&str> {
        vec![
            "dispatch",
            "--project",
            "/test/workspace",
            "--to",
            "Ann",
            "--slug",
            "s1",
            "--title",
            "Build one",
            "--repo",
            "/r",
            "--body-file",
            body_file,
        ]
    }

    fn body_of(argv: &[&str], exec: &FakeExec, stdin: &str) -> Result<Value, Error> {
        let (path, parsed, argv) = leaf(argv);
        let cwd = std::path::Path::new("/work/checkout");
        request(&path, &parsed, &argv, exec, cwd, &mut stdin.as_bytes())
    }

    #[test]
    fn a_body_file_travels_as_base64_under_its_name_and_dash_sends_stdin_instead() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("brief.md");
        std::fs::write(&file, "build it").unwrap();
        let named = file.to_string_lossy().into_owned();
        let body = body_of(&dispatch(&named), &FakeExec::new(), "unread").unwrap();
        assert_eq!(
            body.get("files"),
            Some(&json!({ named.clone(): STANDARD.encode("build it") }))
        );
        assert_eq!(body.get("cwd"), Some(&json!("/work/checkout")));
        assert_eq!(body.get("stdin"), None);
        let piped = body_of(&dispatch("-"), &FakeExec::new(), "from stdin").unwrap();
        assert_eq!(
            piped.get("stdin"),
            Some(&json!(STANDARD.encode("from stdin")))
        );
        assert_eq!(piped.get("files"), None);
    }

    #[test]
    fn a_body_file_that_cannot_be_read_is_refused_naming_it() {
        let missing = "/nonexistent/overlord/brief.md";
        let e = body_of(&dispatch(missing), &FakeExec::new(), "").unwrap_err();
        assert!(e.message().starts_with(&format!("{missing}: ")), "{e}");
    }

    #[test]
    fn a_merge_order_sends_its_checkouts_origin_unless_it_names_its_repo() {
        fn merge(repo: Option<&str>) -> Vec<&str> {
            let mut argv = vec![
                "merge",
                "order",
                "--project",
                "/test/workspace",
                "--slug",
                "s1",
                "--areas",
                "web",
            ];
            if let Some(repo) = repo {
                argv.extend(["--repo", repo]);
            }
            argv
        }
        let exec = FakeExec::new().on(
            "remote get-url origin",
            Ran::ok("git@github.com:acme/app.git\n"),
        );
        let body = body_of(&merge(None), &exec, "").unwrap();
        assert_eq!(
            body.get("origin"),
            Some(&json!("git@github.com:acme/app.git"))
        );
        assert_eq!(
            exec.calls()
                .iter()
                .map(|c| c.argv.join(" "))
                .collect::<Vec<_>>(),
            ["git -C /work/checkout remote get-url origin"]
        );
        let named = FakeExec::new().on("remote get-url origin", Ran::ok("unused"));
        let body = body_of(&merge(Some("acme/app")), &named, "").unwrap();
        assert_eq!(body.get("origin"), None);
        assert!(named.calls().is_empty());
    }

    #[test]
    fn an_endpoints_debug_never_shows_its_token() {
        let shown = format!(
            "{:?}",
            Endpoint {
                url: "http://127.0.0.1:1".into(),
                token: "ovl_u_user".into(),
            }
        );
        assert!(shown.contains("http://127.0.0.1:1"), "{shown}");
        assert!(!shown.contains("ovl_u_user"), "{shown}");
    }

    /// A home whose client file holds the user's token.
    fn home_with_client_file() -> (tempfile::TempDir, Env) {
        let home = tempfile::tempdir().unwrap();
        let env = Env::empty().with("HOME", home.path().to_string_lossy());
        let file = client_file(&env).unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            r#"{"url": "http://127.0.0.1:1", "token": "ovl_u_user"}"#,
        )
        .unwrap();
        (home, env)
    }

    #[test]
    fn the_user_s_shell_reaches_overlordd_through_the_client_file() {
        let (home, env) = home_with_client_file();
        let live = Endpoint {
            url: "http://127.0.0.1:1".into(),
            token: "ovl_u_user".into(),
        };
        assert_eq!(endpoint(&env).unwrap(), live);
        // The live state dir named outright is still the live overlordd's.
        let named = env.with(
            "OVERLORD_STATE_DIR",
            home.path().join(".local/state/overlord").to_string_lossy(),
        );
        assert_eq!(endpoint(&named).unwrap(), live);
    }

    #[test]
    fn a_state_dir_of_its_own_never_reaches_the_live_overlordd() {
        let (_home, env) = home_with_client_file();
        let state = tempfile::tempdir().unwrap();
        let env = env.with("OVERLORD_STATE_DIR", state.path().to_string_lossy());
        let refused = endpoint(&env).unwrap_err();
        assert!(
            matches!(&refused, Error::Refused { .. })
                && refused.to_string().contains("not the live state dir")
                && refused
                    .to_string()
                    .contains("OVERLORD_URL and OVERLORD_TOKEN"),
            "{refused}"
        );
        // A URL without its token is no endpoint either: still no fallback.
        let url_only = env.clone().with("OVERLORD_URL", "http://127.0.0.1:2");
        assert!(endpoint(&url_only).is_err());
        // An explicit endpoint wins.
        assert_eq!(
            endpoint(&url_only.with("OVERLORD_TOKEN", "ovl_u_own")).unwrap(),
            Endpoint {
                url: "http://127.0.0.1:2".into(),
                token: "ovl_u_own".into()
            }
        );
    }

    #[test]
    fn a_session_without_its_token_never_runs_as_the_user() {
        let (_home, env) = home_with_client_file();
        let refused = endpoint(&env.with("OVERLORD_SESSION", "Ann")).unwrap_err();
        assert!(
            matches!(&refused, Error::Refused { .. })
                && refused
                    .to_string()
                    .contains("never runs as the user's client"),
            "{refused}"
        );
    }
}
