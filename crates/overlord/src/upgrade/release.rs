//! What overlord installs: the GitHub Releases of the update channel's repository ([`Channel`]), each carrying
//! `overlord-X.Y.Z-darwin-arm64.tar.gz`, its `SHA256SUMS` and the Ed25519 signature of those sums
//! ([`super::signature::SIGNATURE`]) (the `release / macos` job of `.github/workflows/release.yml`, copied to the tap by
//! its `release / tap` job). The repository's newest is read off its release list; the tap's off its cask's version.
//!
//! GitHub is read with `gh`: first as overlordd's own GitHub App when the caller holds its token
//! ([`crate::github_app::daemon::DaemonGithub::app_auth`]), then as each github.com account `gh` is logged in to (the
//! active one first: it may be an account without access to the repository), then with the token in the Keychain item
//! [`KEYCHAIN_SERVICE`], read
//! through the Security framework (never in a test process). Each call carries its token in its own `GH_TOKEN`; `gh`'s
//! own state is never changed. The newest release found is kept in `<state>/upgrade/latest.json` with its channel,
//! which every reader of that channel shares: the advise pass asks GitHub at its first run after a start, then every
//! `upgrade.release-poll-seconds` or once the channel changed, `overlord version` and `overlord upgrade` on demand.

use std::path::{Path, PathBuf};

use overlord_core::exec::Call;
use overlord_core::github::logins;
use overlord_core::state::TEST_MARK;
use overlord_core::version::{RELEASE_REPO, SemVer};
use overlord_core::{Env, Error, Exec};
use serde::{Deserialize, Serialize};

use super::channel::{Channel, TAP_CASK, cask_version};
use super::signature::{ReleaseKey, SIGNATURE};
use crate::github_app::daemon::GhAuth;

/// How old the cached newest release may grow before the advise pass asks GitHub again.
/// `upgrade.release-poll-seconds` at its code default, in seconds: a release noticed an hour late costs nothing.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds, far below f64's exact range"
)]
pub const POLL_SECONDS: f64 = crate::config::daemon::RELEASE_POLL_DEFAULT as f64;
/// The Keychain item holding a GitHub token that reads the repository, for a Mac whose `gh` cannot.
pub const KEYCHAIN_SERVICE: &str = "io.spare-cycles.overlord.github";
/// The checksums asset every release carries beside its tarball.
pub const SUMS: &str = "SHA256SUMS";

/// The tarball a release of `version` carries.
pub fn tarball_name(version: SemVer) -> String {
    format!("overlord-{version}-darwin-arm64.tar.gz")
}

/// A published release that carries its runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub tag: String,
    /// The release page: its notes, which are the changelog's section for it.
    pub notes_url: String,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// The release this one answer of the API describes, when it is a published release of `channel`'s tag form carrying
/// both assets.
fn release_of(r: &GhRelease, channel: Channel) -> Option<(SemVer, Release)> {
    if r.draft || r.prerelease {
        return None;
    }
    let version = channel.version_of_tag(&r.tag_name)?;
    let tarball = tarball_name(version);
    let carries = |name: &str| r.assets.iter().any(|a| a.name == name);
    (carries(&tarball) && carries(SUMS)).then(|| {
        (
            version,
            Release {
                version: version.to_string(),
                tag: r.tag_name.clone(),
                notes_url: r.html_url.clone(),
            },
        )
    })
}

/// The newest published `vX.Y.Z` release in a `GET /repos/{RELEASE_REPO}/releases` answer that carries its tarball
/// and `SHA256SUMS`; `None` when none does.
pub fn latest_of(json: &str) -> Result<Option<Release>, Error> {
    let releases: Vec<GhRelease> = serde_json::from_str(json)
        .map_err(|e| Error::internal(format!("GitHub's release list is malformed: {e}")))?;
    Ok(releases
        .iter()
        .filter_map(|r| release_of(r, Channel::Repository))
        .max_by_key(|(v, _)| *v)
        .map(|(_, r)| r))
}

/// The release a `GET /repos/{repo}/releases/tags/{tag}` answer of `channel` describes, refused when it is no
/// installable release.
pub fn release_in(json: &str, tag: &str, channel: Channel) -> Result<Release, Error> {
    let r: GhRelease = serde_json::from_str(json)
        .map_err(|e| Error::internal(format!("GitHub's release {tag} is malformed: {e}")))?;
    release_of(&r, channel).map(|(_, r)| r).ok_or_else(|| {
        Error::refused(format!(
            "{}'s release {tag} is a draft, a prerelease, or carries no runtime tarball and {SUMS}",
            channel.repo()
        ))
    })
}

/// The digest `SHA256SUMS` lists for `name` (`<digest>  <name>`, `shasum -a 256`'s format); `None` when absent.
pub fn digest_of(name: &str, sums: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let (digest, file) = (fields.next()?, fields.next()?);
        (fields.next().is_none() && file.trim_start_matches('*') == name)
            .then(|| digest.to_lowercase())
    })
}

/// `X.Y.Z` or `vX.Y.Z` as a version; anything else is refused with what was given.
pub fn version_arg(text: &str) -> Result<SemVer, Error> {
    SemVer::parse(text)
        .or_else(|| SemVer::of_tag(text))
        .ok_or_else(|| Error::refused(format!("{text} is not a release version (X.Y.Z or vX.Y.Z)")))
}

