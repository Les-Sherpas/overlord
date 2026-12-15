//! The native runtime's layout and its install from a release tarball. A release (`packaging/release/build.sh`)
//! becomes `<root>/versions/<X.Y.Z>`: the release `overlord` binary, the built web bundle, `packaging/macos`,
//! `packaging/pins.lock` and `version.json`, exactly as the tarball holds it. `overlord upgrade --apply`
//! installs one before it flips `current`; `overlord upgrade --install` installs one alone (`packaging/macos/install`).
//! A failed step leaves `current` and every existing version as they were.
//!
//! Layout under `<root>` (`~/.local/share/overlord`): `bun-<version>/bun`, `versions/<X.Y.Z>/` (with `bin/overlord`
//! and `.bun`, a link to the bun its own `pins.lock` pins), `current -> versions/<X.Y.Z>`, `bin/{overlord,bun}` (links
//! through `current`, so a flip of `current` moves them all at once). A `versions/<sha>` an install from before
//! releases built stays valid as `previous`.
//!
//! The daemon is the tree binary's `overlord daemon`. Bun stays for what is still JavaScript: each tree's `.bun` is
//! the bun its release pins, and the web bundle is built with it.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use overlord_core::exec::Call;
use overlord_core::version::{SemVer, read_pin};
use overlord_core::{Env, Error, Exec};
use sha2::{Digest as _, Sha256};

use super::release::{digest_of, tarball_name};

/// How long one step may take (`upgrade.step-timeout-seconds`, `overlordd.json`): a bun download on a cold cache takes
/// minutes, and the upgrade job runs with the daemon's own environment.
pub fn step_timeout(env: &Env) -> Duration {
    let default = crate::config::daemon::UPGRADE_STEP_TIMEOUT_DEFAULT;
    let seconds = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::UPGRADE_STEP_TIMEOUT,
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

const TAIL_LINES: usize = 20;
/// A version's own bun: `versions/<sha>/.bun`, the link `bin/bun` reaches through `current`.
pub const TREE_BUN: &str = ".bun";

/// What a step ran: its exit code and its output, stdout and stderr together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub code: i32,
    pub out: String,
}

/// One build or launchctl command through `exec`, its output joined as TS's runner joined it.
pub async fn step(
    exec: &dyn Exec,
    argv: &[&str],
    cwd: Option<&Path>,
    env: &[(&str, &str)],
    timeout: Duration,
) -> Ran {
    let mut call = Call::new(argv.iter().copied()).timeout(timeout);
    if let Some(dir) = cwd {
        call = call.cwd(dir);
    }
    for (name, value) in env {
        call = call.env_add(name, *value);
    }
    let ran = exec.run_async(&call).await;
    Ran {
        code: ran.code,
        out: format!("{}{}", ran.out, ran.err),
    }
}

fn fs_err(e: std::io::Error) -> Error {
    Error::internal(e)
}

/// The bun row of `pins.lock`, as `ensure_bun` takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub name: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
}

/// The bun row of a `pins.lock`'s text.
pub fn bun_pin_from_lock(text: &str) -> Result<Tool, Error> {
    let pins = crate::tool_pins::read(text)?;
    let bun = pins
        .iter()
        .find(|p| p.kind == crate::tool_pins::Kind::Binary && p.name == "bun")
        .ok_or_else(|| Error::refused("pins.lock has no bun row"))?;
    Ok(Tool {
        name: bun.name.clone(),
        version: bun.version.clone(),
        url: bun.url(),
        sha256: bun.checksum.clone().unwrap_or_default(),
    })
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.trim().lines().collect();
    lines
        .get(lines.len().saturating_sub(n)..)
        .unwrap_or_default()
        .join("\n")
}

