//! `overlord __code-git <git args>`: overlordd's own `git`, run as the code user through the spawner. Sessions write the
//! code tree's `.git` (its config, its hooks), so a `git` overlordd ran there as its own user would run what a session
//! planted with every secret in reach. The code user holds none; it gets only the environment `git` needs, and, for a
//! command that talks to a remote, the one credential overlordd's own `git credential fill` gives for that remote.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::fd::AsFd as _;
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Command, Stdio};

use overlord_core::Env;
use overlord_core::state::StateDir;

use super::IsolationConfig;
use super::client::{SOCKET_NAME, SpawnerClient};
use super::users::UserDb;

/// The shell's convention for a child a signal ended: this plus the signal's number.
const SIGNAL_EXIT_BASE: i32 = 128;
/// What `git` exits with on a fatal error, and so what this wrapper exits with when it cannot run `git` at all.
const GIT_FATAL: i32 = 128;

/// Subcommands that reach a remote, so need a credential.
const NETWORK: [&str; 5] = ["fetch", "pull", "push", "ls-remote", "clone"];

/// Global options that take the next word as their value.
const VALUED: [&str; 6] = [
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--exec-path",
];

/// The subcommand and the words after it.
pub fn subcommand(args: &[String]) -> Option<(&str, &[String])> {
    let mut i = 0;
    while let Some(word) = args.get(i) {
        if VALUED.contains(&word.as_str()) {
            i += 2;
        } else if word.starts_with('-') {
            i += 1;
        } else {
            return Some((word.as_str(), args.get(i + 1..).unwrap_or_default()));
        }
    }
    None
}

/// The remote a network subcommand names: a URL, or a remote's name (`origin` when it names none).
pub fn remote_of<'a>(sub: &str, rest: &'a [String]) -> Option<&'a str> {
    let first = rest
        .iter()
        .find(|w| !w.starts_with('-'))
        .map(String::as_str);
    match sub {
        "clone" => first,
        _ => Some(first.unwrap_or("origin")),
    }
}

/// `https://github.com/<owner>/<repo>[.git]` as git's credential request; `None` for any other remote.
pub fn credential_request(url: &str) -> Option<String> {
    let path = url.strip_prefix("https://github.com/")?;
    let path = path.trim_end_matches('/');
    (!path.is_empty()).then(|| format!("protocol=https\nhost=github.com\npath={path}\n\n"))
}

/// `username` and `password` from `git credential fill`'s answer.
pub fn parse_credential(out: &str) -> Option<(String, String)> {
    let field = |name: &str| {
        out.lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
            .map(str::to_owned)
    };
    Some((field("username")?, field("password")?))
}