/// `text`'s first line, trimmed; none when it is empty.
fn first_line(text: &str) -> Option<String> {
    let line = text.lines().next().unwrap_or("").trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// The token in the Keychain item [`KEYCHAIN_SERVICE`] (any account), its first line; none when there is no such
/// item, off macOS, and in a test process (`$OVERLORD_UNDER_TEST`): a test never reads, nor asks for, the operator's
/// Keychain.
fn keychain_token(env: &Env) -> Option<String> {
    // cfg!(test): a unit test's env need not carry the mark; the mark covers the spawned binary under test.
    if cfg!(test) || env.get(TEST_MARK).is_some() {
        return None;
    }
    read_keychain(KEYCHAIN_SERVICE)
}

#[cfg(target_os = "macos")]
fn read_keychain(service: &str) -> Option<String> {
    use security_framework::item::{ItemClass, ItemSearchOptions, SearchResult};

    let found = ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(service)
        .load_data(true)
        .search()
        .ok()?;
    match found.into_iter().next()? {
        SearchResult::Data(bytes) => first_line(&String::from_utf8_lossy(&bytes)),
        SearchResult::Ref(_) | SearchResult::Dict(_) | SearchResult::Other => None,
    }
}

#[cfg(not(target_os = "macos"))]
fn read_keychain(_: &str) -> Option<String> {
    None
}

/// Every working `gh` login's token, the active one first, each named for the failure message.
fn login_tokens(exec: &dyn Exec) -> Vec<(String, String)> {
    // `auth status` exits 1 when any account's token is broken; its JSON still lists the working ones.
    let status = exec.run(&Call::new(["gh", "auth", "status", "--json", "hosts"]));
    logins(&status.out)
        .into_iter()
        .filter_map(|login| {
            let ran = exec.run(&Call::new([
                "gh",
                "auth",
                "token",
                "-h",
                "github.com",
                "-u",
                &login,
            ]));
            let token = first_line(&ran.out).filter(|_| ran.code == 0)?;
            Some((login, token))
        })
        .collect()
}

/// Run `gh <args>` with each token until one answers; the answer, or every failure in one refusal.
pub fn gh(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    args: &[&str],
) -> Result<String, Error> {
    gh_within(
        exec,
        env,
        app,
        RELEASE_REPO,
        args,
        overlord_core::exec::RUN_TIMEOUT,
    )
}

/// `gh <args>` for a download of `repo` (an asset of tens of megabytes), with each token until one answers.
pub fn gh_download(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    repo: &str,
    args: &[&str],
) -> Result<String, Error> {
    gh_within(exec, env, app, repo, args, download_timeout(env))
}

/// A download of tens of megabytes (`upgrade.download-timeout-seconds`, `overlordd.json`): minutes, not the default
/// call's two.
pub(crate) fn download_timeout(env: &Env) -> std::time::Duration {
    let default = crate::config::daemon::UPGRADE_DOWNLOAD_TIMEOUT_DEFAULT;
    let seconds = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::UPGRADE_DOWNLOAD_TIMEOUT,
        default,
    )
    .unwrap_or(default);
    #[allow(
        clippy::as_conversions,
        clippy::cast_sign_loss,
        reason = "a whole number of seconds, refused below 1 when it is set"
    )]
    std::time::Duration::from_secs(seconds.max(1) as u64)
}