/// Run one command of `name`; a non-zero exit refuses with the step's name and the command's last lines.
pub(crate) async fn run_step_or_refuse(
    exec: &dyn Exec,
    name: &str,
    argv: &[&str],
    cwd: Option<&Path>,
    env: &[(&str, &str)],
    timeout: Duration,
) -> Result<String, Error> {
    let ran = step(exec, argv, cwd, env, timeout).await;
    if ran.code != 0 {
        let last = last_lines(&ran.out, TAIL_LINES);
        let said = if last.is_empty() {
            format!(
                "{} exited {}",
                argv.first().copied().unwrap_or_default(),
                ran.code
            )
        } else {
            last
        };
        return Err(Error::refused(format!("{name}: {said}")));
    }
    Ok(ran.out)
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// `basename(url, ".zip")`.
fn zip_stem(url: &str) -> &str {
    let base = url.rsplit('/').next().unwrap_or(url);
    base.strip_suffix(".zip").unwrap_or(base)
}

/// Step 2. `<root>/bun-<version>/bun` from the lock's row, sha256-checked; kept when present. The archive holds one
/// top-level directory named after it (`bun-darwin-aarch64/bun`).
pub async fn ensure_bun(
    root: &Path,
    tool: &Tool,
    exec: &dyn Exec,
    timeout: Duration,
) -> Result<PathBuf, Error> {
    let dir = root.join(format!("bun-{}", tool.version));
    let target = dir.join("bun");
    if target.exists() {
        return Ok(target);
    }
    let download = tempfile::Builder::new()
        .prefix("overlord-bun-")
        .tempdir()
        .map_err(fs_err)?;
    let zip = download.path().join("bun.zip");
    let zip_s = path_str(&zip);
    run_step_or_refuse(
        exec,
        "download",
        &["curl", "-fsSL", "-o", &zip_s, &tool.url],
        None,
        &[],
        timeout,
    )
    .await?;
    let summed = run_step_or_refuse(
        exec,
        "sha256",
        &["shasum", "-a", "256", &zip_s],
        None,
        &[],
        timeout,
    )
    .await?;
    let sum = summed.split_whitespace().next();
    if sum != Some(tool.sha256.as_str()) {
        return Err(Error::refused(format!(
            "sha256: {} is {}, pins.lock says {}",
            tool.url,
            sum.unwrap_or("unreadable"),
            tool.sha256
        )));
    }
    let into = path_str(download.path());
    run_step_or_refuse(
        exec,
        "unzip",
        &["unzip", "-q", "-o", &zip_s, "-d", &into],
        None,
        &[],
        timeout,
    )
    .await?;
    let stem = zip_stem(&tool.url);
    let unpacked = download.path().join(stem).join("bun");
    if !unpacked.exists() {
        let base = tool.url.rsplit('/').next().unwrap_or(&tool.url);
        return Err(Error::refused(format!("unzip: {base} holds no {stem}/bun")));
    }
    std::fs::create_dir_all(&dir).map_err(fs_err)?;
    // Copy, then rename within the root: the temp dir may sit on another volume, and a reader never sees half a bun.
    let tmp = dir.join("bun.tmp");
    std::fs::copy(&unpacked, &tmp).map_err(fs_err)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(fs_err)?;
    std::fs::rename(&tmp, &target).map_err(fs_err)?;
    Ok(target)
}

/// Where a tree keeps its pins.
pub const PINS_LOCK: &str = "packaging/pins.lock";

/// What `bin/overlord` links to through `current`: the tree's release binary.
pub const TREE_OVERLORD: &str = "bin/overlord";

/// A version directory's name: a release version, or a 40-hex commit (a build from before releases).
pub fn is_version_dir(name: &str) -> bool {
    SemVer::parse(name).is_some() || crate::sha::is_sha40(name)
}

/// The tree's own CLI starts and answers, reading the tree as its install.
pub async fn smoke(dir: &Path, exec: &dyn Exec, timeout: Duration) -> Result<(), Error> {
    let dir_s = path_str(dir);
    let env = [("OVERLORD_INSTALL_DIR", dir_s.as_str())];
    let bin = path_str(&dir.join(TREE_OVERLORD));
    run_step_or_refuse(
        exec,
        "smoke",
        &[&bin, "version", "--no-fetch"],
        None,
        &env,
        timeout,
    )
    .await?;
    Ok(())
}

/// A link at `path` to `target`, replaced in one rename: a reader sees the old link or the new, never none.
pub fn swap_link(path: &Path, target: &str) -> Result<(), Error> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(target, &tmp).map_err(fs_err)?;
    std::fs::rename(&tmp, path).map_err(fs_err)
}

