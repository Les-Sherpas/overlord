//! `overlord git-credential <get|store|erase>` and `overlord gh-shim -- <gh args>`: an isolated session's GitHub access.
//! The session holds no GitHub credential; both ask overlordd for a token to one repository (`POST /api/github/token`,
//! as the session's own token proves it) and hand it to `git` (the credential-helper protocol on stdout) or to the real
//! `gh` (`GH_TOKEN` in its environment alone). Plain commands, as `overlord lavish` is (`client::run` runs them before
//! the verb registry): no MCP tool, nothing the guard refuses. Neither ever prints the token anywhere but to `git`.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use overlord_core::exec::COMMAND_NOT_FOUND;
use overlord_core::{Env, Error};
use serde_json::{Value, json};

use super::is_success;
use crate::client::api_request;
use crate::github_broker::valid_repo;

/// A token ask waits at most this long on overlordd.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Where `gh` is installed on an Overlord host, tried before `PATH`.
const SYSTEM_GH: &str = "/usr/local/bin/gh";

/// A token to `repo` from overlordd, as the calling session.
fn token_for(env: &Env, repo: &str) -> Result<String, Error> {
    let (status, body) = api_request(
        env,
        "POST",
        "/api/github/token",
        Some(&json!({ "repo": repo, "workflows": false })),
        TIMEOUT,
    )?;
    let field = |name: &str| body.get(name).and_then(Value::as_str).unwrap_or_default();
    if !is_success(status) {
        let said = field("error");
        return Err(Error::refused(if said.is_empty() {
            format!("overlordd answered {status}")
        } else {
            said.to_owned()
        }));
    }
    let token = field("token");
    if token.is_empty() {
        return Err(Error::internal("overlordd answered no token"));
    }
    Ok(token.to_owned())
}

/// The repository a credential-helper `get` asks for: `protocol=https`, `host=github.com` and `path=owner/name[.git]`;
/// `None` for anything else (another host, no path, not `owner/name`).
pub fn credential_repo(input: &str) -> Option<String> {
    let mut protocol = None;
    let mut host = None;
    let mut path = None;
    for line in input.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "protocol" => protocol = Some(value),
            "host" => host = Some(value),
            "path" => path = Some(value),
            _ => {}
        }
    }
    if protocol != Some("https") || !host.is_some_and(|h| h.eq_ignore_ascii_case("github.com")) {
        return None;
    }
    let path = path?.trim_matches('/');
    let repo = path.strip_suffix(".git").unwrap_or(path);
    valid_repo(repo).then(|| repo.to_owned())
}

/// The credential-helper answer carrying `token`.
pub fn credential_answer(token: &str) -> String {
    format!("username=x-access-token\npassword={token}\n")
}

/// `overlord git-credential <op>`: for `get` of a github.com repository, its token on `out`; any other ask, nothing.
/// Exit 0, or 1 when overlordd refused (its words on `err`, never a token).
pub fn git_credential(
    env: &Env,
    args: &[String],
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    if args.first().map(String::as_str) != Some("get") {
        return 0;
    }
    let mut input = String::new();
    if stdin.read_to_string(&mut input).is_err() {
        return 0;
    }
    let Some(repo) = credential_repo(&input) else {
        return 0;
    };
    match token_for(env, &repo) {
        Ok(token) => {
            if out
                .write_all(credential_answer(&token).as_bytes())
                .and_then(|()| out.flush())
                .is_err()
            {
                return 1;
            }
            0
        }
        Err(e) => {
            let _ = writeln!(err, "overlord git-credential: {repo}: {}", e.message());
            1
        }
    }
}