fn gh_within(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    repo: &str,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<String, Error> {
    gh_as(
        exec,
        repo,
        app,
        || login_tokens(exec),
        || keychain_token(env),
        args,
        timeout,
    )
}

/// `gh <args>` with `app`'s token (overlordd's GitHub App), then each of `logins` (asked only once the App failed or
/// there is none) until one answers, then with `keychain`'s token. The Keychain is read only once every login failed: a
/// read may prompt, and overlordd, which checks for releases on its own, has no window.
fn gh_as(
    exec: &dyn Exec,
    repo: &str,
    app: Option<&GhAuth>,
    logins: impl FnOnce() -> Vec<(String, String)>,
    keychain: impl FnOnce() -> Option<String>,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<String, Error> {
    let run = |token: String| {
        let call = Call::new(std::iter::once("gh").chain(args.iter().copied()))
            .env_add("GH_TOKEN", token)
            .timeout(timeout);
        let ran = exec.run(&call);
        if ran.code == 0 {
            return Ok(ran.out);
        }
        Err(if ran.err.trim().is_empty() {
            format!("exit {}", ran.code)
        } else {
            ran.err.trim().lines().last().unwrap_or("").to_owned()
        })
    };
    let mut failures = Vec::new();
    if let Some((app, token)) = app.and_then(|a| Some((a, a.token()?))) {
        match run(token.to_owned()) {
            Ok(out) => return Ok(out),
            Err(said) => failures.push(format!("{}: {said}", app.who())),
        }
    }
    for (who, token) in logins() {
        match run(token) {
            Ok(out) => return Ok(out),
            Err(said) => failures.push(format!("{who}: {said}")),
        }
    }
    match keychain() {
        Some(token) => match run(token) {
            Ok(out) => return Ok(out),
            Err(said) => failures.push(format!("the Keychain's {KEYCHAIN_SERVICE}: {said}")),
        },
        None if failures.is_empty() => {
            return Err(Error::refused(format!(
                "no way to read GitHub: gh is logged in to no github.com account and the Keychain has no {KEYCHAIN_SERVICE}"
            )));
        }
        None => {}
    }
    Err(Error::refused(format!(
        "gh could not read {repo} ({})",
        failures.join("; ")
    )))
}

/// `gh <args>` against `channel`'s repository, with each token until one answers.
fn gh_on(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    channel: Channel,
    args: &[&str],
) -> Result<String, Error> {
    gh_within(
        exec,
        env,
        app,
        channel.repo(),
        args,
        overlord_core::exec::RUN_TIMEOUT,
    )
}

/// The newest installable release on `channel`, asked of GitHub now. Repository: the highest of its release list.
/// The tap: the release its cask ships, as Mimic's updater reads it, so the tap never offers a version its cask does
/// not install yet.
pub fn fetch_latest(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    channel: Channel,
) -> Result<Option<Release>, Error> {
    let repo = channel.repo();
    match channel {
        Channel::Repository => latest_of(&gh_on(
            exec,
            env,
            app,
            channel,
            &["api", &format!("repos/{repo}/releases?per_page=30")],
        )?),
        Channel::HomebrewTap => {
            let cask = gh_on(
                exec,
                env,
                app,
                channel,
                &[
                    "api",
                    "-H",
                    "Accept: application/vnd.github.raw",
                    &format!("repos/{repo}/contents/{TAP_CASK}"),
                ],
            )?;
            let version = cask_version(&cask).ok_or_else(|| {
                Error::refused(format!("{repo}'s {TAP_CASK} names no version X.Y.Z"))
            })?;
            fetch_release(exec, env, app, channel, version).map(Some)
        }
    }
}

/// The release of `version` on `channel`, asked of GitHub now; refused when it is not published with its runtime.
pub fn fetch_release(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    channel: Channel,
    version: SemVer,
) -> Result<Release, Error> {
    let (repo, tag) = (channel.repo(), channel.tag(version));
    release_in(
        &gh_on(
            exec,
            env,
            app,
            channel,
            &["api", &format!("repos/{repo}/releases/tags/{tag}")],
        )?,
        &tag,
        channel,
    )
}

/// The release's tarball, `SHA256SUMS` and [`SIGNATURE`] on `channel`, downloaded into `dir`: the tarball's and the
/// sums' paths, once the signature verifies the sums against `key`. A release without the signature, or whose
/// signature does not verify, is refused: its tarball is never installed.
pub fn download(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    channel: Channel,
    version: SemVer,
    dir: &Path,
    key: &ReleaseKey,
) -> Result<(PathBuf, PathBuf), Error> {
    let (repo, tag) = (channel.repo(), channel.tag(version));
    let tarball = tarball_name(version);
    let into = dir.to_string_lossy().into_owned();
    gh_within(
        exec,
        env,
        app,
        repo,
        &[
            "release",
            "download",
            &tag,
            "--repo",
            repo,
            "--pattern",
            &tarball,
            "--pattern",
            SUMS,
            "--pattern",
            SIGNATURE,
            "--dir",
            &into,
            "--clobber",
        ],
        download_timeout(env),
    )?;
    let (t, s) = (dir.join(&tarball), dir.join(SUMS));
    if !t.exists() || !s.exists() {
        return Err(Error::refused(format!(
            "{repo}'s {tag} downloaded without {tarball} and {SUMS}"
        )));
    }
    key.verify_files(&s, &dir.join(SIGNATURE))?;
    Ok((t, s))
}

/// What the last check of GitHub found, shared through `<state>/upgrade/latest.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Latest {
    pub checked_ts: f64,
    /// The channel asked; a file from before channels was the repository's.
    #[serde(default)]
    pub channel: Channel,
    /// The newest installable release; `None` when the repository has none yet, or the check failed.
    pub release: Option<Release>,
    /// Why the check failed; `None` when it answered.
    pub error: Option<String>,
}

pub fn latest_file(state: &Path) -> PathBuf {
    state.join("upgrade").join("latest.json")
}

/// The last check of `channel`; `None` when none ever ran here, its file is unreadable, or it asked the other channel
/// (switching channel forgets what the previous one offered, as Mimic's does).
pub fn cached(state: &Path, channel: Channel) -> Option<Latest> {
    serde_json::from_str::<Latest>(&std::fs::read_to_string(latest_file(state)).ok()?)
        .ok()
        .filter(|l| l.channel == channel)
}

/// Ask `channel` now and keep the answer for every reader. A failed check is kept too, with the release the previous
/// check of that channel found, so a passing outage never hides a known release.
pub fn check(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    channel: Channel,
    state: &Path,
    now: f64,
) -> Latest {
    let latest = match fetch_latest(exec, env, app, channel) {
        Ok(release) => Latest {
            checked_ts: now,
            channel,
            release,
            error: None,
        },
        Err(e) => Latest {
            checked_ts: now,
            channel,
            release: cached(state, channel).and_then(|c| c.release),
            error: Some(e.message().to_owned()),
        },
    };
    let file = latest_file(state);
    let written = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            let tmp = file.with_extension("json.tmp");
            std::fs::write(&tmp, format!("{}\n", serde_json::json!(latest)))?;
            std::fs::rename(&tmp, &file)
        });
    if let Err(e) = written {
        tracing::info!("overlord: {} not written: {e}", file.display());
    }
    latest
}