/// The links an install leaves: `bin/` through `current`, and on `activate` `current` itself at `versions/<name>`,
/// with `previous` at the version it named before (a first install has none).
pub fn place_links(root: &Path, name: &str, activate: bool) -> Result<(), Error> {
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).map_err(fs_err)?;
    swap_link(
        &bin.join("overlord"),
        &format!("../current/{TREE_OVERLORD}"),
    )?;
    swap_link(&bin.join("bun"), &format!("../current/{TREE_BUN}"))?;
    if activate {
        let current = root.join("current");
        let target = format!("versions/{name}");
        if let Ok(was) = std::fs::read_link(&current)
            && was != Path::new(&target)
        {
            swap_link(&root.join("previous"), &path_str(&was))?;
        }
        swap_link(&current, &target)?;
    }
    Ok(())
}

/// The tree this binary runs from: the nearest ancestor of the executable holding `packaging/macos`. A binary
/// outside any tree (a `cargo install`) has none.
pub fn running_tree() -> Option<PathBuf> {
    let exe = overlord_core::version::installed_exe(&std::env::current_exe().ok()?)
        .canonicalize()
        .ok()?;
    exe.ancestors()
        .find(|dir| dir.join("packaging/macos").is_dir())
        .map(Path::to_path_buf)
}

/// The running tree's `packaging/pins.lock`: the fallback for a tree that carries none.
pub fn pins_lock() -> Option<PathBuf> {
    running_tree().map(|t| t.join(PINS_LOCK))
}

/// The bun row of `tree`'s own `pins.lock`, else of `fallback`'s: a version runs on the bun its release pins.
fn tree_bun(tree: &Path, fallback: Option<&Path>) -> Result<Tool, Error> {
    let own = tree.join(PINS_LOCK);
    let lock = if own.exists() {
        own
    } else {
        fallback.map(Path::to_path_buf).ok_or_else(|| {
            Error::refused(format!(
                "{} has no packaging/pins.lock, and this overlord runs from no tree that has one",
                tree.display()
            ))
        })?
    };
    let text = std::fs::read_to_string(&lock).map_err(fs_err)?;
    bun_pin_from_lock(&text)
        .map_err(|e| Error::refused(format!("{}: {}", lock.display(), e.message())))
}

/// `tree/.bun` → `<root>/bun-<version>/bun`, relative, so it reads the same from `versions/<v>` and its `.tmp`.
fn link_bun(tree: &Path, tool: &Tool) -> Result<(), Error> {
    swap_link(
        &tree.join(TREE_BUN),
        &format!("../../bun-{}/bun", tool.version),
    )
}

/// The version a release tarball's file name carries (`overlord-X.Y.Z-darwin-arm64.tar.gz`).
pub fn version_of_tarball(tarball: &Path) -> Result<SemVer, Error> {
    let name = tarball
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    name.strip_prefix("overlord-")
        .and_then(|rest| rest.strip_suffix("-darwin-arm64.tar.gz"))
        .and_then(SemVer::parse)
        .filter(|v| tarball_name(*v) == name)
        .ok_or_else(|| {
            Error::refused(format!(
                "{name} is not a release tarball (overlord-X.Y.Z-darwin-arm64.tar.gz)"
            ))
        })
}

