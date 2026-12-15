//! `overlord doctor --host --fix`: put a pin of `packaging/pins.lock` in place at exactly its version. A download is
//! checked against the row's sha256 before anything is unpacked; a tool lands in `<root>/tools/<name>-<version>/`
//! (kept, never overwritten) and `<root>/bin/<program>` links to it, so a pin bump replaces the link and nothing else.
//! Every command goes through [`Exec`], so a test never touches the host.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use overlord_core::Env;
use overlord_core::exec::{Call, Exec};
use overlord_core::version::overlord_root;

use crate::digest::sha256_hex;
use crate::doctor::host::find_program;
use crate::tool_pins::{Kind, LAVISH_LOCK, LAVISH_PACKAGE, Pin};
use crate::upgrade::release::gh_download;
use crate::upgrade::runtime::swap_link;

/// A download or an unpack of tens of megabytes on a cold network: `doctor.step-timeout-seconds`
/// (`overlordd.json`; `doctor` runs as a bare CLI, holding no workspace to read a stored setting from).
pub(crate) fn step_timeout(env: &Env) -> Duration {
    let default = crate::config::daemon::DOCTOR_STEP_TIMEOUT_DEFAULT;
    let seconds = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::DOCTOR_STEP_TIMEOUT,
        default,
    )
    .unwrap_or(default);
    #[allow(
        clippy::as_conversions,
        clippy::cast_sign_loss,
        reason = "a whole number of seconds, refused below 1 when it is set"
    )]
    Duration::from_secs(seconds.max(1) as u64)
}

/// One command; its stdout, or why it failed (the step's name and the command's last line).
fn step(exec: &dyn Exec, env: &Env, what: &str, argv: &[&str]) -> Result<String, String> {
    run(
        exec,
        what,
        &Call::new(argv.iter().copied()).timeout(step_timeout(env)),
    )
}

