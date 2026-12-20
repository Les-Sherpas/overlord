//! What overlord installs: the GitHub Releases of [`RELEASE_REPO`] (`vX.Y.Z`), each carrying its `.deb`
//! (`overlord_X.Y.Z_amd64.deb`, attached by the `publish` job of `.github/workflows/release.yml`). The newest is read
//! off the release list.
//!
//! GitHub is read with `gh`: first as overlordd's own GitHub App when the caller holds its token
//! ([`crate::github_app::daemon::DaemonGithub::app_auth`]), then as each github.com account `gh` is logged in to (the
//! active one first: it may be an account without access to the repository). Each call carries its token in its own
//! `GH_TOKEN`; `gh`'s own state is never changed. The newest release found is kept in `<state>/upgrade/latest.json`,
//! which every reader shares: the advise pass asks GitHub at its first run after a start, then every
//! `upgrade.release-poll-seconds`, `overlord version` and `overlord upgrade` on demand.

use std::path::{Path, PathBuf};

use overlord_core::exec::Call;
use overlord_core::github::logins;
use overlord_core::version::{RELEASE_REPO, SemVer};
use overlord_core::{Error, Exec};
use serde::{Deserialize, Serialize};

use crate::github_app::daemon::GhAuth;

/// How old the cached newest release may grow before the advise pass asks GitHub again.
/// `upgrade.release-poll-seconds` at its code default, in seconds: a release noticed an hour late costs nothing.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds, far below f64's exact range"
)]
pub const POLL_SECONDS: f64 = crate::config::daemon::RELEASE_POLL_DEFAULT as f64;
/// The `.deb` a release of `version` carries for amd64: what makes it installable.
pub fn deb_name(version: SemVer) -> String {
    format!("overlord_{version}_amd64.deb")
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

/// The release this one answer of the API describes, when it is a published `vX.Y.Z` release carrying its deb.
fn release_of(r: &GhRelease) -> Option<(SemVer, Release)> {
    if r.draft || r.prerelease {
        return None;
    }
    let version = SemVer::of_tag(&r.tag_name)?;
    let deb = deb_name(version);
    r.assets.iter().any(|a| a.name == deb).then(|| {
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

/// The newest published `vX.Y.Z` release in a `GET /repos/{RELEASE_REPO}/releases` answer that carries its deb; `None`
/// when none does.
pub fn latest_of(json: &str) -> Result<Option<Release>, Error> {
    let releases: Vec<GhRelease> = serde_json::from_str(json)
        .map_err(|e| Error::internal(format!("GitHub's release list is malformed: {e}")))?;
    Ok(releases
        .iter()
        .filter_map(release_of)
        .max_by_key(|(v, _)| *v)
        .map(|(_, r)| r))
}

/// The release a `GET /repos/{RELEASE_REPO}/releases/tags/{tag}` answer describes, refused when it is no installable
/// release.
pub fn release_in(json: &str, tag: &str) -> Result<Release, Error> {
    let r: GhRelease = serde_json::from_str(json)
        .map_err(|e| Error::internal(format!("GitHub's release {tag} is malformed: {e}")))?;
    release_of(&r).map(|(_, r)| r).ok_or_else(|| {
        Error::refused(format!(
            "{RELEASE_REPO}'s release {tag} is a draft, a prerelease, or carries no deb"
        ))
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
pub fn gh(exec: &dyn Exec, app: Option<&GhAuth>, args: &[&str]) -> Result<String, Error> {
    gh_as(
        exec,
        RELEASE_REPO,
        app,
        || login_tokens(exec),
        args,
        overlord_core::exec::RUN_TIMEOUT,
    )
}

/// `gh <args>` with `app`'s token (overlordd's GitHub App), then each of `logins` (asked only once the App failed or
/// there is none) until one answers.
fn gh_as(
    exec: &dyn Exec,
    repo: &str,
    app: Option<&GhAuth>,
    logins: impl FnOnce() -> Vec<(String, String)>,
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
    if failures.is_empty() {
        return Err(Error::refused(
            "no way to read GitHub: gh is logged in to no github.com account",
        ));
    }
    Err(Error::refused(format!(
        "gh could not read {repo} ({})",
        failures.join("; ")
    )))
}

/// The newest installable release, asked of GitHub now: the highest of the release list.
pub fn fetch_latest(exec: &dyn Exec, app: Option<&GhAuth>) -> Result<Option<Release>, Error> {
    latest_of(&gh(
        exec,
        app,
        &["api", &format!("repos/{RELEASE_REPO}/releases?per_page=30")],
    )?)
}

/// The release of `version`, asked of GitHub now; refused when it is not published with its deb.
pub fn fetch_release(
    exec: &dyn Exec,
    app: Option<&GhAuth>,
    version: SemVer,
) -> Result<Release, Error> {
    let tag = version.tag();
    release_in(
        &gh(
            exec,
            app,
            &["api", &format!("repos/{RELEASE_REPO}/releases/tags/{tag}")],
        )?,
        &tag,
    )
}

/// What the last check of GitHub found, shared through `<state>/upgrade/latest.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Latest {
    pub checked_ts: f64,
    /// The newest installable release; `None` when the repository has none yet, or the check failed.
    pub release: Option<Release>,
    /// Why the check failed; `None` when it answered.
    pub error: Option<String>,
}

pub fn latest_file(state: &Path) -> PathBuf {
    state.join("upgrade").join("latest.json")
}

/// The last check; `None` when none ever ran here or its file is unreadable.
pub fn cached(state: &Path) -> Option<Latest> {
    serde_json::from_str::<Latest>(&std::fs::read_to_string(latest_file(state)).ok()?).ok()
}

/// Ask GitHub now and keep the answer for every reader. A failed check is kept too, with the release the previous
/// check found, so a passing outage never hides a known release.
pub fn check(exec: &dyn Exec, app: Option<&GhAuth>, state: &Path, now: f64) -> Latest {
    let latest = match fetch_latest(exec, app) {
        Ok(release) => Latest {
            checked_ts: now,
            release,
            error: None,
        },
        Err(e) => Latest {
            checked_ts: now,
            release: cached(state).and_then(|c| c.release),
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
pub fn commit_exists(exec: &dyn Exec, app: Option<&GhAuth>, sha: &str) -> bool {
    gh(
        exec,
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
pub fn files_of(exec: &dyn Exec, app: Option<&GhAuth>, sha: &str) -> Option<Vec<String>> {
    let out = gh(
        exec,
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
pub fn contains(exec: &dyn Exec, app: Option<&GhAuth>, installed: &str, sha: &str) -> Option<bool> {
    if installed == sha {
        return Some(true);
    }
    let out = gh(
        exec,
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

/// The first installable release whose tag contains `sha`, asked of GitHub now: walking the release list from the newest
/// down while each still contains it (releases are cut from main in order, so the walk stops at the first that does
/// not). `Some(None)` when no release contains it yet; `None` when GitHub cannot say.
pub fn first_release_containing(
    exec: &dyn Exec,
    app: Option<&GhAuth>,
    sha: &str,
) -> Option<Option<Release>> {
    let json = gh(
        exec,
        app,
        &["api", &format!("repos/{RELEASE_REPO}/releases?per_page=30")],
    )
    .ok()?;
    let releases: Vec<GhRelease> = serde_json::from_str(&json).ok()?;
    let mut installable: Vec<(SemVer, Release)> = releases.iter().filter_map(release_of).collect();
    installable.sort_by_key(|(v, _)| std::cmp::Reverse(*v));
    let mut first = None;
    for (_, release) in installable {
        if contains(exec, app, &release.tag, sha)? {
            first = Some(release);
        } else {
            break;
        }
    }
    Some(first)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use overlord_core::exec::{FakeExec, Ran};
    use serde_json::Value;

    use super::*;

    fn release(tag: &str, draft: bool, assets: &[&str]) -> Value {
        serde_json::json!({
            "tag_name": tag, "draft": draft, "prerelease": false,
            "html_url": format!("https://github.com/{RELEASE_REPO}/releases/tag/{tag}"),
            "assets": assets.iter().map(|n| serde_json::json!({"name": n})).collect::<Vec<_>>(),
        })
    }

    fn full(tag: &str) -> Value {
        let v = tag.trim_start_matches('v');
        release(tag, false, &[&format!("overlord_{v}_amd64.deb")])
    }

    /// A gh logged in as `a`.
    fn logged_in() -> FakeExec {
        FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[{"login":"a","active":true,"state":"success"}]}}"#,
                ),
            )
            .on("auth token -h github.com -u a", Ran::ok("tok-a\n"))
    }

    #[test]
    fn latest_is_the_highest_semver_published_release_carrying_its_deb() {
        // release.yml's cut leaves a stable release a prerelease until its images exist (promote).
        let mut pending = full("v0.13.0");
        pending["prerelease"] = Value::Bool(true);
        let list = serde_json::json!([
            full("v0.9.0"),
            full("v0.10.0"),
            release("v0.11.0", true, &["overlord_0.11.0_amd64.deb"]),
            release("v0.12.0", false, &["overlord_0.12.0_arm64.deb"]),
            full("mimic-v9.0.0"),
            full("v1.0.0-rc.1"),
            pending,
        ]);
        let latest = latest_of(&list.to_string()).unwrap().unwrap();
        assert_eq!(latest.version, "0.10.0");
        assert_eq!(latest.tag, "v0.10.0");
        assert!(latest.notes_url.ends_with("/releases/tag/v0.10.0"));
        assert_eq!(latest_of("[]").unwrap(), None);
    }

    #[test]
    fn the_first_release_containing_a_commit_is_the_oldest_of_the_newest_run_that_contains_it() {
        let list = serde_json::json!([full("v1.2.0"), full("v1.1.0"), full("v1.0.0")]).to_string();
        let compare = |tag: &str| format!("compare/abc1234...{tag}");
        let exec = logged_in()
            .on("releases?per_page=30", Ran::ok(list.clone()))
            .on(&compare("v1.2.0"), Ran::ok("ahead\n"))
            .on(&compare("v1.1.0"), Ran::ok("identical\n"))
            .on(&compare("v1.0.0"), Ran::ok("behind\n"));
        let first = first_release_containing(&exec, None, "abc1234")
            .unwrap()
            .unwrap();
        assert_eq!(first.tag, "v1.1.0");
        // Newer than every release: none contains it yet.
        let exec = logged_in()
            .on("releases?per_page=30", Ran::ok(list))
            .on("compare/", Ran::ok("diverged\n"));
        assert_eq!(first_release_containing(&exec, None, "abc1234"), Some(None));
        // GitHub cannot say.
        let exec = logged_in().on("releases?per_page=30", Ran::code(1).with_err("HTTP 502"));
        assert_eq!(first_release_containing(&exec, None, "abc1234"), None);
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

    #[test]
    fn gh_tries_each_login_with_its_own_token() {
        let exec = FakeExec::new()
            .on(
                "auth status",
                Ran::ok(
                    r#"{"hosts":{"github.com":[
                        {"login":"a","active":true,"state":"success"},
                        {"login":"b","active":false,"state":"success"}]}}"#,
                ),
            )
            .on("auth token -h github.com -u a", Ran::ok("tok-a\n"))
            .on("auth token -h github.com -u b", Ran::ok("tok-b\n"))
            .on("api repos", Ran::code(1).with_err("HTTP 404"));
        let err = gh(&exec, None, &["api", "repos/x"]).unwrap_err();
        assert!(err.message().contains("a: HTTP 404"), "{}", err.message());
        assert!(err.message().contains("b: HTTP 404"), "{}", err.message());
        let tokens: Vec<String> = exec
            .calls()
            .iter()
            .filter(|c| c.argv.get(1).map(String::as_str) == Some("api"))
            .filter_map(|c| {
                let overlord_core::exec::CallEnv::Add(vars) = &c.env;
                vars.get("GH_TOKEN").cloned()
            })
            .collect();
        assert_eq!(tokens, ["tok-a", "tok-b"]);
        // gh's own state is only read.
        assert!(
            exec.calls()
                .iter()
                .all(|c| !c.argv.iter().any(|a| a == "switch"))
        );
    }

    #[test]
    fn a_working_login_answers_and_the_next_is_never_asked() {
        let exec = logged_in().on("api repos", Ran::ok("[]"));
        assert_eq!(gh(&exec, None, &["api", "repos/x"]).unwrap(), "[]");
        assert_eq!(
            exec.calls()
                .iter()
                .filter(|c| c.argv.get(1).map(String::as_str) == Some("api"))
                .count(),
            1
        );
    }

    #[test]
    fn a_failed_check_keeps_the_known_release_and_says_why() {
        let state = tempfile::tempdir().unwrap();
        let ok = logged_in()
            .on(
                "api repos",
                Ran::ok(serde_json::json!([full("v0.4.0")]).to_string()),
            )
            .otherwise(Ran::code(1));
        let first = check(&ok, None, state.path(), 10.0);
        assert_eq!(first.release.as_ref().unwrap().version, "0.4.0");
        let down = FakeExec::new().otherwise(Ran::code(1));
        let second = check(&down, None, state.path(), 20.0);
        assert_eq!(second.release, first.release);
        assert!(second.error.is_some());
        assert_eq!(cached(state.path()), Some(second));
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

    #[test]
    fn a_malformed_release_answer_is_an_internal_error_naming_what_was_read() {
        let e = latest_of("not json").unwrap_err();
        assert!(
            e.message()
                .starts_with("GitHub's release list is malformed: "),
            "{}",
            e.message()
        );
        let e = release_in("[]", "v0.4.0").unwrap_err();
        assert!(
            e.message()
                .starts_with("GitHub's release v0.4.0 is malformed: "),
            "{}",
            e.message()
        );
    }

    #[test]
    fn a_draft_or_deb_less_release_is_refused_by_tag_and_a_complete_one_is_returned() {
        let refusal =
            "Les-Sherpas/overlord's release v0.4.0 is a draft, a prerelease, or carries no deb";
        let draft = release("v0.4.0", true, &["overlord_0.4.0_amd64.deb"]);
        assert_eq!(
            release_in(&draft.to_string(), "v0.4.0")
                .unwrap_err()
                .message(),
            refusal
        );
        let bare = release("v0.4.0", false, &[]);
        assert_eq!(
            release_in(&bare.to_string(), "v0.4.0")
                .unwrap_err()
                .message(),
            refusal
        );
        let ok = release_in(&full("v0.4.0").to_string(), "v0.4.0").unwrap();
        assert_eq!((ok.version.as_str(), ok.tag.as_str()), ("0.4.0", "v0.4.0"));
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
    fn a_check_that_cannot_keep_its_answer_still_returns_it_and_logs_the_file() {
        let (_log, logs) = crate::tests::log_support::capture();
        let dir = tempfile::tempdir().unwrap();
        // `upgrade` is a file where the check keeps `upgrade/latest.json`.
        std::fs::write(dir.path().join("upgrade"), "").unwrap();
        let exec = logged_in().on(
            "releases?per_page=30",
            Ran::ok(serde_json::json!([full("v0.4.0")]).to_string()),
        );
        let latest = check(&exec, None, dir.path(), 5.0);
        assert_eq!(latest.release.unwrap().version, "0.4.0");
        assert!(cached(dir.path()).is_none());
        assert!(
            logs.text().contains(&format!(
                "overlord: {} not written:",
                latest_file(dir.path()).display()
            )),
            "{}",
            logs.text()
        );
    }

    #[test]
    fn a_check_file_written_with_a_channel_field_still_reads() {
        let state = tempfile::tempdir().unwrap();
        let file = latest_file(state.path());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            r#"{"checked_ts":1.0,"channel":"repository","release":{"version":"0.4.0","tag":"v0.4.0","notes_url":"u"},"error":null}"#,
        )
        .unwrap();
        assert_eq!(
            cached(state.path()).unwrap().release.unwrap().version,
            "0.4.0"
        );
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
        let found = logged_in().on(&format!("commits/{sha}"), Ran::ok(format!("{sha}\n")));
        assert!(commit_exists(&found, None, &sha));
        let missing = FakeExec::new().otherwise(Ran::code(1));
        assert!(!commit_exists(&missing, None, &sha));
        let untouched = FakeExec::new().otherwise(Ran::code(1));
        assert_eq!(contains(&untouched, None, &sha, &sha), Some(true));
        assert!(
            untouched.calls().is_empty(),
            "the same commit asks GitHub nothing"
        );
    }
}