/// The file's sha256, lowercase hex.
fn sha256_of(file: &Path) -> Result<String, Error> {
    use std::io::Read as _;
    let mut hash = Sha256::new();
    let mut f = std::fs::File::open(file).map_err(fs_err)?;
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(fs_err)?;
        if n == 0 {
            break;
        }
        hash.update(buf.get(..n).unwrap_or_default());
    }
    Ok(crate::digest::hex(&hash.finalize()))
}

/// The tarball's digest is the one `sums` lists for its name.
pub fn verify(tarball: &Path, sums: &Path) -> Result<(), Error> {
    let name = tarball
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let text = std::fs::read_to_string(sums).map_err(fs_err)?;
    let want = digest_of(&name, &text)
        .ok_or_else(|| Error::refused(format!("{} lists no {name}", sums.display())))?;
    let got = sha256_of(tarball)?;
    if got != want {
        return Err(Error::refused(format!(
            "sha256: {name} is {got}, {} says {want}",
            sums.display()
        )));
    }
    Ok(())
}

/// The release's tree, unpacked from `tarball` into `into` (`overlord-X.Y.Z/` inside it), modes and links kept.
pub(crate) fn unpack(tarball: &Path, into: &Path) -> Result<(), Error> {
    let file = std::fs::File::open(tarball).map_err(fs_err)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    archive.set_preserve_permissions(true);
    archive.set_overwrite(true);
    archive
        .unpack(into)
        .map_err(|e| Error::refused(format!("unpack {}: {e}", tarball.display())))
}

/// The version a tree's `version.json` names must be `version`: a tarball renamed, or built under another number,
/// never installs under the wrong one.
pub(crate) fn check_tree(tree: &Path, version: SemVer) -> Result<Option<String>, Error> {
    let pin = read_pin(&tree.join("version.json"));
    let want = version.to_string();
    if pin.version.as_deref() != Some(want.as_str()) {
        return Err(Error::refused(format!(
            "{} names version {}, not {want}",
            tree.join("version.json").display(),
            pin.version.as_deref().unwrap_or("none")
        )));
    }
    Ok(pin.commit)
}

/// What one install is given.
#[derive(Debug, Clone, Copy)]
pub struct InstallOptions<'a> {
    /// The daemon's environment: `upgrade.step-timeout-seconds` comes from `overlordd.json`, which only it finds.
    pub env: &'a Env,
    pub root: &'a Path,
    pub tarball: &'a Path,
    pub sums: &'a Path,
    /// Point `current` at the new version (and `previous` at the one it named): a first install, or the installer's
    /// cutover. `overlord upgrade --apply` flips `current` itself, behind its health check.
    pub activate: bool,
    pub exec: &'a dyn Exec,
    /// The `pins.lock` for a tree that carries none; the running tree's by default.
    pub lock: Option<&'a Path>,
}

/// What an install left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    /// The commit the tree's `version.json` names.
    pub commit: Option<String>,
    pub path: PathBuf,
    pub bun: PathBuf,
    /// False when `versions/<X.Y.Z>` was already there: nothing was unpacked.
    pub unpacked: bool,
    pub activated: bool,
}

/// The verified tarball unpacked into `extract`; its `overlord-<X.Y.Z>` tree moved to `tmp`, checked against `version`,
/// given its bun and smoked, then renamed to `path`: its commit and bun. The caller removes what a refusal leaves.
async fn place(
    opts: &InstallOptions<'_>,
    version: SemVer,
    extract: &Path,
    tmp: &Path,
    path: &Path,
    fallback: Option<&Path>,
) -> Result<(Option<String>, PathBuf), Error> {
    unpack(opts.tarball, extract)?;
    let inner = extract.join(format!("overlord-{version}"));
    if !inner.join("version.json").exists() {
        return Err(Error::refused(format!(
            "{} holds no overlord-{version}/version.json",
            opts.tarball.display()
        )));
    }
    std::fs::rename(&inner, tmp).map_err(fs_err)?;
    let (commit, bun) = ready_tree(opts, tmp, version, fallback).await?;
    smoke(tmp, opts.exec, step_timeout(opts.env)).await?;
    std::fs::rename(tmp, path).map_err(fs_err)?;
    Ok((commit, bun))
}