/// What the code user's `git` sees: its locale, `PATH`, the code user's home, the call's own `GIT_*` variables, and
/// the configuration overlordd adds (every repository trusted; the credential, when there is one, from the environment
/// alone).
pub fn child_env(
    own: &BTreeMap<String, String>,
    home: &str,
    user: &str,
    credential: Option<(String, String)>,
) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = own
        .iter()
        .filter(|(k, _)| {
            matches!(k.as_str(), "PATH" | "LANG" | "TZ" | "TERM")
                || k.starts_with("LC_")
                || (k.starts_with("GIT_") && !k.starts_with("GIT_CONFIG"))
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    env.insert("HOME".to_owned(), home.to_owned());
    env.insert("USER".to_owned(), user.to_owned());
    env.insert("LOGNAME".to_owned(), user.to_owned());
    env.insert("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned());
    let mut config = vec![("safe.directory", "*".to_owned())];
    if let Some((username, password)) = credential {
        env.insert("OVERLORD_GIT_USERNAME".to_owned(), username);
        env.insert("OVERLORD_GIT_PASSWORD".to_owned(), password);
        config.push(("credential.helper", String::new()));
        config.push((
            "credential.helper",
            "!f(){ test \"$1\" = get || exit 0; echo \"username=$OVERLORD_GIT_USERNAME\"; echo \"password=$OVERLORD_GIT_PASSWORD\"; }; f".to_owned(),
        ));
    }
    env.insert("GIT_CONFIG_COUNT".to_owned(), config.len().to_string());
    for (i, (key, value)) in config.into_iter().enumerate() {
        env.insert(format!("GIT_CONFIG_KEY_{i}"), key.to_owned());
        env.insert(format!("GIT_CONFIG_VALUE_{i}"), value);
    }
    env
}

struct Ctx {
    client: SpawnerClient,
    user: String,
    home: String,
    own: BTreeMap<String, String>,
    cwd: String,
}

impl Ctx {
    /// `git <args>` as the code user on `stdio`: its exit code.
    fn run(
        &self,
        args: &[String],
        credential: Option<(String, String)>,
        stdio: [std::os::fd::OwnedFd; 3],
    ) -> Result<i32, String> {
        let mut command_line = vec!["git".to_owned()];
        command_line.extend(args.iter().cloned());
        let env = child_env(&self.own, &self.home, &self.user, credential);
        let started = self
            .client
            .spawn(&self.user, &command_line, &env, &self.cwd, false, stdio)
            .map_err(|e| e.to_string())?;
        let status = started.wait().map_err(|e| e.to_string())?;
        Ok(status
            .code()
            .unwrap_or_else(|| SIGNAL_EXIT_BASE + status.signal().unwrap_or(0)))
    }

    /// `git config --get remote.<name>.url`, as the code user.
    fn remote_url(&self, name: &str) -> Option<String> {
        let (r, w) = std::io::pipe().ok()?;
        let null = std::fs::File::open("/dev/null").ok()?;
        let err = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/null")
            .ok()?;
        let key = format!("remote.{name}.url");
        let args = ["config".to_owned(), "--get".to_owned(), key];
        let code = self
            .run(&args, None, [null.into(), w.into(), err.into()])
            .ok()?;
        let mut out = String::new();
        std::io::Read::read_to_string(
            &mut std::fs::File::from(std::os::fd::OwnedFd::from(r)),
            &mut out,
        )
        .ok()?;
        (code == 0).then(|| out.trim().to_owned())
    }
}

/// overlordd's own `git credential fill`, outside any repository: what its own configuration gives for `request`.
fn fill(request: &str, own_home: &str) -> Option<(String, String)> {
    let mut child = Command::new("git")
        .args(["credential", "fill"])
        .current_dir("/")
        .env("HOME", own_home)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(request.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    out.status
        .success()
        .then(|| parse_credential(&String::from_utf8_lossy(&out.stdout)))
        .flatten()
}

pub fn main(args: &[String]) -> i32 {
    match run(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("overlord __code-git: {e}");
            GIT_FATAL
        }
    }
}

fn run(args: &[String]) -> Result<i32, String> {
    let env = Env::process();
    let config = IsolationConfig::from_env(&env).ok_or("isolation is off: run git itself")?;
    let db = UserDb::system().map_err(|e| e.message().to_owned())?;
    let user = db
        .user(&config.code_user)
        .ok_or_else(|| format!("user {} does not exist on this host", config.code_user))?;
    let socket = StateDir::resolve(&env)
        .map_err(|e| e.message().to_owned())?
        .path()
        .join(SOCKET_NAME);
    let cwd = std::env::current_dir()
        .map_err(|e| format!("the current directory: {e}"))?
        .to_string_lossy()
        .into_owned();
    let ctx = Ctx {
        client: SpawnerClient::at(socket),
        user: user.name.clone(),
        home: user.home.to_string_lossy().into_owned(),
        own: env
            .vars()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        cwd,
    };
    let credential = subcommand(args)
        .filter(|(sub, _)| NETWORK.contains(sub))
        .and_then(|(sub, rest)| remote_of(sub, rest))
        .and_then(|remote| {
            if remote.contains("://") {
                Some(remote.to_owned())
            } else {
                ctx.remote_url(remote)
            }
        })
        .and_then(|url| credential_request(&url))
        .and_then(|request| fill(&request, &env.home().to_string_lossy()));
    let dup = |fd: std::os::fd::BorrowedFd<'_>| fd.try_clone_to_owned().map_err(|e| e.to_string());
    let stdio = [
        dup(std::io::stdin().as_fd())?,
        dup(std::io::stdout().as_fd())?,
        dup(std::io::stderr().as_fd())?,
    ];
    ctx.run(args, credential, stdio)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_subcommand_is_found_past_global_options_and_its_remote_after_it() {
        let a = words("--no-pager -C /w -c a=b fetch --quiet origin main");
        let (sub, rest) = subcommand(&a).unwrap();
        assert_eq!(sub, "fetch");
        assert_eq!(remote_of(sub, rest), Some("origin"));
        let b = words("-C /w push");
        let (sub, rest) = subcommand(&b).unwrap();
        assert_eq!(remote_of(sub, rest), Some("origin"));
        let c = words("clone -q --bare https://github.com/o/r.git /x");
        let (sub, rest) = subcommand(&c).unwrap();
        assert_eq!(remote_of(sub, rest), Some("https://github.com/o/r.git"));
        assert_eq!(subcommand(&words("--version")), None);
    }

    #[test]
    fn only_a_github_https_remote_gets_a_credential_request_with_its_path() {
        assert_eq!(
            credential_request("https://github.com/Les-Sherpas/overlord.git").as_deref(),
            Some("protocol=https\nhost=github.com\npath=Les-Sherpas/overlord.git\n\n")
        );
        assert_eq!(credential_request("git@github.com:o/r.git"), None);
        assert_eq!(credential_request("/var/lib/bundle"), None);
        assert_eq!(
            parse_credential("protocol=https\nusername=x-access-token\npassword=p=q\n"),
            Some(("x-access-token".to_owned(), "p=q".to_owned()))
        );
    }

    #[test]
    fn the_code_users_git_sees_no_secret_of_overlordds_and_trusts_every_repository() {
        let own = BTreeMap::from([
            ("PATH".to_owned(), "/usr/bin".to_owned()),
            ("OVERLORD_TOKEN".to_owned(), "secret".to_owned()),
            ("GH_TOKEN".to_owned(), "secret".to_owned()),
            ("GIT_INDEX_FILE".to_owned(), "/i".to_owned()),
            ("GIT_CONFIG_COUNT".to_owned(), "9".to_owned()),
            ("LC_ALL".to_owned(), "C".to_owned()),
        ]);
        let env = child_env(&own, "/var/lib/overlord-code", "overlord-code", None);
        assert!(!env.contains_key("OVERLORD_TOKEN") && !env.contains_key("GH_TOKEN"));
        assert_eq!(env["GIT_INDEX_FILE"], "/i");
        assert_eq!(env["HOME"], "/var/lib/overlord-code");
        assert_eq!(env["GIT_CONFIG_COUNT"], "1");
        assert_eq!(env["GIT_CONFIG_KEY_0"], "safe.directory");
        let with = child_env(&own, "/h", "c", Some(("u".to_owned(), "p".to_owned())));
        assert_eq!(with["GIT_CONFIG_COUNT"], "3");
        assert_eq!(with["GIT_CONFIG_VALUE_1"], "");
        assert_eq!(with["OVERLORD_GIT_PASSWORD"], "p");
    }
}