fn run(exec: &dyn Exec, what: &str, call: &Call) -> Result<String, String> {
    let ran = exec.run(call);
    if ran.code == 0 {
        return Ok(ran.out);
    }
    let said = [ran.err.trim(), ran.out.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .and_then(|s| s.lines().last())
        .unwrap_or("");
    Err(format!("{what}: exit {} {said}", ran.code)
        .trim_end()
        .to_owned())
}

fn io(what: &str, e: &std::io::Error) -> String {
    format!("{what}: {e}")
}

fn s(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The file's sha256 must be the row's.
fn check_sum(exec: &dyn Exec, env: &Env, pin: &Pin, file: &Path) -> Result<(), String> {
    let Some(want) = &pin.checksum else {
        return Err(format!("{} has no sha256 in pins.lock", pin.name));
    };
    let said = step(exec, env, "sha256", &["shasum", "-a", "256", &s(file)])?;
    let got = said.split_whitespace().next().unwrap_or("unreadable");
    if got == want {
        Ok(())
    } else {
        Err(format!(
            "sha256: {} is {got}, pins.lock says {want}",
            pin.url()
        ))
    }
}

/// Install `pin` at its pinned version; what was done, or why not.
pub fn install(pin: &Pin, env: &Env, exec: &dyn Exec) -> Result<String, String> {
    let root = overlord_root(env);
    match pin.kind {
        Kind::Binary => install_binary(pin, &root, env, exec),
        Kind::App => install_app(pin, env, exec),
        Kind::Toolchain => install_toolchain(pin, &root, env, exec),
        Kind::Npm => install_npm(pin, &root, env, exec),
        Kind::GhExtension | Kind::System => {
            Err(format!("{} is not installed by overlord doctor", pin.name))
        }
    }
}

/// The npm project of an `npm` row: its `package.json` and lockfile, embedded in the binary.
fn npm_project(pin: &Pin) -> Option<(&'static str, &'static str)> {
    (pin.name == "lavish-axi").then_some((LAVISH_PACKAGE, LAVISH_LOCK))
}

/// An `npm` row: its project's lockfile (whose sha256 is the row's) installed with `npm ci`, which checks every tarball
/// against the lockfile's integrity, into `tools/<name>-<version>/`; `bin/<name>` links to the row's `bin=`.
fn install_npm(pin: &Pin, root: &Path, env: &Env, exec: &dyn Exec) -> Result<String, String> {
    let (manifest, lock) = npm_project(pin)
        .ok_or_else(|| format!("{} has no npm project under packaging/", pin.name))?;
    let link = pin
        .link_target()
        .ok_or_else(|| format!("{} has no bin= in pins.lock", pin.name))?;
    let want = pin
        .checksum
        .as_deref()
        .ok_or_else(|| format!("{} has no sha256 in pins.lock", pin.name))?;
    let got = sha256_hex(lock.as_bytes());
    if got != want {
        return Err(format!(
            "sha256: packaging/lavish/package-lock.json is {got}, pins.lock says {want}"
        ));
    }
    let rel_dir = format!("{}-{}", pin.name, pin.version);
    let dir = root.join("tools").join(&rel_dir);
    let fresh = !dir.exists();
    if fresh {
        npm_install(pin, root, &dir, env, exec, manifest, lock)?;
    }
    let bin_dir = root.join("bin");
    std::fs::create_dir_all(&bin_dir).map_err(|e| io("bin", &e))?;
    swap_link(&bin_dir.join(&pin.name), &link).map_err(|e| e.message().to_owned())?;
    Ok(format!(
        "{} {} {} in {}",
        pin.name,
        pin.version,
        if fresh { "installed" } else { "linked" },
        dir.display()
    ))
}

/// `npm ci` of the row's project in a temporary directory under `tools/`, checked (the installed version is the row's,
/// its CLI is there and executable), then renamed to `dir`: a failed install leaves no `dir`.
fn npm_install(
    pin: &Pin,
    root: &Path,
    dir: &Path,
    env: &Env,
    exec: &dyn Exec,
    manifest: &str,
    lock: &str,
) -> Result<(), String> {
    let node = find_program(env, "node").ok_or_else(|| {
        "node: not found in the runtime's bin/ or on PATH: `overlord doctor --host --fix --tool node`".to_owned()
    })?;
    let npm = find_program(env, "npm").ok_or_else(|| {
        "npm: not found in the runtime's bin/ or on PATH: `overlord doctor --host --fix --tool node`".to_owned()
    })?;
    let tools = root.join("tools");
    std::fs::create_dir_all(&tools).map_err(|e| io("tools", &e))?;
    let work = tempfile::Builder::new()
        .prefix("overlord-tool-")
        .tempdir_in(&tools)
        .map_err(|e| io("tempdir", &e))?;
    std::fs::write(work.path().join("package.json"), manifest)
        .map_err(|e| io("package.json", &e))?;
    std::fs::write(work.path().join("package-lock.json"), lock)
        .map_err(|e| io("package-lock.json", &e))?;
    // npm's own shebang is `env node`: node's folder leads the PATH, wherever node is.
    let node_dir = node.parent().map_or_default(s);
    let path = format!("{node_dir}:{}", env.get("PATH").unwrap_or_default());
    run(
        exec,
        "npm ci",
        &Call::new([
            s(&npm).as_str(),
            "ci",
            "--omit=dev",
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
        ])
        .cwd(work.path())
        .env_add("PATH", path)
        .timeout(step_timeout(env)),
    )?;
    check_installed_version(pin, work.path())?;
    let cli = work
        .path()
        .join(pin.bins().first().map_or("", String::as_str));
    if !cli.is_file() {
        return Err(format!("npm ci: {} holds no {}", pin.name, cli.display()));
    }
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| io("chmod", &e))?;
    std::fs::rename(work.path(), dir).map_err(|e| io("install", &e))?;
    Ok(())
}

/// The version `npm ci` installed under `work` must be the row's: the lockfile, not the pin, decides what npm fetches.
fn check_installed_version(pin: &Pin, work: &Path) -> Result<(), String> {
    let package = work
        .join("node_modules")
        .join(&pin.name)
        .join("package.json");
    let installed: serde_json::Value = std::fs::read_to_string(&package)
        .map_err(|e| io("installed package.json", &e))
        .and_then(|text| {
            serde_json::from_str(&text).map_err(|e| format!("installed package.json: {e}"))
        })?;
    let held = installed
        .get("version")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("none");
    if held != pin.version {
        return Err(format!(
            "npm ci: the lockfile holds {} {held}, pins.lock says {}",
            pin.name, pin.version
        ));
    }
    Ok(())
}

/// The row's download into `file`: a `gh:<repo>@<tag>/<asset>` source with gh, as each logged-in account until one can
/// read it (a private repository's release); any other URL with curl.
fn download(url: &str, file: &Path, env: &Env, exec: &dyn Exec) -> Result<(), String> {
    let Some((repo, tag, asset)) = gh_source(url) else {
        return step(
            exec,
            env,
            "download",
            &["curl", "-fsSL", "-o", &s(file), url],
        )
        .map(drop);
    };
    let dir = file
        .parent()
        .ok_or_else(|| format!("download: {} has no directory", file.display()))?;
    gh_download(
        exec,
        env,
        None,
        repo,
        &[
            "release",
            "download",
            tag,
            "--repo",
            repo,
            "--pattern",
            asset,
            "--dir",
            &s(dir),
            "--clobber",
        ],
    )
    .map_err(|e| format!("download {url}: {}", e.message()))?;
    std::fs::rename(dir.join(asset), file).map_err(|e| io(&format!("download {url}"), &e))
}

fn install_binary(pin: &Pin, root: &Path, env: &Env, exec: &dyn Exec) -> Result<String, String> {
    let rel_dir = format!("{}-{}", pin.name, pin.version);
    let dir = root.join("tools").join(&rel_dir);
    let url = pin.url();
    let bins = match pin.bins() {
        b if b.is_empty() => vec![pin.name.clone()],
        b => b,
    };
    let fresh = !dir.exists();
    if fresh {
        let work = tempfile::Builder::new()
            .prefix("overlord-tool-")
            .tempdir_in(
                std::fs::create_dir_all(root.join("tools"))
                    .map(|()| root.join("tools"))
                    .map_err(|e| io("tools", &e))?,
            )
            .map_err(|e| io("tempdir", &e))?;
        let file = work.path().join("download");
        download(&url, &file, env, exec)?;
        check_sum(exec, env, pin, &file)?;
        let unpacked = work.path().join("tree");
        std::fs::create_dir_all(&unpacked).map_err(|e| io("mkdir", &e))?;
        let extension = Path::new(&url).extension().and_then(|e| e.to_str());
        if extension == Some("zip") {
            step(
                exec,
                env,
                "unzip",
                &["unzip", "-q", "-o", &s(&file), "-d", &s(&unpacked)],
            )?;
        } else if matches!(extension, Some("gz" | "tgz")) {
            step(
                exec,
                env,
                "untar",
                &["tar", "-xzf", &s(&file), "-C", &s(&unpacked)],
            )?;
        } else {
            let target = unpacked.join(&pin.name);
            std::fs::rename(&file, &target).map_err(|e| io("place", &e))?;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| io("chmod", &e))?;
        }
        for bin in &bins {
            if !unpacked.join(bin).exists() {
                return Err(format!("unpack: {url} holds no {bin}"));
            }
        }
        std::fs::rename(&unpacked, &dir).map_err(|e| io("install", &e))?;
    }
    let bin_dir = root.join("bin");
    std::fs::create_dir_all(&bin_dir).map_err(|e| io("bin", &e))?;
    for bin in &bins {
        let program = bin.rsplit('/').next().unwrap_or(bin);
        swap_link(&bin_dir.join(program), &format!("../tools/{rel_dir}/{bin}"))
            .map_err(|e| e.message().to_owned())?;
    }
    Ok(format!(
        "{} {} {} in {}",
        pin.name,
        pin.version,
        if fresh { "installed" } else { "linked" },
        dir.display()
    ))
}