/// Whether the installed `installed` already holds `target`: the same version or a newer one. An unparsable side holds
/// nothing.
pub fn holds(installed: &str, target: &str) -> bool {
    matches!((SemVer::parse(installed), SemVer::parse(target)), (Some(i), Some(t)) if i >= t)
}

/// Whether `newer` is a version past `installed` (an install with no version is past by any).
pub fn is_newer(newer: &str, installed: Option<&str>) -> bool {
    let Some(n) = SemVer::parse(newer) else {
        return false;
    };
    installed.and_then(SemVer::parse).is_none_or(|i| n > i)
}

// ── Commits, for the `live:` waits ──

/// Whether the repository has `sha` as a commit.
pub fn commit_exists(exec: &dyn Exec, env: &Env, app: Option<&GhAuth>, sha: &str) -> bool {
    gh(
        exec,
        env,
        app,
        &[
            "api",
            &format!("repos/{RELEASE_REPO}/commits/{sha}"),
            "--jq",
            ".sha",
        ],
    )
    .is_ok()
}

/// The files `sha` changes; `None` when GitHub cannot say.
pub fn files_of(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    sha: &str,
) -> Option<Vec<String>> {
    let out = gh(
        exec,
        env,
        app,
        &[
            "api",
            &format!("repos/{RELEASE_REPO}/commits/{sha}"),
            "--jq",
            "[.files[].filename]",
        ],
    )
    .ok()?;
    serde_json::from_str(out.trim()).ok()
}