/// `owner/name` of a github.com remote URL: `https://[user@]github.com/owner/name[.git]`,
/// `ssh://git@github.com/owner/name[.git]` or `git@github.com:owner/name[.git]`.
pub fn repo_of_remote(url: &str) -> Option<String> {
    let url = url.trim();
    let path = if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("ssh://"))
    {
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        if !host.eq_ignore_ascii_case("github.com") {
            return None;
        }
        path
    } else {
        let (authority, path) = url.split_once(':')?;
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        if !host.eq_ignore_ascii_case("github.com") || authority.contains('/') {
            return None;
        }
        path
    };
    let path = path.trim_matches('/');
    let repo = path.strip_suffix(".git").unwrap_or(path);
    valid_repo(repo).then(|| repo.to_owned())
}

/// The repository `gh` will act on: `--repo`/`-R` (`owner/name`, or `github.com/owner/name`), else the checkout's
/// `origin` (`origin`, read by the caller). `Err` when the flag names no github.com `owner/name`.
pub fn shim_repo(args: &[String], origin: Option<&str>) -> Result<Option<String>, String> {
    let mut named = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--" {
            break;
        }
        if arg == "-R" || arg == "--repo" {
            named = rest.next().map(String::as_str);
        } else if let Some(value) = arg.strip_prefix("--repo=") {
            named = Some(value);
        } else if let Some(value) = arg.strip_prefix("-R").filter(|v| !v.is_empty()) {
            named = Some(value.strip_prefix('=').unwrap_or(value));
        }
    }
    if let Some(named) = named {
        let repo = named
            .strip_prefix("github.com/")
            .or_else(|| named.strip_prefix("https://github.com/"))
            .unwrap_or(named);
        return if valid_repo(repo) {
            Ok(Some(repo.to_owned()))
        } else {
            Err(format!(
                "--repo {named:?} is not a github.com owner/name: this session's gh reaches GitHub through overlordd, one repository at a time"
            ))
        };
    }
    Ok(origin.and_then(repo_of_remote))
}