/// `gh:<owner/repo>@<tag>/<asset>`, as the row names it.
fn gh_source(url: &str) -> Option<(&str, &str, &str)> {
    let rest = url.strip_prefix("gh:")?;
    let (repo, rest) = rest.split_once('@')?;
    let (tag, asset) = rest.split_once('/')?;
    Some((repo, tag, asset))
}

fn install_app(pin: &Pin, env: &Env, exec: &dyn Exec) -> Result<String, String> {
    let url = pin.url();
    let (repo, tag, asset) = gh_source(&url)
        .ok_or_else(|| format!("{}: source {url} is not gh:<repo>@<tag>/<asset>", pin.name))?;
    let dest = pin
        .dest()
        .ok_or_else(|| format!("{} has no dest= in pins.lock", pin.name))?;
    let bundle = pin
        .attrs
        .get("bundle")
        .ok_or_else(|| format!("{} has no bundle= in pins.lock", pin.name))?;
    let app = Path::new(dest).join(bundle);
    let process = bundle.strip_suffix(".app").unwrap_or(bundle);
    if exec.run(&Call::new(["pgrep", "-x", process])).code == 0 {
        return Err(format!(
            "{process} is running: quit it, then run this again (it is replaced in {dest})"
        ));
    }
    let work = tempfile::tempdir().map_err(|e| io("tempdir", &e))?;
    let dir = s(work.path());
    gh_download(
        exec,
        env,
        None,
        repo,
        &[
            "release",
            "download",
            tag,
            "--repo",
            repo,
            "--pattern",
            asset,
            "--dir",
            &dir,
            "--clobber",
        ],
    )
    .map_err(|e| e.message().to_owned())?;
    let file = work.path().join(asset);
    check_sum(exec, env, pin, &file)?;
    let unpacked = work.path().join("tree");
    step(
        exec,
        env,
        "unzip",
        &["unzip", "-q", "-o", &s(&file), "-d", &s(&unpacked)],
    )?;
    let built = unpacked.join(bundle);
    if !built.exists() {
        return Err(format!("unzip: {asset} holds no {bundle}"));
    }
    let aside = Path::new(dest).join(format!("{bundle}.old"));
    if app.exists() {
        let _ = std::fs::remove_dir_all(&aside);
        std::fs::rename(&app, &aside).map_err(|e| io("move the old app aside", &e))?;
    }
    if let Err(why) = step(exec, env, "ditto", &["ditto", &s(&built), &s(&app)]) {
        // A failed copy leaves the old app where it was.
        let _ = std::fs::remove_dir_all(&app);
        if aside.exists() {
            let _ = std::fs::rename(&aside, &app);
        }
        return Err(why);
    }
    let _ = std::fs::remove_dir_all(&aside);
    Ok(format!(
        "{} {} installed in {}",
        pin.name,
        pin.version,
        app.display()
    ))
}