/// Whether `installed` (a commit) contains `sha`: `GET /compare/{sha}...{installed}` reports `installed` ahead of or
/// identical to it. `None` when GitHub cannot say.
pub fn contains(
    exec: &dyn Exec,
    env: &Env,
    app: Option<&GhAuth>,
    installed: &str,
    sha: &str,
) -> Option<bool> {
    if installed == sha {
        return Some(true);
    }
    let out = gh(
        exec,
        env,
        app,
        &[
            "api",
            &format!("repos/{RELEASE_REPO}/compare/{sha}...{installed}"),
            "--jq",
            ".status",
        ],
    )
    .ok()?;
    Some(matches!(out.trim(), "ahead" | "identical"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use overlord_core::exec::{FakeExec, Ran};
    use serde_json::Value;

    use super::*;

    const SC: Channel = Channel::Repository;
    const TAP: Channel = Channel::HomebrewTap;

    fn release(tag: &str, draft: bool, assets: &[&str]) -> Value {
        serde_json::json!({
            "tag_name": tag, "draft": draft, "prerelease": false,
            "html_url": format!("https://github.com/{RELEASE_REPO}/releases/tag/{tag}"),
            "assets": assets.iter().map(|n| serde_json::json!({"name": n})).collect::<Vec<_>>(),
        })
    }

    fn full(tag: &str) -> Value {
        let v = tag.trim_start_matches('v');
        release(
            tag,
            false,
            &[&format!("overlord-{v}-darwin-arm64.tar.gz"), SUMS],
        )
    }

    #[test]
    fn latest_is_the_highest_semver_published_release_carrying_both_assets() {
        let list = serde_json::json!([
            full("v0.9.0"),
            full("v0.10.0"),
            release(
                "v0.11.0",
                true,
                &["overlord-0.11.0-darwin-arm64.tar.gz", SUMS]
            ),
            release("v0.12.0", false, &["overlord-0.12.0-darwin-arm64.tar.gz"]),
            full("mimic-v9.0.0"),
            full("v1.0.0-rc.1"),
        ]);
        let latest = latest_of(&list.to_string()).unwrap().unwrap();
        assert_eq!(latest.version, "0.10.0");
        assert_eq!(latest.tag, "v0.10.0");
        assert!(latest.notes_url.ends_with("/releases/tag/v0.10.0"));
        assert_eq!(latest_of("[]").unwrap(), None);
    }

    #[test]
    fn digest_of_reads_shasum_lines_by_bare_name() {
        let sums = "ABC123  overlord-0.4.0-darwin-arm64.tar.gz\nfff  other\n";
        assert_eq!(
            digest_of("overlord-0.4.0-darwin-arm64.tar.gz", sums).as_deref(),
            Some("abc123")
        );
        assert_eq!(digest_of("overlord-0.5.0-darwin-arm64.tar.gz", sums), None);
    }

    #[test]
    fn logins_are_the_working_accounts_active_first() {
        let status = r#"{"hosts":{"github.com":[
            {"login":"octocat-bot","active":false,"state":"success"},
            {"login":"broken","active":false,"state":"error"},
            {"login":"octocat","active":true,"state":"success"}]}}"#;
        assert_eq!(logins(status), ["octocat", "octocat-bot"]);
        assert_eq!(logins("not json"), Vec::<String>::new());
    }

    /// A test process's environment: the Keychain is never read in it.
    fn under_test() -> Env {
        Env::empty().with(TEST_MARK, "1")
    }

    #[test]
    fn a_test_process_never_reads_the_keychain() {
        assert_eq!(keychain_token(&under_test()), None);
    }

    #[test]
    fn gh_tries_each_login_then_the_keychain_each_with_its_own_token() {
        let exec = FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[{"login":"a","active":true,"state":"success"}]}}"#,
                ),
            )
            .on("auth token -h github.com -u a", Ran::ok("tok-a\n"))
            .on("api repos", Ran::code(1).with_err("HTTP 404"));
        let err = gh_as(
            &exec,
            RELEASE_REPO,
            None,
            || login_tokens(&exec),
            || Some("tok-k".to_owned()),
            &["api", "repos/x"],
            overlord_core::exec::RUN_TIMEOUT,
        )
        .unwrap_err();
        assert!(err.message().contains("a: HTTP 404"), "{}", err.message());
        assert!(err.message().contains("Keychain"), "{}", err.message());
        let tokens: Vec<String> = exec
            .calls()
            .iter()
            .filter(|c| c.argv.get(1).map(String::as_str) == Some("api"))
            .filter_map(|c| {
                let overlord_core::exec::CallEnv::Add(vars) = &c.env;
                vars.get("GH_TOKEN").cloned()
            })
            .collect();
        assert_eq!(tokens, ["tok-a", "tok-k"]);
        // gh's own state is only read.
        assert!(
            exec.calls()
                .iter()
                .all(|c| !c.argv.iter().any(|a| a == "switch"))
        );
    }

    #[test]
    fn a_working_login_never_reads_the_keychain() {
        let exec = FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[{"login":"a","active":true,"state":"success"}]}}"#,
                ),
            )
            .on("auth token -h github.com -u a", Ran::ok("tok-a\n"))
            .on("api repos", Ran::ok("[]"));
        let read = std::cell::Cell::new(false);
        let out = gh_as(
            &exec,
            RELEASE_REPO,
            None,
            || login_tokens(&exec),
            || {
                read.set(true);
                Some("tok-k".to_owned())
            },
            &["api", "repos/x"],
            overlord_core::exec::RUN_TIMEOUT,
        )
        .unwrap();
        assert_eq!(out, "[]");
        assert!(!read.get());
    }

    #[test]
    fn no_login_and_no_keychain_item_says_there_is_no_way_to_read_github() {
        let exec = FakeExec::new().otherwise(Ran::code(1));
        let err = gh_as(
            &exec,
            RELEASE_REPO,
            None,
            || login_tokens(&exec),
            || None,
            &["api", "repos/x"],
            overlord_core::exec::RUN_TIMEOUT,
        )
        .unwrap_err();
        assert!(
            err.message().starts_with("no way to read GitHub"),
            "{}",
            err.message()
        );
    }

    #[test]
    fn a_failed_check_keeps_the_known_release_and_says_why() {
        let state = tempfile::tempdir().unwrap();
        let ok = FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[{"login":"a","active":true,"state":"success"}]}}"#,
                ),
            )
            .on("auth token", Ran::ok("t"))
            .on(
                "api repos",
                Ran::ok(serde_json::json!([full("v0.4.0")]).to_string()),
            )
            .otherwise(Ran::code(1));
        let first = check(&ok, &under_test(), None, SC, state.path(), 10.0);
        assert_eq!(first.release.as_ref().unwrap().version, "0.4.0");
        let down = FakeExec::new().otherwise(Ran::code(1));
        let second = check(&down, &under_test(), None, SC, state.path(), 20.0);
        assert_eq!(second.release, first.release);
        assert!(second.error.is_some());
        assert_eq!(cached(state.path(), SC), Some(second));
    }

    #[test]
    fn holds_and_is_newer_compare_numerically() {
        assert!(holds("0.10.0", "0.9.0"));
        assert!(holds("0.4.0", "0.4.0"));
        assert!(!holds("0.4.0", "0.4.1"));
        assert!(is_newer("0.4.1", Some("0.4.0")));
        assert!(is_newer("0.4.1", None));
        assert!(!is_newer("0.4.0", Some("0.4.0")));
    }

    #[test]
    fn version_arg_takes_a_version_or_its_tag() {
        assert_eq!(version_arg("v0.4.0").unwrap().to_string(), "0.4.0");
        assert_eq!(version_arg("0.4.0").unwrap().to_string(), "0.4.0");
        assert!(version_arg("main").unwrap_err().is_refusal());
    }

    /// A gh logged in as `a`, whose `release download` answers `download`.
    fn logged_in(download: Ran) -> FakeExec {
        FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[{"login":"a","active":true,"state":"success"}]}}"#,
                ),
            )
            .on("auth token -h github.com -u a", Ran::ok("tok-a\n"))
            .on("release download", download)
    }

    fn test_key() -> ReleaseKey {
        super::super::signature::key_of(&super::super::signature::test_signer())
    }

    /// `dir` holding what gh left of a release: its tarball, its sums `s` and their signature by the tests' key.
    fn signed_release(dir: &Path, version: SemVer) {
        std::fs::write(dir.join(tarball_name(version)), "t").unwrap();
        std::fs::write(dir.join(SUMS), "s").unwrap();
        let sig = super::super::signature::sign(&super::super::signature::test_signer(), b"s");
        std::fs::write(dir.join(SIGNATURE), sig).unwrap();
    }

    #[test]
    fn download_asks_gh_for_the_tarball_the_sums_and_their_signature_into_dir_and_returns_their_paths()
     {
        let dir = tempfile::tempdir().unwrap();
        let version = version_arg("0.4.0").unwrap();
        let tarball = tarball_name(version);
        signed_release(dir.path(), version);
        let exec = logged_in(Ran::ok(""));
        let got = download(
            &exec,
            &under_test(),
            None,
            SC,
            version,
            dir.path(),
            &test_key(),
        )
        .unwrap();
        assert_eq!(got, (dir.path().join(&tarball), dir.path().join(SUMS)));
        let calls = exec.calls();
        let call = calls
            .iter()
            .find(|c| c.argv.get(1).map(String::as_str) == Some("release"))
            .unwrap();
        let into = dir.path().to_string_lossy().into_owned();
        assert_eq!(
            call.argv,
            [
                "gh",
                "release",
                "download",
                "v0.4.0",
                "--repo",
                RELEASE_REPO,
                "--pattern",
                &tarball,
                "--pattern",
                SUMS,
                "--pattern",
                SIGNATURE,
                "--dir",
                &into,
                "--clobber",
            ]
        );
        assert_eq!(call.timeout, download_timeout(&Env::empty()));
    }

    #[test]
    fn download_refuses_sums_without_a_signature_or_whose_signature_does_not_verify() {
        let version = version_arg("0.4.0").unwrap();
        let unsigned = tempfile::tempdir().unwrap();
        std::fs::write(unsigned.path().join(tarball_name(version)), "t").unwrap();
        std::fs::write(unsigned.path().join(SUMS), "s").unwrap();
        let e = download(
            &logged_in(Ran::ok("")),
            &under_test(),
            None,
            SC,
            version,
            unsigned.path(),
            &test_key(),
        )
        .unwrap_err();
        assert!(e.is_refusal());
        assert_eq!(
            e.message(),
            "the release carries no SHA256SUMS.sig: an unsigned release is not installed"
        );

        let forged = tempfile::tempdir().unwrap();
        signed_release(forged.path(), version);
        std::fs::write(forged.path().join(SUMS), "s, rewritten after signing").unwrap();
        let e = download(
            &logged_in(Ran::ok("")),
            &under_test(),
            None,
            SC,
            version,
            forged.path(),
            &test_key(),
        )
        .unwrap_err();
        assert!(e.is_refusal());
        assert!(
            e.message()
                .starts_with("SHA256SUMS.sig does not verify SHA256SUMS against the release key "),
            "{}",
            e.message()
        );
    }

    #[test]
    fn download_refuses_a_release_gh_left_without_both_files() {
        let version = version_arg("0.4.0").unwrap();
        let refusal = "Les-Sherpas/overlord's v0.4.0 downloaded without overlord-0.4.0-darwin-arm64.tar.gz and SHA256SUMS";
        let empty = tempfile::tempdir().unwrap();
        let e = download(
            &logged_in(Ran::ok("")),
            &under_test(),
            None,
            SC,
            version,
            empty.path(),
            &test_key(),
        )
        .unwrap_err();
        assert_eq!(e.message(), refusal);
        let half = tempfile::tempdir().unwrap();
        std::fs::write(half.path().join(tarball_name(version)), "t").unwrap();
        let e = download(
            &logged_in(Ran::ok("")),
            &under_test(),
            None,
            SC,
            version,
            half.path(),
            &test_key(),
        )
        .unwrap_err();
        assert_eq!(e.message(), refusal);
    }

    #[test]
    fn download_fails_as_gh_does() {
        let dir = tempfile::tempdir().unwrap();
        let version = version_arg("0.4.0").unwrap();
        let exec = logged_in(Ran::code(1).with_err("release not found"));
        let e = download(
            &exec,
            &under_test(),
            None,
            SC,
            version,
            dir.path(),
            &test_key(),
        )
        .unwrap_err();
        assert!(
            e.message().contains("a: release not found"),
            "{}",
            e.message()
        );
    }
    #[test]
    fn a_malformed_release_answer_is_an_internal_error_naming_what_was_read() {
        let e = latest_of("not json").unwrap_err();
        assert!(
            e.message()
                .starts_with("GitHub's release list is malformed: "),
            "{}",
            e.message()
        );
        let e = release_in("[]", "v0.4.0", SC).unwrap_err();
        assert!(
            e.message()
                .starts_with("GitHub's release v0.4.0 is malformed: "),
            "{}",
            e.message()
        );
    }

    #[test]
    fn a_draft_or_runtime_less_release_is_refused_by_tag_and_a_complete_one_is_returned() {
        let refusal = "Les-Sherpas/overlord's release v0.4.0 is a draft, a prerelease, or carries no runtime tarball and SHA256SUMS";
        let draft = release(
            "v0.4.0",
            true,
            &["overlord-0.4.0-darwin-arm64.tar.gz", SUMS],
        );
        assert_eq!(
            release_in(&draft.to_string(), "v0.4.0", SC)
                .unwrap_err()
                .message(),
            refusal
        );
        let bare = release("v0.4.0", false, &[SUMS]);
        assert_eq!(
            release_in(&bare.to_string(), "v0.4.0", SC)
                .unwrap_err()
                .message(),
            refusal
        );
        let ok = release_in(&full("v0.4.0").to_string(), "v0.4.0", SC).unwrap();
        assert_eq!((ok.version.as_str(), ok.tag.as_str()), ("0.4.0", "v0.4.0"));
    }

    #[test]
    fn logins_of_a_status_without_github_com_hosts_or_that_is_no_json_are_none() {
        assert_eq!(logins("not json"), Vec::<String>::new());
        assert_eq!(logins("{}"), Vec::<String>::new());
        assert_eq!(
            logins(r#"{"hosts":{"github.com":"broken"}}"#),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_failure_without_stderr_says_the_exit_code_and_one_with_it_says_its_last_line() {
        let exec = FakeExec::new().on("api silent", Ran::code(4)).on(
            "api loud",
            Ran::code(1).with_err("warming up\nHTTP 500: boom\n"),
        );
        let tokens = || vec![("a".to_owned(), "tok".to_owned())];
        let run = |what: &str| {
            gh_as(
                &exec,
                RELEASE_REPO,
                None,
                tokens,
                || None,
                &["api", what],
                overlord_core::exec::RUN_TIMEOUT,
            )
            .unwrap_err()
        };
        assert_eq!(
            run("silent").message(),
            "gh could not read Les-Sherpas/overlord (a: exit 4)"
        );
        assert_eq!(
            run("loud").message(),
            "gh could not read Les-Sherpas/overlord (a: HTTP 500: boom)"
        );
    }

    #[test]
    fn the_keychains_token_is_tried_once_every_login_failed_and_its_answer_is_returned() {
        let exec = FakeExec::new().on("api repos", Ran::ok("{\"ok\":true}"));
        let out = gh_as(
            &exec,
            RELEASE_REPO,
            None,
            Vec::new,
            || Some("tok-k".to_owned()),
            &["api", "repos/x"],
            overlord_core::exec::RUN_TIMEOUT,
        )
        .unwrap();
        assert_eq!(out, "{\"ok\":true}");
        let calls = exec.calls();
        let overlord_core::exec::CallEnv::Add(vars) = &calls[0].env;
        assert_eq!(vars.get("GH_TOKEN").map(String::as_str), Some("tok-k"));
    }

    #[test]
    fn gh_download_reads_the_named_repo_with_the_login_token() {
        let exec = FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[{"login":"a","active":true,"state":"success"}]}}"#,
                ),
            )
            .on("auth token -h github.com -u a", Ran::ok("tok-a\n"))
            .on("release download", Ran::ok("done"));
        let out = gh_download(
            &exec,
            &under_test(),
            None,
            "Les-Sherpas/mimic",
            &["release", "download", "v1.0.0"],
        )
        .unwrap();
        assert_eq!(out, "done");
        let download = exec.calls().pop().unwrap();
        assert_eq!(download.timeout, download_timeout(&Env::empty()));
    }

    #[test]
    fn a_check_that_cannot_keep_its_answer_still_returns_it_and_logs_the_file() {
        let (_log, logs) = crate::tests::log_support::capture();
        let dir = tempfile::tempdir().unwrap();
        // `upgrade` is a file where the check keeps `upgrade/latest.json`.
        std::fs::write(dir.path().join("upgrade"), "").unwrap();
        let exec = FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[{"login":"a","active":true,"state":"success"}]}}"#,
                ),
            )
            .on("auth token -h github.com -u a", Ran::ok("tok-a\n"))
            .on(
                "releases?per_page=30",
                Ran::ok(serde_json::json!([full("v0.4.0")]).to_string()),
            );
        let latest = check(&exec, &under_test(), None, SC, dir.path(), 5.0);
        assert_eq!(latest.release.unwrap().version, "0.4.0");
        assert!(cached(dir.path(), SC).is_none());
        assert!(
            logs.text().contains(&format!(
                "overlord: {} not written:",
                latest_file(dir.path()).display()
            )),
            "{}",
            logs.text()
        );
    }

    /// A gh logged in as `a`, the tap's cask shipping `cask_version`, its `overlord-v0.5.0` release answering `tap`.
    fn tap_answering(cask_version: &str, tap: &Value) -> FakeExec {
        FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[{"login":"a","active":true,"state":"success"}]}}"#,
                ),
            )
            .on("auth token -h github.com -u a", Ran::ok("tok-a\n"))
            .on(
                "repos/Les-Sherpas/homebrew-tap/contents/Casks/overlord.rb",
                Ran::ok(format!(
                    "cask \"overlord\" do\n  version \"{cask_version}\"\n  sha256 \"{}\"\nend\n",
                    "0".repeat(64)
                )),
            )
            .on(
                "repos/Les-Sherpas/homebrew-tap/releases/tags/overlord-v0.5.0",
                Ran::ok(tap.to_string()),
            )
            .otherwise(Ran::code(1).with_err("HTTP 404"))
    }

    #[test]
    fn the_tap_offers_the_release_its_cask_ships_from_the_taps_own_copy() {
        let state = tempfile::tempdir().unwrap();
        let exec = tap_answering(
            "0.5.0",
            &release(
                "overlord-v0.5.0",
                false,
                &[
                    "Overlord-0.5.0.zip",
                    "overlord-0.5.0-darwin-arm64.tar.gz",
                    SUMS,
                ],
            ),
        );
        let latest = check(&exec, &under_test(), None, TAP, state.path(), 1.0);
        assert_eq!(latest.error, None);
        let release = latest.release.unwrap();
        assert_eq!(
            (release.version.as_str(), release.tag.as_str()),
            ("0.5.0", "overlord-v0.5.0")
        );
        let cask = exec
            .calls()
            .into_iter()
            .find(|c| c.argv.iter().any(|a| a.ends_with(TAP_CASK)))
            .unwrap();
        assert_eq!(
            cask.argv,
            [
                "gh",
                "api",
                "-H",
                "Accept: application/vnd.github.raw",
                "repos/Les-Sherpas/homebrew-tap/contents/Casks/overlord.rb",
            ]
        );
        assert!(
            exec.calls()
                .iter()
                .all(|c| !c.argv.iter().any(|a| a.contains(RELEASE_REPO))),
            "the tap channel never reads the repository"
        );
    }

    #[test]
    fn a_tap_release_carrying_only_the_app_is_no_runtime_and_says_whose() {
        let state = tempfile::tempdir().unwrap();
        let exec = tap_answering(
            "0.5.0",
            &release("overlord-v0.5.0", false, &["Overlord-0.5.0.zip", SUMS]),
        );
        let latest = check(&exec, &under_test(), None, TAP, state.path(), 1.0);
        assert_eq!(latest.release, None);
        assert_eq!(
            latest.error.as_deref(),
            Some(
                "Les-Sherpas/homebrew-tap's release overlord-v0.5.0 is a draft, a prerelease, or carries no runtime tarball and SHA256SUMS"
            )
        );
        let unpinned = tap_answering("next", &Value::Null);
        let latest = check(&unpinned, &under_test(), None, TAP, state.path(), 2.0);
        assert_eq!(
            latest.error.as_deref(),
            Some("Les-Sherpas/homebrew-tap's Casks/overlord.rb names no version X.Y.Z")
        );
    }

    #[test]
    fn the_tap_downloads_its_own_copy_by_its_own_tag() {
        let dir = tempfile::tempdir().unwrap();
        let version = version_arg("0.5.0").unwrap();
        signed_release(dir.path(), version);
        let exec = logged_in(Ran::ok(""));
        download(
            &exec,
            &under_test(),
            None,
            TAP,
            version,
            dir.path(),
            &test_key(),
        )
        .unwrap();
        let call = exec.calls().pop().unwrap();
        assert_eq!(
            call.argv.get(..6).unwrap(),
            [
                "gh",
                "release",
                "download",
                "overlord-v0.5.0",
                "--repo",
                "Les-Sherpas/homebrew-tap"
            ]
        );
    }

    #[test]
    fn switching_channel_forgets_the_other_channels_check_and_an_old_file_is_spare_cycles() {
        let state = tempfile::tempdir().unwrap();
        let file = latest_file(state.path());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        // A file from before channels: no `channel` field.
        std::fs::write(
            &file,
            r#"{"checked_ts":1.0,"release":{"version":"0.4.0","tag":"v0.4.0","notes_url":"u"},"error":null}"#,
        )
        .unwrap();
        assert_eq!(
            cached(state.path(), SC).unwrap().release.unwrap().version,
            "0.4.0"
        );
        assert_eq!(cached(state.path(), TAP), None);
        // The tap is down: its failed check keeps no release of the repository's.
        let down = FakeExec::new().otherwise(Ran::code(1));
        let failed = check(&down, &under_test(), None, TAP, state.path(), 2.0);
        assert_eq!((failed.channel, failed.release), (TAP, None));
        assert!(cached(state.path(), SC).is_none());
    }

    #[test]
    fn a_version_that_does_not_parse_is_never_newer_and_an_unversioned_install_is_behind_any() {
        assert!(!is_newer("main", Some("0.3.0")));
        assert!(is_newer("0.4.0", None));
        assert!(is_newer("0.4.0", Some("dev")));
        assert!(!holds("0.3.0", "main"));
    }

    #[test]
    fn a_commit_exists_when_github_names_it_and_an_installed_commit_contains_itself() {
        let sha = "a".repeat(40);
        let found = FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[{"login":"a","active":true,"state":"success"}]}}"#,
                ),
            )
            .on("auth token -h github.com -u a", Ran::ok("tok-a\n"))
            .on(&format!("commits/{sha}"), Ran::ok(format!("{sha}\n")));
        assert!(commit_exists(&found, &under_test(), None, &sha));
        let missing = FakeExec::new().otherwise(Ran::code(1));
        assert!(!commit_exists(&missing, &under_test(), None, &sha));
        let untouched = FakeExec::new().otherwise(Ran::code(1));
        assert_eq!(
            contains(&untouched, &under_test(), None, &sha, &sha),
            Some(true)
        );
        assert!(
            untouched.calls().is_empty(),
            "the same commit asks GitHub nothing"
        );
    }
}
