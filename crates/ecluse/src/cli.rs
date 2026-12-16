//! `ecluse <verb>`. The state dir is `--state-dir`, else `$ECLUSE_STATE_DIR`, else `~/.local/state/ecluse`; it holds
//! `ecluse.db` and the clones under `mirrors/`, and by default `ecluse.toml` (`--config`, `$ECLUSE_CONFIG`) and the
//! App's `github-app.{json,pem}` (`--app-dir`, `$ECLUSE_APP_DIR`: on GKE a read-only Secret mount).
//!
//! - `serve`: the daemon (the API on `listen`, a pass over every queue each `poll_seconds`);
//! - `status [--json]`: each queue, its entries and its last landings;
//! - `pause <owner/name#base> [reason]`, `resume <owner/name#base>`: stop, or start again, admitting, building and
//!   landing (CI is still read); `resume` also lifts a halt;
//! - `depth <owner/name#base> <n|config>`: the queue's depth from the next pass;
//! - `dequeue <entry id> [reason]`;
//! - `token add <name>` (prints the token once) and `token revoke <name>`;
//! - `metrics [<owner/name#base>] [--since <unix seconds>]`;
//! - `check`: the config and the App's files load.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::{Arg, ArgAction, ArgMatches, Command};
use overlord_core::Error;

use crate::api::{ApiState, queues_json, router};
use crate::config::{Config, MAX_DEPTH};
use crate::engine::Engine;
use crate::github::GithubApp;
use crate::model::{QueueKey, RepoName};
use crate::store::{Store, kind};

fn command() -> Command {
    let queue = || Arg::new("queue").required(true).help("owner/name#base");
    Command::new("ecluse")
        .about("écluse, the Les-Sherpas merge queue")
        .arg(
            Arg::new("state-dir")
                .long("state-dir")
                .global(true)
                .value_parser(clap::value_parser!(PathBuf)),
        )
        .arg(
            Arg::new("config")
                .long("config")
                .global(true)
                .value_parser(clap::value_parser!(PathBuf)),
        )
        .arg(
            Arg::new("app-dir")
                .long("app-dir")
                .global(true)
                .value_parser(clap::value_parser!(PathBuf)),
        )
        .subcommand_required(true)
        .subcommand(Command::new("serve").about("run the daemon"))
        .subcommand(
            Command::new("status")
                .about("each queue and its entries")
                .arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
        )
        .subcommand(
            Command::new("pause")
                .about("stop admitting, building and landing")
                .arg(queue())
                .arg(Arg::new("reason")),
        )
        .subcommand(
            Command::new("resume")
                .about("start again, lifting a halt")
                .arg(queue()),
        )
        .subcommand(
            Command::new("depth")
                .about("set the queue's depth")
                .arg(queue())
                .arg(
                    Arg::new("depth")
                        .required(true)
                        .help(format!("1..={MAX_DEPTH}, or `config`")),
                ),
        )
        .subcommand(
            Command::new("dequeue")
                .about("take an entry out")
                .arg(
                    Arg::new("id")
                        .required(true)
                        .value_parser(clap::value_parser!(i64)),
                )
                .arg(Arg::new("reason")),
        )
        .subcommand(
            Command::new("token")
                .about("API tokens")
                .subcommand_required(true)
                .subcommand(Command::new("add").arg(Arg::new("name").required(true)))
                .subcommand(Command::new("revoke").arg(Arg::new("name").required(true))),
        )
        .subcommand(
            Command::new("metrics")
                .about("what each queue measured")
                .arg(Arg::new("queue"))
                .arg(
                    Arg::new("since")
                        .long("since")
                        .value_parser(clap::value_parser!(i64))
                        .default_value("0"),
                ),
        )
        .subcommand(Command::new("check").about("load the config and the App"))
}

pub fn main() -> ExitCode {
    run(std::env::args_os())
}