/// The checkout's `origin` URL, if the working directory is one.
fn origin_url() -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["remote", "get-url", "origin"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// The real `gh`: [`SYSTEM_GH`], else the first `gh` on `PATH` outside `shim_dir` (the session's `~/.local/bin`, where
/// the shim itself is).
fn real_gh(env: &Env, shim_dir: &Path) -> Option<PathBuf> {
    let system = PathBuf::from(SYSTEM_GH);
    if system.is_file() {
        return Some(system);
    }
    std::env::split_paths(env.get("PATH").unwrap_or_default())
        .filter(|dir| dir != shim_dir)
        .map(|dir| dir.join("gh"))
        .find(|candidate| candidate.is_file())
}

/// `overlord gh-shim -- <gh args>`: `gh` with a token to its repository; `gh auth` refused. Replaces this process with
/// `gh` (stdio as they are, `GH_TOKEN` in its environment alone); returns only when it cannot.
pub fn gh_shim(env: &Env, args: &[String], err: &mut dyn Write) -> i32 {
    let gh_args = match args.first().map(String::as_str) {
        Some("--") => args.get(1..).unwrap_or_default(),
        _ => args,
    };
    if gh_args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str)
        == Some("auth")
    {
        let _ = writeln!(
            err,
            "gh auth is not available in an Overlord session: overlordd gives this session's gh a token to the repository it acts on (--repo owner/name, else the checkout's origin); github.accounts in the workspace's settings names the account"
        );
        return 1;
    }
    let repo = match shim_repo(gh_args, origin_url().as_deref()) {
        Ok(repo) => repo,
        Err(why) => {
            let _ = writeln!(err, "overlord gh-shim: {why}");
            return 2;
        }
    };
    let shim_dir = env.home().join(".local/bin");
    let Some(gh) = real_gh(env, &shim_dir) else {
        let _ = writeln!(
            err,
            "overlord gh-shim: no gh installed ({SYSTEM_GH}, or on PATH outside {})",
            shim_dir.display()
        );
        return COMMAND_NOT_FOUND;
    };
    let mut command = std::process::Command::new(&gh);
    command.args(gh_args);
    match repo {
        Some(repo) => match token_for(env, &repo) {
            Ok(token) => {
                command.env("GH_TOKEN", token);
            }
            Err(e) => {
                let _ = writeln!(err, "overlord gh-shim: {repo}: {}", e.message());
                return 1;
            }
        },
        None => {
            let _ = writeln!(
                err,
                "overlord gh-shim: no repository here (no --repo owner/name, no github.com origin): gh runs without a GitHub token"
            );
        }
    }
    let failed = command.exec();
    let _ = writeln!(err, "overlord gh-shim: {}: {failed}", gh.display());
    COMMAND_NOT_FOUND
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn a_credential_get_for_a_github_repository_names_it_and_any_other_ask_names_none() {
        assert_eq!(
            credential_repo("protocol=https\nhost=github.com\npath=acme/app.git\n").as_deref(),
            Some("acme/app")
        );
        assert_eq!(
            credential_repo("protocol=https\nhost=github.com\npath=acme/app\n").as_deref(),
            Some("acme/app")
        );
        assert_eq!(credential_repo("protocol=https\nhost=github.com\n"), None);
        assert_eq!(
            credential_repo("protocol=https\nhost=gitlab.com\npath=acme/app.git\n"),
            None
        );
        assert_eq!(
            credential_repo("protocol=http\nhost=github.com\npath=acme/app.git\n"),
            None
        );
        assert_eq!(
            credential_repo("protocol=https\nhost=github.com\npath=acme/app/info/refs\n"),
            None
        );
    }

    #[test]
    fn a_credential_answer_is_the_access_token_user_and_the_token() {
        assert_eq!(
            credential_answer("ghs_x"),
            "username=x-access-token\npassword=ghs_x\n"
        );
    }

    #[test]
    fn a_store_or_erase_prints_nothing() {
        let env = Env::empty();
        for op in ["store", "erase"] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let mut stdin = "protocol=https\nhost=github.com\npath=a/b\n".as_bytes();
            assert_eq!(
                git_credential(&env, &strings(&[op]), &mut stdin, &mut out, &mut err),
                0
            );
            assert!(out.is_empty() && err.is_empty());
        }
    }

    #[test]
    fn a_remote_names_its_repository_over_https_and_ssh() {
        for url in [
            "https://github.com/acme/app.git",
            "https://x-access-token@github.com/acme/app",
            "git@github.com:acme/app.git",
            "ssh://git@github.com/acme/app.git\n",
        ] {
            assert_eq!(repo_of_remote(url).as_deref(), Some("acme/app"), "{url}");
        }
        for url in [
            "https://gitlab.com/acme/app.git",
            "git@gitlab.com:acme/app.git",
            "/srv/git/app",
            "https://github.com/acme",
        ] {
            assert_eq!(repo_of_remote(url), None, "{url}");
        }
    }

    #[test]
    fn the_shims_repository_is_the_repo_flag_else_the_origin() {
        let origin = Some("git@github.com:acme/app.git");
        assert_eq!(
            shim_repo(&strings(&["pr", "list"]), origin)
                .unwrap()
                .as_deref(),
            Some("acme/app")
        );
        for args in [
            &["pr", "view", "-R", "widgets/api"][..],
            &["pr", "view", "--repo", "widgets/api"],
            &["pr", "view", "--repo=widgets/api"],
            &["pr", "view", "-Rwidgets/api"],
            &["pr", "view", "-R", "github.com/widgets/api"],
        ] {
            assert_eq!(
                shim_repo(&strings(args), origin).unwrap().as_deref(),
                Some("widgets/api"),
                "{args:?}"
            );
        }
        assert_eq!(shim_repo(&strings(&["api", "user"]), None).unwrap(), None);
        assert!(shim_repo(&strings(&["pr", "view", "-R", "gitlab.com/a/b"]), origin).is_err());
    }
}