fn install_toolchain(pin: &Pin, root: &Path, env: &Env, exec: &dyn Exec) -> Result<String, String> {
    let linked = root.join("bin").join(&pin.source);
    let rustup = if linked.exists() {
        s(&linked)
    } else {
        pin.source.clone()
    };
    let mut argv = vec![
        rustup.as_str(),
        "toolchain",
        "install",
        pin.version.as_str(),
        "--profile",
        "minimal",
    ];
    let components = pin
        .attrs
        .get("components")
        .map_or_else(Vec::new, |c| c.split(',').collect::<Vec<_>>());
    for component in &components {
        argv.extend(["-c", component]);
    }
    step(exec, env, "rustup", &argv)?;
    Ok(format!(
        "{} {} installed by {}",
        pin.name, pin.version, pin.source
    ))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::fmt::Write as _;

    use overlord_core::exec::{FakeExec, Ran, RealExec};
    use sha2::{Digest as _, Sha256};

    use super::*;
    use crate::tool_pins::read;

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .fold(String::new(), |mut hex, b| {
                let _ = write!(hex, "{b:02x}");
                hex
            })
    }

    fn world(root: &Path) -> Env {
        Env::empty()
            .with("OVERLORD_ROOT", root.to_string_lossy())
            .with("PATH", "/usr/bin:/bin")
    }

    #[test]
    fn a_gh_source_splits_into_repo_tag_and_asset() {
        assert_eq!(
            gh_source("gh:Les-Sherpas/homebrew-tap@mimic-v1.8.2/Mimic-1.8.2.zip"),
            Some((
                "Les-Sherpas/homebrew-tap",
                "mimic-v1.8.2",
                "Mimic-1.8.2.zip"
            ))
        );
        assert_eq!(gh_source("https://x"), None);
    }

    #[test]
    fn a_wrong_sum_installs_nothing() {
        let root = tempfile::tempdir().unwrap();
        let pin = read(&format!(
            "binary jq 1.8.2 {} https://x/jq-{{version}} need=agents\n",
            "a".repeat(64)
        ))
        .unwrap()
        .remove(0);
        let exec = FakeExec::new()
            .on("curl", Ran::ok(""))
            .on("shasum", Ran::ok(format!("{}  f\n", "b".repeat(64))));
        let err = install(&pin, &world(root.path()), &exec).unwrap_err();
        assert!(
            err.starts_with("sha256: https://x/jq-1.8.2 is bbbb"),
            "{err}"
        );
        assert!(!root.path().join("tools/jq-1.8.2").exists());
        assert!(!root.path().join("bin/jq").exists());
    }

    /// A root whose `bin/` holds a node and an npm that stand in for the real ones: the npm writes the install an
    /// `npm ci` of the lockfile leaves, and records its arguments and its `PATH`'s first entry.
    fn npm_world(root: &Path, version: &str) -> Env {
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let npm = format!(
            "#!/bin/sh\nmkdir -p node_modules/lavish-axi/dist\nprintf '#!/usr/bin/env node\\n' > node_modules/lavish-axi/dist/cli.mjs\nprintf '{{\"name\":\"lavish-axi\",\"version\":\"{version}\"}}' > node_modules/lavish-axi/package.json\necho \"$@\" > npm-args.txt\necho \"${{PATH%%:*}}\" > npm-path.txt\n"
        );
        for (name, body) in [("node", "#!/bin/sh\n".to_owned()), ("npm", npm)] {
            let path = root.join("bin").join(name);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        world(root)
    }

    #[test]
    fn an_npm_row_whose_sum_is_not_its_lockfiles_installs_nothing() {
        let root = tempfile::tempdir().unwrap();
        let env = npm_world(root.path(), "0.1.100");
        let pin = read(&format!(
            "npm lavish-axi 0.1.100 {} lavish-axi need=design bin=node_modules/lavish-axi/dist/cli.mjs\n",
            "a".repeat(64)
        ))
        .unwrap()
        .remove(0);
        let err = install(&pin, &env, &RealExec::new(env.clone())).unwrap_err();
        assert!(
            err.starts_with("sha256: packaging/lavish/package-lock.json is "),
            "{err}"
        );
        assert!(!root.path().join("tools/lavish-axi-0.1.100").exists());
        assert!(!root.path().join("bin/lavish-axi").exists());
    }

    /// An `Exec` that answers each call from a closure, which leaves the files the real command would.
    struct Scripted<F>(F);

    impl<F> std::fmt::Debug for Scripted<F> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Scripted")
        }
    }

    impl<F: Fn(&[&str], &Call) -> Ran + Send + Sync> Exec for Scripted<F> {
        fn run(&self, call: &Call) -> Ran {
            let argv: Vec<&str> = call.argv.iter().map(String::as_str).collect();
            (self.0)(&argv, call)
        }

        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    const ZIP: &[u8] = b"not really a zip";

    fn app_pin(extra: &str) -> Pin {
        read(&format!(
            "app mimic 1.8.2 {} gh:Les-Sherpas/homebrew-tap@mimic-v{{version}}/Mimic-{{version}}.zip {extra}\n",
            sha(ZIP)
        ))
        .unwrap()
        .remove(0)
    }

    /// gh, pgrep, shasum, unzip and ditto as one macOS app install runs them; `holds_bundle` is whether the zip holds
    /// `Mimic.app`, `ditto_fails` whether the copy fails.
    fn app_host(running: bool, holds_bundle: bool, ditto_fails: bool) -> impl Exec {
        Scripted(move |argv: &[&str], _: &Call| match argv {
            ["pgrep", "-x", "Mimic"] => Ran::code(i32::from(!running)),
            ["gh", "auth", "status", ..] => Ran::ok(
                r#"{"hosts":{"github.com":[{"login":"octocat","active":true,"state":"success"}]}}"#,
            ),
            ["gh", "auth", "token", ..] => Ran::ok("tok\n"),
            ["gh", "release", "download", rest @ ..] => {
                let dir = rest.iter().position(|a| *a == "--dir").map(|i| rest[i + 1]);
                std::fs::write(Path::new(dir.unwrap()).join("Mimic-1.8.2.zip"), ZIP).unwrap();
                Ran::ok("")
            }
            ["shasum", "-a", "256", file] => Ran::ok(format!("{}  {file}\n", sha(ZIP))),
            ["unzip", "-q", "-o", _, "-d", tree] => {
                let tree = Path::new(tree);
                if holds_bundle {
                    std::fs::create_dir_all(tree.join("Mimic.app")).unwrap();
                    std::fs::write(tree.join("Mimic.app/marker"), "new").unwrap();
                } else {
                    std::fs::create_dir_all(tree).unwrap();
                }
                Ran::ok("")
            }
            ["ditto", from, to] if ditto_fails => {
                std::fs::create_dir_all(to).unwrap();
                std::fs::write(Path::new(to).join("partial"), "x").unwrap();
                assert!(Path::new(from).exists());
                Ran::code(1).with_err("ditto: no space left\n")
            }
            ["ditto", from, to] => {
                std::fs::create_dir_all(to).unwrap();
                std::fs::copy(Path::new(from).join("marker"), Path::new(to).join("marker"))
                    .unwrap();
                Ran::ok("")
            }
            other => Ran::code(127).with_err(format!("unscripted {other:?}")),
        })
    }

    fn applications(old: Option<&str>) -> tempfile::TempDir {
        let dest = tempfile::tempdir().unwrap();
        if let Some(old) = old {
            std::fs::create_dir(dest.path().join("Mimic.app")).unwrap();
            std::fs::write(dest.path().join("Mimic.app/marker"), old).unwrap();
        }
        dest
    }

    #[test]
    fn an_app_replaces_the_old_one_and_leaves_nothing_aside() {
        let dest = applications(Some("old"));
        let pin = app_pin(&format!("dest={} bundle=Mimic.app", dest.path().display()));
        let env = Env::empty().with(overlord_core::state::TEST_MARK, "1");
        let said = install(&pin, &env, &app_host(false, true, false)).unwrap();
        let app = dest.path().join("Mimic.app");
        assert_eq!(said, format!("mimic 1.8.2 installed in {}", app.display()));
        assert_eq!(std::fs::read_to_string(app.join("marker")).unwrap(), "new");
        assert!(!dest.path().join("Mimic.app.old").exists());
        let fresh = applications(None);
        let pin = app_pin(&format!("dest={} bundle=Mimic.app", fresh.path().display()));
        install(&pin, &env, &app_host(false, true, false)).unwrap();
        assert_eq!(
            std::fs::read_to_string(fresh.path().join("Mimic.app/marker")).unwrap(),
            "new"
        );
    }

    #[test]
    fn a_failed_copy_puts_the_old_app_back() {
        let dest = applications(Some("old"));
        let pin = app_pin(&format!("dest={} bundle=Mimic.app", dest.path().display()));
        let env = Env::empty().with(overlord_core::state::TEST_MARK, "1");
        let err = install(&pin, &env, &app_host(false, true, true)).unwrap_err();
        assert_eq!(err, "ditto: exit 1 ditto: no space left");
        let app = dest.path().join("Mimic.app");
        assert_eq!(std::fs::read_to_string(app.join("marker")).unwrap(), "old");
        assert!(!app.join("partial").exists());
        assert!(!dest.path().join("Mimic.app.old").exists());
    }

    #[test]
    fn an_app_is_refused_while_running_or_when_its_row_or_zip_is_wrong() {
        let dest = applications(Some("old"));
        let env = Env::empty().with(overlord_core::state::TEST_MARK, "1");
        let d = dest.path().display();
        let ok = app_pin(&format!("dest={d} bundle=Mimic.app"));
        let err = install(&ok, &env, &app_host(true, true, false)).unwrap_err();
        assert_eq!(
            err,
            format!("Mimic is running: quit it, then run this again (it is replaced in {d})")
        );
        let err = install(&ok, &env, &app_host(false, false, false)).unwrap_err();
        assert_eq!(err, "unzip: Mimic-1.8.2.zip holds no Mimic.app");
        assert_eq!(
            std::fs::read_to_string(dest.path().join("Mimic.app/marker")).unwrap(),
            "old",
            "a zip without the bundle leaves the installed app alone"
        );
        let err = install(
            &app_pin("bundle=Mimic.app"),
            &env,
            &app_host(false, true, false),
        )
        .unwrap_err();
        assert_eq!(err, "mimic has no dest= in pins.lock");
        let err = install(
            &app_pin(&format!("dest={d}")),
            &env,
            &app_host(false, true, false),
        )
        .unwrap_err();
        assert_eq!(err, "mimic has no bundle= in pins.lock");
        let mut wrong = ok.clone();
        wrong.checksum = Some("b".repeat(64));
        let err = install(&wrong, &env, &app_host(false, true, false)).unwrap_err();
        assert!(
            err.starts_with(&format!(
                "sha256: {} is {}, pins.lock says {}",
                ok.url(),
                sha(ZIP),
                "b".repeat(64)
            )),
            "{err}"
        );
        let mut sourced = ok.clone();
        sourced.source = "https://x/m.zip".to_owned();
        let err = install(&sourced, &env, &app_host(false, true, false)).unwrap_err();
        assert_eq!(
            err,
            "mimic: source https://x/m.zip is not gh:<repo>@<tag>/<asset>"
        );
        let mut unsummed = ok;
        unsummed.checksum = None;
        let err = install(&unsummed, &env, &app_host(false, true, false)).unwrap_err();
        assert_eq!(err, "mimic has no sha256 in pins.lock");
    }

    #[test]
    fn a_toolchain_is_installed_by_rustup_with_its_components() {
        let root = tempfile::tempdir().unwrap();
        let pin = read("toolchain cargo 1.100.1 - rustup components=clippy,rustfmt\n")
            .unwrap()
            .remove(0);
        let env = world(root.path());
        let exec = FakeExec::new().on("rustup toolchain install", Ran::ok(""));
        let said = install(&pin, &env, &exec).unwrap();
        assert_eq!(said, "cargo 1.100.1 installed by rustup");
        assert_eq!(
            exec.calls()[0].argv,
            [
                "rustup",
                "toolchain",
                "install",
                "1.100.1",
                "--profile",
                "minimal",
                "-c",
                "clippy",
                "-c",
                "rustfmt"
            ]
        );
        // The runtime's own rustup, when it has one, runs in place of the PATH's.
        std::fs::create_dir_all(root.path().join("bin")).unwrap();
        std::fs::write(root.path().join("bin/rustup"), "").unwrap();
        let plain = read("toolchain cargo 1.100.1 - rustup\n")
            .unwrap()
            .remove(0);
        let exec = FakeExec::new().on("toolchain install", Ran::ok(""));
        install(&plain, &env, &exec).unwrap();
        assert_eq!(
            exec.calls()[0].argv,
            [
                &root.path().join("bin/rustup").to_string_lossy(),
                "toolchain",
                "install",
                "1.100.1",
                "--profile",
                "minimal"
            ]
        );
    }

    #[test]
    fn a_failed_step_says_its_name_its_exit_and_the_last_line_the_command_said() {
        let root = tempfile::tempdir().unwrap();
        let pin = read("toolchain cargo 1.100.1 - rustup\n")
            .unwrap()
            .remove(0);
        let env = world(root.path());
        for (ran, want) in [
            (
                Ran::code(1).with_err("info: syncing\nerror: no network\n"),
                "rustup: exit 1 error: no network",
            ),
            (
                Ran {
                    code: 2,
                    out: "first\nlast line\n".to_owned(),
                    ..Ran::default()
                },
                "rustup: exit 2 last line",
            ),
            (Ran::code(3), "rustup: exit 3"),
        ] {
            let exec = FakeExec::new().on("rustup", ran);
            assert_eq!(install(&pin, &env, &exec).unwrap_err(), want);
        }
    }

    #[test]
    fn a_row_the_installer_does_not_own_is_left_to_its_owner() {
        let root = tempfile::tempdir().unwrap();
        let env = world(root.path());
        let rows = read("gh-extension aw 1.0.0 - github/gh-aw\nsystem git 2.0.0 - git\n").unwrap();
        assert_eq!(rows.len(), 2);
        for pin in rows {
            assert_eq!(
                install(&pin, &env, &FakeExec::new()).unwrap_err(),
                format!("{} is not installed by overlord doctor", pin.name)
            );
        }
    }

    #[test]
    fn an_npm_row_installs_once_into_its_versioned_dir_with_its_cli_executable_then_only_links() {
        let root = tempfile::tempdir().unwrap();
        let pin = crate::tool_pins::get(Kind::Npm, "lavish-axi").unwrap();
        let env = npm_world(root.path(), &pin.version);
        let dir = root
            .path()
            .join(format!("tools/lavish-axi-{}", pin.version));
        let said = install(pin, &env, &RealExec::new(env.clone())).unwrap();
        assert_eq!(
            said,
            format!("lavish-axi {} installed in {}", pin.version, dir.display())
        );
        let cli = dir.join("node_modules/lavish-axi/dist/cli.mjs");
        assert_eq!(
            std::fs::metadata(&cli).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("npm-args.txt")).unwrap(),
            "ci --omit=dev --ignore-scripts --no-audit --no-fund\n"
        );
        assert_eq!(
            std::fs::read_link(root.path().join("bin/lavish-axi")).unwrap(),
            Path::new(&pin.link_target().unwrap())
        );
        let tools: Vec<_> = std::fs::read_dir(root.path().join("tools"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(tools.len(), 1, "no temporary install left: {tools:?}");
        let again = install(pin, &env, &RealExec::new(env.clone())).unwrap();
        assert_eq!(
            again,
            format!("lavish-axi {} linked in {}", pin.version, dir.display())
        );
    }

    #[test]
    fn an_npm_row_without_its_project_bin_or_sum_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let env = world(root.path());
        let pin = crate::tool_pins::get(Kind::Npm, "lavish-axi")
            .unwrap()
            .clone();
        let mut foreign = pin.clone();
        foreign.name = "other".to_owned();
        assert_eq!(
            install(&foreign, &env, &FakeExec::new()).unwrap_err(),
            "other has no npm project under packaging/"
        );
        let mut unlinked = pin.clone();
        unlinked.attrs.remove("bin");
        assert_eq!(
            install(&unlinked, &env, &FakeExec::new()).unwrap_err(),
            "lavish-axi has no bin= in pins.lock"
        );
        let mut unsummed = pin;
        unsummed.checksum = None;
        assert_eq!(
            install(&unsummed, &env, &FakeExec::new()).unwrap_err(),
            "lavish-axi has no sha256 in pins.lock"
        );
    }

    #[test]
    fn an_npm_install_whose_lockfile_does_not_hold_the_cli_or_the_version_installs_nothing() {
        let root = tempfile::tempdir().unwrap();
        let pin = crate::tool_pins::get(Kind::Npm, "lavish-axi").unwrap();
        std::fs::create_dir_all(root.path().join("bin")).unwrap();
        for name in ["node", "npm"] {
            std::fs::write(root.path().join("bin").join(name), "").unwrap();
            std::fs::set_permissions(
                root.path().join("bin").join(name),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        }
        let env = world(root.path());
        let version = pin.version.clone();
        let installs = |package: Option<String>, cli: bool| {
            Scripted(move |argv: &[&str], call: &Call| {
                assert!(argv[0].ends_with("/bin/npm"), "{argv:?}");
                let overlord_core::exec::CallEnv::Add(vars) = &call.env;
                assert!(vars["PATH"].starts_with(&format!(
                    "{}:",
                    Path::new(argv[0]).parent().unwrap().display()
                )));
                let work = call.cwd.clone().unwrap();
                let package_dir = work.join("node_modules/lavish-axi");
                std::fs::create_dir_all(package_dir.join("dist")).unwrap();
                if let Some(package) = &package {
                    std::fs::write(package_dir.join("package.json"), package).unwrap();
                }
                if cli {
                    std::fs::write(package_dir.join("dist/cli.mjs"), "#!/usr/bin/env node\n")
                        .unwrap();
                }
                Ran::ok("")
            })
        };
        let tools = root.path().join(format!("tools/lavish-axi-{version}"));
        let err = install(pin, &env, &installs(None, true)).unwrap_err();
        assert!(err.starts_with("installed package.json: "), "{err}");
        let err = install(pin, &env, &installs(Some("{".to_owned()), true)).unwrap_err();
        assert!(err.starts_with("installed package.json: "), "{err}");
        let err = install(pin, &env, &installs(Some("{}".to_owned()), true)).unwrap_err();
        assert_eq!(
            err,
            format!("npm ci: the lockfile holds lavish-axi none, pins.lock says {version}")
        );
        let right = format!(r#"{{"version":"{version}"}}"#);
        let err = install(pin, &env, &installs(Some(right), false)).unwrap_err();
        assert!(err.starts_with("npm ci: lavish-axi holds no "), "{err}");
        assert!(!tools.exists());
    }

    #[test]
    fn a_binary_whose_download_unpack_or_contents_fail_installs_nothing() {
        let root = tempfile::tempdir().unwrap();
        let env = world(root.path());
        let sum = "a".repeat(64);
        let lock = |source: &str, extra: &str| {
            read(&format!("binary jq 1.8.2 {sum} {source} {extra}\n"))
                .unwrap()
                .remove(0)
        };
        let curl_fails = FakeExec::new().on("curl", Ran::code(22).with_err("curl: (22) 404\n"));
        let err = install(&lock("https://x/jq-{version}", ""), &env, &curl_fails).unwrap_err();
        assert_eq!(err, "download: exit 22 curl: (22) 404");
        assert_eq!(
            curl_fails.calls()[0].argv[..3],
            ["curl", "-fsSL", "-o"],
            "a plain URL is fetched with curl"
        );
        // The download lands, the sum is right, and the archive is unpacked by the tool its extension names.
        let unpacking = |tool: &'static str, makes: Option<&'static str>| {
            Scripted(move |argv: &[&str], _: &Call| match argv {
                ["curl", .., file, _url] => {
                    std::fs::write(file, "x").unwrap();
                    Ran::ok("")
                }
                ["shasum", ..] => Ran::ok(format!("{}  f\n", "a".repeat(64))),
                [name, .., unpacked] if *name == tool => {
                    if let Some(bin) = makes {
                        let target = Path::new(unpacked).join(bin);
                        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
                        std::fs::write(target, "bin").unwrap();
                    }
                    Ran::ok("")
                }
                other => Ran::code(127).with_err(format!("unscripted {other:?}")),
            })
        };
        let err = install(
            &lock("https://x/jq.zip", ""),
            &env,
            &unpacking("unzip", Some("other")),
        )
        .unwrap_err();
        assert_eq!(err, "unpack: https://x/jq.zip holds no jq");
        let err = install(
            &lock("https://x/jq.tgz", "bin=pkg/jq"),
            &env,
            &unpacking("tar", None),
        )
        .unwrap_err();
        assert_eq!(err, "unpack: https://x/jq.tgz holds no pkg/jq");
        let failing = FakeExec::new()
            .on("curl", Ran::ok(""))
            .on("shasum", Ran::ok(format!("{sum}  f\n")))
            .on("tar", Ran::code(2).with_err("tar: bad archive\n"));
        let err = install(&lock("https://x/jq.tar.gz", ""), &env, &failing).unwrap_err();
        assert_eq!(err, "untar: exit 2 tar: bad archive");
        let none = read("binary jq 1.8.2 - https://x/jq checksums=SUMS\n")
            .unwrap()
            .remove(0);
        let err = install(&none, &env, &unpacking("none", None)).unwrap_err();
        assert_eq!(err, "jq has no sha256 in pins.lock");
        assert!(!root.path().join("tools/jq-1.8.2").exists());
        assert!(!root.path().join("bin/jq").exists());
    }

    #[test]
    fn a_gh_download_no_account_can_read_is_refused_naming_the_url() {
        let root = tempfile::tempdir().unwrap();
        let env = world(root.path()).with(overlord_core::state::TEST_MARK, "1");
        let pin = read(&format!(
            "binary vigie 0.1.0 {} gh:Les-Sherpas/vigie@v{{version}}/vigie.tar.gz\n",
            "a".repeat(64)
        ))
        .unwrap()
        .remove(0);
        let exec = FakeExec::new().on("gh auth status", Ran::code(1));
        let err = install(&pin, &env, &exec).unwrap_err();
        assert!(
            err.starts_with("download gh:Les-Sherpas/vigie@v0.1.0/vigie.tar.gz: "),
            "{err}"
        );
    }
}