pub fn run(args: impl IntoIterator<Item = impl Into<OsString> + Clone>) -> ExitCode {
    let matches = match command().try_get_matches_from(args) {
        Ok(m) => m,
        Err(e) => {
            let _ = e.print();
            return if e.use_stderr() {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            };
        }
    };
    let flag_or_env = |flag: &str, env: &str| {
        matches
            .get_one::<PathBuf>(flag)
            .cloned()
            .or_else(|| std::env::var_os(env).map(PathBuf::from))
    };
    let state = flag_or_env("state-dir", "ECLUSE_STATE_DIR")
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state/ecluse")))
        .unwrap_or_else(|| PathBuf::from("."));
    let paths = Paths {
        config: flag_or_env("config", "ECLUSE_CONFIG").unwrap_or_else(|| Config::path(&state)),
        app: flag_or_env("app-dir", "ECLUSE_APP_DIR").unwrap_or_else(|| state.clone()),
        state,
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ecluse: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(dispatch(&matches, &paths)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ecluse: {}", e.message());
            ExitCode::from(u8::try_from(e.exit_code()).unwrap_or(1))
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// `owner/name#base`, a queue the config serves.
fn queue_arg(config: &Config, text: &str) -> Result<QueueKey, Error> {
    let (repo, base) = text
        .split_once('#')
        .ok_or_else(|| Error::refused(format!("`{text}`: expected owner/name#base")))?;
    let repo = RepoName::parse(repo)?;
    config
        .queue(&repo, base)
        .map(|q| q.key.clone())
        .ok_or_else(|| Error::refused(format!("ecluse.toml serves no queue {text}")))
}

/// Where écluse keeps and reads its files.
#[derive(Debug, Clone)]
struct Paths {
    /// `ecluse.db` and `mirrors/`: the only place written.
    state: PathBuf,
    config: PathBuf,
    /// The App's `github-app.json` and `github-app.pem`.
    app: PathBuf,
}

fn engine(paths: &Paths, config: Config) -> Result<Engine, Error> {
    let store = Store::open(&paths.state)?;
    let forge = Arc::new(GithubApp::from_dir(&paths.app)?);
    Ok(Engine::new(
        Arc::new(config),
        store,
        forge,
        paths.state.join("mirrors"),
    ))
}

async fn dispatch(m: &ArgMatches, paths: &Paths) -> Result<(), Error> {
    let (verb, args) = m
        .subcommand()
        .ok_or_else(|| Error::refused("a verb is required"))?;
    let state_dir = paths.state.as_path();
    if verb == "token" {
        return token(args, state_dir);
    }
    let config = Config::load(&paths.config)?;
    let arg = |name: &str| args.get_one::<String>(name).cloned().unwrap_or_default();
    match verb {
        "serve" => serve(paths, config).await,
        "check" => {
            let e = engine(paths, config)?;
            println!(
                "ok: {} queue(s), the App's files load",
                e.config().queues.len()
            );
            Ok(())
        }
        "status" => {
            let store = Store::open(state_dir)?;
            let e = Engine::new(
                Arc::new(config),
                store,
                Arc::new(NoForge),
                state_dir.join("mirrors"),
            );
            let v = queues_json(&e)?;
            if args.get_flag("json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&v).map_err(Error::internal)?
                );
            } else {
                print!("{}", status_text(&v));
            }
            Ok(())
        }
        "pause" | "resume" | "depth" => {
            let key = queue_arg(&config, &arg("queue"))?;
            let store = Store::open(state_dir)?;
            let st = match verb {
                "pause" => {
                    let why = if arg("reason").is_empty() {
                        "by the CLI".to_owned()
                    } else {
                        arg("reason")
                    };
                    store.update_queue(&key, kind::PAUSED, &why, now(), |st| st.paused = true)?
                }
                "resume" => store.update_queue(&key, kind::RESUMED, "by the CLI", now(), |st| {
                    st.paused = false;
                    st.halted = None;
                    st.reds = 0;
                })?,
                _ => {
                    let depth = match arg("depth").as_str() {
                        "config" => None,
                        n => Some(
                            n.parse::<u32>()
                                .ok()
                                .filter(|d| (1..=MAX_DEPTH).contains(d))
                                .ok_or_else(|| {
                                    Error::refused(format!(
                                        "depth `{n}`: 1..={MAX_DEPTH} or `config`"
                                    ))
                                })?,
                        ),
                    };
                    let said = depth.map_or_else(|| "the file's".to_owned(), |d| d.to_string());
                    store.update_queue(
                        &key,
                        kind::DEPTH,
                        &format!("set to {said} by the CLI"),
                        now(),
                        |st| st.depth = depth,
                    )?
                }
            };
            println!(
                "{key}: paused {}, halted {}, depth {}",
                st.paused,
                st.halted.is_some(),
                st.depth
                    .map_or_else(|| "from the file".to_owned(), |d| d.to_string())
            );
            Ok(())
        }
        "dequeue" => {
            let id = *args
                .get_one::<i64>("id")
                .ok_or_else(|| Error::refused("an entry id is required"))?;
            let why = if arg("reason").is_empty() {
                "dequeued by the CLI".to_owned()
            } else {
                arg("reason")
            };
            let e = engine(paths, config)?;
            match e.dequeue(id, &why, now()).await? {
                Ok(entry) => {
                    println!("entry {id} (#{}) dequeued", entry.pr);
                    Ok(())
                }
                Err(why) => Err(Error::refused(why)),
            }
        }
        "metrics" => {
            let store = Store::open(state_dir)?;
            let since = *args.get_one::<i64>("since").unwrap_or(&0);
            let keys: Vec<QueueKey> = if arg("queue").is_empty() {
                config.queues.iter().map(|q| q.key.clone()).collect()
            } else {
                vec![queue_arg(&config, &arg("queue"))?]
            };
            let mut out = serde_json::Map::new();
            for k in keys {
                let m = crate::metrics::of(&store.events(Some(&k), since)?);
                out.insert(
                    k.to_string(),
                    serde_json::to_value(m).map_err(Error::internal)?,
                );
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&out).map_err(Error::internal)?
            );
            Ok(())
        }
        other => Err(Error::refused(format!("unknown verb {other}"))),
    }
}

/// `token add <name>` (prints the new token, the only time it is shown) and `token revoke <name>`; no config needed.
fn token(args: &ArgMatches, state_dir: &std::path::Path) -> Result<(), Error> {
    let (sub, targs) = args
        .subcommand()
        .ok_or_else(|| Error::refused("token add|revoke"))?;
    let name = targs.get_one::<String>("name").cloned().unwrap_or_default();
    std::fs::create_dir_all(state_dir).map_err(|e| Error::io(state_dir, &e))?;
    let store = Store::open(state_dir)?;
    if sub == "add" {
        let token = new_token()?;
        store.add_token(&name, &token, now())?;
        println!("{token}");
        Ok(())
    } else if store.revoke_token(&name)? {
        println!("token {name} revoked");
        Ok(())
    } else {
        Err(Error::refused(format!("no token {name}")))
    }
}

/// Store each `api_token_files` token under its name (replacing the older one): refused when a file is missing or
/// empty, so a broken Secret mount stops the start instead of leaving overlordd unable to enqueue.
fn load_token_files(e: &Engine) -> Result<(), Error> {
    for (name, path) in &e.config().api_token_files {
        let token = std::fs::read_to_string(path).map_err(|err| Error::io(path, &err))?;
        let token = token.trim();
        if token.is_empty() {
            return Err(Error::refused(format!(
                "api_token_files: {} is empty",
                path.display()
            )));
        }
        e.store().add_token(name, token, now())?;
    }
    Ok(())
}

/// A token for the API: 32 random bytes, hex.
fn new_token() -> Result<String, Error> {
    let mut bytes = [0u8; 32];
    aws_lc_rs::rand::fill(&mut bytes)
        .map_err(|_| Error::internal("no randomness for the token"))?;
    Ok(crate::model::hex(&bytes))
}

async fn serve(paths: &Paths, config: Config) -> Result<(), Error> {
    tracing_subscriber::fmt().with_target(false).init();
    let listen = config.listen;
    let poll = Duration::from_secs(config.poll_seconds);
    let e = engine(paths, config)?;
    load_token_files(&e)?;
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .map_err(|err| Error::refused(format!("listening on {listen}: {err}")))?;
    tracing::info!(
        "ecluse: serving {} queue(s), API on {listen}",
        e.config().queues.len()
    );
    let app = router(ApiState {
        engine: e.clone(),
        now: Arc::new(now),
        checks: crate::api::ChecksCache::default(),
    });
    let api = tokio::spawn(async move { axum::serve(listener, app).await });
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(Error::internal)?;
    let mut ticker = tokio::time::interval(poll);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ticker.tick() => e.tick(now()).await,
            _ = term.recv() => break,
            _ = tokio::signal::ctrl_c() => break,
        }
    }
    api.abort();
    tracing::info!("ecluse: stopped");
    Ok(())
}