/// The tree at `dir` checked against `version` and given its bun: its commit and bun.
async fn ready_tree(
    opts: &InstallOptions<'_>,
    dir: &Path,
    version: SemVer,
    fallback: Option<&Path>,
) -> Result<(Option<String>, PathBuf), Error> {
    let commit = check_tree(dir, version)?;
    let tool = tree_bun(dir, fallback)?;
    let bun = ensure_bun(opts.root, &tool, opts.exec, step_timeout(opts.env)).await?;
    link_bun(dir, &tool)?;
    Ok((commit, bun))
}

/// Verify the tarball against `SHA256SUMS`, unpack it into `versions/<X.Y.Z>.tmp`, check its `version.json` names
/// that version, link its bun, smoke its binary, then rename it into place. Refused at any step: the `.tmp` is gone,
/// everything else untouched. A version already in place is checked and kept, never unpacked again.
pub async fn install_release(opts: InstallOptions<'_>) -> Result<Installed, Error> {
    let version = version_of_tarball(opts.tarball)?;
    let name = version.to_string();
    let versions = opts.root.join("versions");
    let path = versions.join(&name);
    let tools = pins_lock();
    let fallback = opts.lock.or(tools.as_deref());
    let unpacked = !path.exists();
    let (commit, bun) = if unpacked {
        verify(opts.tarball, opts.sums)?;
        let tmp = versions.join(format!("{name}.tmp"));
        let extract = versions.join(format!(".{name}.unpack"));
        for stale in [&tmp, &extract] {
            let _ = std::fs::remove_dir_all(stale);
        }
        std::fs::create_dir_all(&extract).map_err(fs_err)?;
        let placed = place(&opts, version, &extract, &tmp, &path, fallback).await;
        let _ = std::fs::remove_dir_all(&extract);
        if placed.is_err() {
            let _ = std::fs::remove_dir_all(&tmp);
        }
        placed?
    } else {
        ready_tree(&opts, &path, version, fallback).await?
    };
    place_links(opts.root, &name, opts.activate)?;
    Ok(Installed {
        version: name,
        commit,
        path,
        bun,
        unpacked,
        activated: opts.activate,
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::sync::Mutex;

    use overlord_core::exec::{FakeExec, Ran};

    use super::*;

    const SUM: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn reads_the_bun_row_of_pins_lock_and_refuses_a_lock_without_one() {
        let tool = bun_pin_from_lock(&format!(
            "# c\n\nbinary bun 1.4.4 {SUM} https://x/bun-v{{version}}/bun-darwin-aarch64.zip bin=bun\n"
        ))
        .unwrap();
        assert_eq!(tool.version, "1.4.4");
        assert_eq!(tool.url, "https://x/bun-v1.4.4/bun-darwin-aarch64.zip");
        assert_eq!(zip_stem(&tool.url), "bun-darwin-aarch64");
        let err =
            bun_pin_from_lock(&format!("binary just 1.0.0 {SUM} https://x/just\n")).unwrap_err();
        assert!(err.message().contains("has no bun row"));
    }

    /// bun's download as the Mac's tools answer it: curl writes the archive, shasum sums it as `sum`, unzip leaves
    /// `bun-darwin-aarch64/bun`; `fail` names the one program that exits 1 instead.
    #[derive(Debug)]
    struct Toolchain {
        sum: &'static str,
        fail: Option<&'static str>,
        ran: Mutex<Vec<String>>,
    }

    impl Toolchain {
        fn new(sum: &'static str, fail: Option<&'static str>) -> Toolchain {
            Toolchain {
                sum,
                fail,
                ran: Mutex::new(Vec::new()),
            }
        }

        fn programs(&self) -> Vec<String> {
            self.ran.lock().unwrap().clone()
        }
    }

    impl Exec for Toolchain {
        fn run(&self, call: &Call) -> Ran {
            let program = call.argv[0].clone();
            self.ran.lock().unwrap().push(program.clone());
            if self.fail == Some(program.as_str()) {
                return Ran::code(1).with_err(format!("{program} failed\n"));
            }
            match program.as_str() {
                // curl -fsSL -o <zip> <url>
                "curl" => std::fs::write(&call.argv[3], "zip").unwrap(),
                // shasum -a 256 <zip>
                "shasum" => return Ran::ok(format!("{}  {}\n", self.sum, call.argv[3])),
                // unzip -q -o <zip> -d <into>
                "unzip" => {
                    let into = Path::new(&call.argv[5]).join("bun-darwin-aarch64");
                    std::fs::create_dir_all(&into).unwrap();
                    std::fs::write(into.join("bun"), "bun").unwrap();
                }
                _ => {}
            }
            Ran::ok("")
        }

        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    fn bun_tool() -> Tool {
        Tool {
            name: "bun".to_owned(),
            version: "1.4.4".to_owned(),
            url: "https://x/bun-darwin-aarch64.zip".to_owned(),
            sha256: SUM.to_owned(),
        }
    }

    #[tokio::test]
    async fn ensure_bun_places_a_download_whose_sum_matches_the_lock() {
        let root = tempfile::tempdir().unwrap();
        let tools = Toolchain::new(SUM, None);
        let bun = ensure_bun(
            root.path(),
            &bun_tool(),
            &tools,
            step_timeout(&Env::empty()),
        )
        .await
        .unwrap();
        assert_eq!(bun, root.path().join("bun-1.4.4/bun"));
        assert_eq!(std::fs::read_to_string(&bun).unwrap(), "bun");
        assert_eq!(
            std::fs::metadata(&bun).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(tools.programs(), ["curl", "shasum", "unzip"]);
        // Present, it is kept: nothing is downloaded again.
        let again = Toolchain::new(SUM, None);
        assert_eq!(
            ensure_bun(
                root.path(),
                &bun_tool(),
                &again,
                step_timeout(&Env::empty())
            )
            .await
            .unwrap(),
            bun
        );
        assert_eq!(again.programs(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn ensure_bun_refuses_a_download_whose_sum_differs_and_places_nothing() {
        let root = tempfile::tempdir().unwrap();
        let tools = Toolchain::new("bad", None);
        let err = ensure_bun(
            root.path(),
            &bun_tool(),
            &tools,
            step_timeout(&Env::empty()),
        )
        .await
        .unwrap_err();
        assert_eq!(
            err.message(),
            format!("sha256: https://x/bun-darwin-aarch64.zip is bad, pins.lock says {SUM}")
        );
        assert_eq!(tools.programs(), ["curl", "shasum"]);
        assert!(!root.path().join("bun-1.4.4").exists());
    }

    #[tokio::test]
    async fn ensure_bun_names_the_step_that_failed() {
        for (program, said) in [
            ("curl", "download: curl failed"),
            ("shasum", "sha256: shasum failed"),
            ("unzip", "unzip: unzip failed"),
        ] {
            let root = tempfile::tempdir().unwrap();
            let err = ensure_bun(
                root.path(),
                &bun_tool(),
                &Toolchain::new(SUM, Some(program)),
                step_timeout(&Env::empty()),
            )
            .await
            .unwrap_err();
            assert_eq!(err.message(), said);
            assert!(!root.path().join("bun-1.4.4").exists());
        }
    }

    /// A release tarball of `version` whose `version.json` names `stamped`, and its `SHA256SUMS`, under `dir`.
    fn release(dir: &Path, version: &str, stamped: &str) -> (PathBuf, PathBuf) {
        let src = dir.join("src").join(format!("overlord-{version}"));
        std::fs::create_dir_all(src.join("packaging")).unwrap();
        std::fs::create_dir_all(src.join("bin")).unwrap();
        std::fs::write(
            src.join("version.json"),
            format!(
                r#"{{"version":"{stamped}","tag":"v{stamped}","commit":"{}"}}"#,
                "c".repeat(40)
            ),
        )
        .unwrap();
        std::fs::write(
            src.join("packaging/pins.lock"),
            format!("binary bun 1.4.4 {SUM} https://x/bun-darwin-aarch64.zip\n"),
        )
        .unwrap();
        std::fs::write(src.join("bin/overlord"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(
            src.join("bin/overlord"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        pack(dir, version, &src)
    }

    /// `src` as the release tarball of `version` (its tree `overlord-<version>`), and its `SHA256SUMS`, under `dir`.
    fn pack(dir: &Path, version: &str, src: &Path) -> (PathBuf, PathBuf) {
        let tarball = dir.join(format!("overlord-{version}-darwin-arm64.tar.gz"));
        let file = std::fs::File::create(&tarball).unwrap();
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            file,
            flate2::Compression::fast(),
        ));
        tar.append_dir_all(format!("overlord-{version}"), src)
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        let sums = dir.join("SHA256SUMS");
        std::fs::write(
            &sums,
            format!(
                "{}  {}\n",
                sha256_of(&tarball).unwrap(),
                tarball.file_name().unwrap().to_string_lossy()
            ),
        )
        .unwrap();
        (tarball, sums)
    }

    fn root_with_bun() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("bun-1.4.4")).unwrap();
        std::fs::write(root.path().join("bun-1.4.4/bun"), "").unwrap();
        root
    }

    #[tokio::test]
    async fn installs_a_verified_release_under_its_version_and_activates_it_keeping_previous() {
        let dir = tempfile::tempdir().unwrap();
        let root = root_with_bun();
        std::fs::create_dir_all(root.path().join("versions").join("a".repeat(40))).unwrap();
        std::os::unix::fs::symlink(
            format!("versions/{}", "a".repeat(40)),
            root.path().join("current"),
        )
        .unwrap();
        let (tarball, sums) = release(dir.path(), "0.4.0", "0.4.0");
        let exec = FakeExec::new().otherwise(Ran::ok(""));
        let done = install_release(InstallOptions {
            env: &Env::empty(),
            root: root.path(),
            tarball: &tarball,
            sums: &sums,
            activate: true,
            exec: &exec,
            lock: None,
        })
        .await
        .unwrap();
        assert_eq!(done.version, "0.4.0");
        assert_eq!(done.commit, Some("c".repeat(40)));
        assert!(done.unpacked);
        let tree = root.path().join("versions/0.4.0");
        assert!(
            tree.join("bin/overlord")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o111
                != 0
        );
        assert_eq!(
            std::fs::read_link(tree.join(".bun")).unwrap(),
            Path::new("../../bun-1.4.4/bun")
        );
        assert_eq!(
            std::fs::read_link(root.path().join("current")).unwrap(),
            Path::new("versions/0.4.0")
        );
        assert_eq!(
            std::fs::read_link(root.path().join("previous")).unwrap(),
            PathBuf::from(format!("versions/{}", "a".repeat(40)))
        );
        // The smoke ran the tree's own binary.
        assert!(
            exec.calls()
                .iter()
                .any(|c| c.argv[0].ends_with("versions/0.4.0.tmp/bin/overlord"))
        );
    }

    #[tokio::test]
    async fn refuses_a_bad_digest_or_a_tree_stamped_with_another_version_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = root_with_bun();
        let exec = FakeExec::new().otherwise(Ran::ok(""));
        let (tarball, sums) = release(dir.path(), "0.4.0", "0.3.9");
        let err = install_release(InstallOptions {
            env: &Env::empty(),
            root: root.path(),
            tarball: &tarball,
            sums: &sums,
            activate: false,
            exec: &exec,
            lock: None,
        })
        .await
        .unwrap_err();
        assert!(
            err.message().contains("names version 0.3.9, not 0.4.0"),
            "{}",
            err.message()
        );
        std::fs::write(
            &sums,
            format!("{}  overlord-0.4.0-darwin-arm64.tar.gz\n", "0".repeat(64)),
        )
        .unwrap();
        let err = install_release(InstallOptions {
            env: &Env::empty(),
            root: root.path(),
            tarball: &tarball,
            sums: &sums,
            activate: false,
            exec: &exec,
            lock: None,
        })
        .await
        .unwrap_err();
        assert!(err.message().starts_with("sha256: "), "{}", err.message());
        let left: Vec<_> = std::fs::read_dir(root.path().join("versions"))
            .unwrap()
            .collect();
        assert!(left.is_empty(), "{left:?}");
        assert!(!root.path().join("current").exists());
    }

    #[tokio::test]
    async fn installing_a_version_already_in_place_unpacks_nothing_and_keeps_its_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = root_with_bun();
        let (tarball, sums) = release(dir.path(), "0.4.0", "0.4.0");
        let (once, again_exec) = (
            FakeExec::new().otherwise(Ran::ok("")),
            FakeExec::new().otherwise(Ran::ok("")),
        );
        let empty = Env::empty();
        let options = |exec| InstallOptions {
            env: &empty,
            root: root.path(),
            tarball: &tarball,
            sums: &sums,
            activate: true,
            exec,
            lock: None,
        };
        let first = install_release(options(&once)).await.unwrap();
        assert!(first.unpacked);
        let again = install_release(options(&again_exec)).await.unwrap();
        assert_eq!(
            again,
            Installed {
                unpacked: false,
                ..first
            }
        );
        assert!(
            again_exec
                .calls()
                .iter()
                .all(|c| !c.argv[0].ends_with("bin/overlord"))
        );
        let tree = root.path().join("versions/0.4.0");
        assert_eq!(
            std::fs::read_link(tree.join(".bun")).unwrap(),
            Path::new("../../bun-1.4.4/bun")
        );
        assert_eq!(
            std::fs::read_link(root.path().join("current")).unwrap(),
            Path::new("versions/0.4.0")
        );
    }

    #[tokio::test]
    async fn refuses_a_tarball_without_its_version_json_and_leaves_no_staging_behind() {
        let dir = tempfile::tempdir().unwrap();
        let root = root_with_bun();
        let src = dir.path().join("bare");
        std::fs::create_dir_all(src.join("bin")).unwrap();
        std::fs::write(src.join("bin/overlord"), "#!/bin/sh\n").unwrap();
        let (tarball, sums) = pack(dir.path(), "0.4.0", &src);
        let err = install_release(InstallOptions {
            env: &Env::empty(),
            root: root.path(),
            tarball: &tarball,
            sums: &sums,
            activate: true,
            exec: &FakeExec::new().otherwise(Ran::ok("")),
            lock: None,
        })
        .await
        .unwrap_err();
        assert_eq!(
            err.message(),
            format!("{} holds no overlord-0.4.0/version.json", tarball.display())
        );
        let left: Vec<_> = std::fs::read_dir(root.path().join("versions"))
            .unwrap()
            .collect();
        assert!(left.is_empty(), "{left:?}");
        assert!(!root.path().join("current").exists());
    }

    #[test]
    fn a_tarball_name_carries_its_version() {
        assert_eq!(
            version_of_tarball(Path::new("/d/overlord-0.10.2-darwin-arm64.tar.gz"))
                .unwrap()
                .to_string(),
            "0.10.2"
        );
        assert!(version_of_tarball(Path::new("/d/overlord-main-darwin-arm64.tar.gz")).is_err());
        assert!(
            is_version_dir("0.4.0")
                && is_version_dir(&"a".repeat(40))
                && !is_version_dir("0.4.0.tmp")
        );
    }
}