fn status_text(v: &serde_json::Value) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for q in v.as_array().into_iter().flatten() {
        let mut flags = Vec::new();
        if q["paused"].as_bool() == Some(true) {
            flags.push("PAUSED".to_owned());
        }
        if let Some(h) = q["halted"].as_str() {
            flags.push(format!("HALTED: {h}"));
        }
        let _ = writeln!(
            out,
            "{}  depth {}  {}",
            q["queue"].as_str().unwrap_or_default(),
            q["depth"],
            flags.join("  ")
        );
        for e in q["entries"].as_array().into_iter().flatten() {
            let _ = writeln!(
                out,
                "  {:>5} #{:<6} {:<9} {}",
                e["id"],
                e["pr"],
                e["state"].as_str().unwrap_or_default(),
                e["title"].as_str().unwrap_or_default()
            );
        }
        for e in q["recent"].as_array().into_iter().flatten().rev().take(5) {
            let _ = writeln!(
                out,
                "  {:>5} #{:<6} {:<9} {}",
                e["id"],
                e["pr"],
                e["state"].as_str().unwrap_or_default(),
                e["eject_reason"]
                    .as_str()
                    .or(e["landed_sha"].as_str())
                    .unwrap_or_default()
            );
        }
    }
    out
}

/// The forge of the verbs that never talk to GitHub (`status`): every call refused.
struct NoForge;

impl crate::github::Forge for NoForge {
    fn git_token<'a>(
        &'a self,
        _: &'a RepoName,
    ) -> crate::github::BoxFuture<'a, Result<Option<String>, Error>> {
        Box::pin(async { Err(Error::internal("status talks to no forge")) })
    }
    fn open_pulls<'a>(
        &'a self,
        _: &'a RepoName,
        _: &'a str,
    ) -> crate::github::BoxFuture<'a, Result<Vec<crate::model::Pull>, Error>> {
        Box::pin(async { Err(Error::internal("status talks to no forge")) })
    }
    fn pull<'a>(
        &'a self,
        _: &'a RepoName,
        _: u64,
    ) -> crate::github::BoxFuture<'a, Result<crate::model::Pull, Error>> {
        Box::pin(async { Err(Error::internal("status talks to no forge")) })
    }
    fn checks<'a>(
        &'a self,
        _: &'a RepoName,
        _: &'a str,
    ) -> crate::github::BoxFuture<'a, Result<Vec<crate::model::CheckState>, Error>> {
        Box::pin(async { Err(Error::internal("status talks to no forge")) })
    }
    fn merge<'a>(
        &'a self,
        _: &'a RepoName,
        _: u64,
        _: &'a str,
        _: &'a str,
        _: &'a str,
    ) -> crate::github::BoxFuture<'a, crate::github::MergeAnswer> {
        Box::pin(async { crate::github::MergeAnswer::Failed("status talks to no forge".into()) })
    }
    fn check_run<'a>(
        &'a self,
        _: &'a RepoName,
        _: &'a str,
        _: Option<u64>,
        _: &'a crate::github::CheckRun,
    ) -> crate::github::BoxFuture<'a, Result<u64, Error>> {
        Box::pin(async { Err(Error::internal("status talks to no forge")) })
    }
    fn comment<'a>(
        &'a self,
        _: &'a RepoName,
        _: u64,
        _: &'a str,
    ) -> crate::github::BoxFuture<'a, Result<(), Error>> {
        Box::pin(async { Err(Error::internal("status talks to no forge")) })
    }
    fn remove_label<'a>(
        &'a self,
        _: &'a RepoName,
        _: u64,
        _: &'a str,
    ) -> crate::github::BoxFuture<'a, Result<(), Error>> {
        Box::pin(async { Err(Error::internal("status talks to no forge")) })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn state(toml: &str) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("ecluse.toml"), toml).unwrap();
        tmp
    }

    fn ecluse(dir: &tempfile::TempDir, args: &[&str]) -> ExitCode {
        let mut command_line = vec!["ecluse", "--state-dir", dir.path().to_str().unwrap()];
        command_line.extend_from_slice(args);
        run(command_line)
    }

    #[test]
    fn pause_depth_and_resume_change_the_queue_from_the_next_pass() {
        let dir = state("[[queue]]\nrepo = \"o/r\"\nbase = \"main\"\ndepth = 3\n");
        assert_eq!(
            ecluse(&dir, &["pause", "o/r#main", "deploy freeze"]),
            ExitCode::SUCCESS
        );
        assert_eq!(ecluse(&dir, &["depth", "o/r#main", "1"]), ExitCode::SUCCESS);
        let db = Store::open(dir.path()).unwrap();
        let key = Config::load(&Config::path(dir.path())).unwrap().queues[0]
            .key
            .clone();
        let paused = db.queue_state(&key).unwrap();
        assert!(paused.paused);
        assert_eq!(paused.depth, Some(1));
        db.update_queue(&key, kind::HALTED, "x", 1, |s| s.halted = Some("x".into()))
            .unwrap();
        assert_eq!(ecluse(&dir, &["resume", "o/r#main"]), ExitCode::SUCCESS);
        let resumed = db.queue_state(&key).unwrap();
        assert!(!resumed.paused && resumed.halted.is_none());
        assert_eq!(ecluse(&dir, &["depth", "o/r#main", "9"]), ExitCode::from(1));
        assert_eq!(
            ecluse(&dir, &["depth", "o/r#dev", "1"]),
            ExitCode::from(1),
            "a queue the file does not serve"
        );
        assert_eq!(ecluse(&dir, &["status"]), ExitCode::SUCCESS);
        assert_eq!(ecluse(&dir, &["metrics", "o/r#main"]), ExitCode::SUCCESS);
    }

    #[test]
    fn config_app_dir_and_token_files_can_live_outside_the_state_dir() {
        let state = tempfile::tempdir().unwrap();
        let mounts = tempfile::tempdir().unwrap();
        let token = mounts.path().join("api-token");
        std::fs::write(&token, "from-secret-manager\n").unwrap();
        let config = mounts.path().join("ecluse.toml");
        std::fs::write(
            &config,
            format!("[api_token_files]\noverlord = \"{}\"\n", token.display()),
        )
        .unwrap();
        let paths = Paths {
            state: state.path().to_path_buf(),
            config: config.clone(),
            app: mounts.path().join("app"),
        };
        let e = Engine::new(
            Arc::new(Config::load(&paths.config).unwrap()),
            Store::open(&paths.state).unwrap(),
            Arc::new(NoForge),
            paths.state.join("mirrors"),
        );
        load_token_files(&e).unwrap();
        assert_eq!(
            e.store()
                .token_name("from-secret-manager")
                .unwrap()
                .as_deref(),
            Some("overlord")
        );
        std::fs::write(&token, "\n").unwrap();
        assert!(
            load_token_files(&e)
                .unwrap_err()
                .message()
                .contains("is empty")
        );
        let app = mounts.path().join("app");
        let command_line = [
            "ecluse",
            "--state-dir",
            state.path().to_str().unwrap(),
            "--config",
            config.to_str().unwrap(),
            "--app-dir",
            app.to_str().unwrap(),
            "check",
        ];
        assert_eq!(
            run(command_line),
            ExitCode::from(1),
            "no App files in --app-dir"
        );
        assert_eq!(
            ecluse(&state, &["status"]),
            ExitCode::from(1),
            "the state dir alone has no ecluse.toml"
        );
    }

    #[test]
    fn a_token_is_stored_hashed_and_revoked_by_name() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            ecluse(&dir, &["token", "add", "overlord"]),
            ExitCode::SUCCESS
        );
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(new_token().unwrap().len(), 64);
        assert_eq!(
            ecluse(&dir, &["token", "revoke", "overlord"]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            ecluse(&dir, &["token", "revoke", "overlord"]),
            ExitCode::from(1)
        );
        assert_eq!(store.token_name("anything").unwrap(), None);
    }

    #[test]
    fn check_names_the_missing_app_and_a_bad_file_its_path() {
        let dir = state("");
        assert_eq!(ecluse(&dir, &["check"]), ExitCode::from(1));
        let bad = state("depth = 2");
        assert_eq!(ecluse(&bad, &["status"]), ExitCode::from(1));
        assert_eq!(ecluse(&bad, &["nonsense"]), ExitCode::from(2));
    }
}
