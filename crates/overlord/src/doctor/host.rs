//! `overlord doctor --host`: whether this Mac has every tool of `packaging/pins.lock` at its pinned version, what
//! installs each one that is missing, too old or another version (`--fix`), and whether the provider answers. A hard
//! tool (`need=hard`) that is missing or older than its minimum fails the check: the installer runs it. A tool only
//! one feature needs, and a version that differs from the pin but passes the minimum, are reported and never fail it.
//! A fresh install has no provider until the setup page's check says how to add one. omp (≥ its minimum) is one of the
//! hard tools: every session runs on it.
//! Every probe goes through [`HostDeps`], so a test never reads the host.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use overlord_core::Env;
use overlord_core::exec::{Call, Exec};
use overlord_core::version::overlord_root;
use regex::Regex;

use crate::mimic::Gateway;
use crate::tool_pins::{self, Kind, Pin};

/// Where the Docker image gets one program the runtime execs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provided {
    /// The base image itself (`debian:<release>-slim`).
    Base,
    /// The runtime stage's `apt-get install` line, by package name.
    Apt(&'static str),
}

/// One program overlordd itself execs at runtime, the feature that needs it, and where the Docker image gets it.
///
/// These are the programs with no `packaging/pins.lock` row: a row is probed and installed by its own machinery, and
/// `warn_off_pin` already covers it. Nothing covered these, so nothing noticed when the image shipped without
/// `rsync`: every off-host backup died at exec with 127, three hours in, and only the backup's own alert said so.
///
/// The audit behind the list -- every `Call`/`Command` on a path the daemon runs, against the image:
/// - backup: `rsync`, `ssh`, `sh`, `tar` (unpack), `shasum`/`sha256sum`, `rm`/`ls` (remote, over ssh);
/// - `run_process`, services and jobs: `sh -c`, and whatever the user's own command names;
/// - installer and upgrade: `curl`, `shasum`, `tar`, `gh` (a pin), `unzip` for a `.zip` pin (macOS assets only: the
///   Linux image takes its tools from the tools stage, so no Linux path execs it);
/// - sessions, catalog and lavish: `omp`, `bun`, `node`, `git`, `just` (pins);
/// - swarm, merge and secrets: `git`, `gh` (pins), `sops` (a pin; it carries its own age);
/// - doctor: each pin's own check command, and `pgrep` (procps) and `df` (coreutils), both in the base image.
///
/// Left out as macOS-only, so a Linux container is not warned about them on every start: `open`, `launchctl`, `ditto`.
///
/// [`missing_runtime_programs`] reports and [`warn_missing_programs`] warns about them at start;
/// `tests::pinned_installs::the_docker_runtime_stage_installs_every_package_the_runtime_programs_need` holds the
/// image's apt list to this table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeProgram {
    /// The program on `PATH`.
    pub program: &'static str,
    /// The one feature that needs it: a missing program is that feature's problem, never a hard failure.
    pub need: &'static str,
    /// Where the image gets it.
    pub provided: Provided,
}

/// Every program overlordd execs at runtime that no `pins.lock` row installs, most critical first.
pub const RUNTIME_PROGRAMS: [RuntimeProgram; 7] = [
    // The backup transport: `rsync` to the target, `ssh` for the remote `ls`, `rm` and `sha256sum`.
    RuntimeProgram {
        program: "rsync",
        need: "backup",
        provided: Provided::Apt("rsync"),
    },
    RuntimeProgram {
        program: "ssh",
        need: "backup",
        provided: Provided::Apt("openssh-client"),
    },
    // The `run_process` tool, the services and every job: each command runs as `sh -c`.
    RuntimeProgram {
        program: "sh",
        need: "processes",
        provided: Provided::Base,
    },
    // Unpacking: the backup's own archive and a release's tree go through the `tar` crate, in-process, and a `.zip`
    // pin's through `unzip` (`ensure_bun`, `doctor --host --fix`).
    RuntimeProgram {
        program: "tar",
        need: "install",
        provided: Provided::Base,
    },
    RuntimeProgram {
        program: "unzip",
        need: "upgrade",
        provided: Provided::Apt("unzip"),
    },
    // The release check and a bun download: `curl`, and `shasum -a 256` (perl's, which `git` already depends on).
    RuntimeProgram {
        program: "curl",
        need: "upgrade",
        provided: Provided::Apt("curl"),
    },
    RuntimeProgram {
        program: "shasum",
        need: "upgrade",
        provided: Provided::Apt("perl"),
    },
];

/// A shared library the image must carry for one of its own binaries: the loader's message is `error while loading
/// shared libraries: <library>: cannot open shared object file`, which no `PATH` probe sees. `node` is the one such
/// binary (Debian's `libatomic1`): without it `node --version` exits 127 and lavish, and every `npm ci`, is broken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeLibrary {
    /// The soname the loader looks for.
    pub library: &'static str,
    /// The binary of the image that links it.
    pub needed_by: &'static str,
    /// The Debian package providing it.
    pub package: &'static str,
}

/// Every shared library the image's own binaries link and `debian:<release>-slim` does not carry.
pub const RUNTIME_LIBRARIES: [RuntimeLibrary; 1] = [RuntimeLibrary {
    library: "libatomic.so.1",
    needed_by: "node",
    package: "libatomic1",
}];

/// The programs of [`RUNTIME_PROGRAMS`] that are not on `PATH`, in the table's order.
pub fn missing_runtime_programs(deps: &dyn HostDeps) -> Vec<&'static RuntimeProgram> {
    RUNTIME_PROGRAMS
        .iter()
        .filter(|p| deps.which(p.program).is_none())
        .collect()
}

/// The shared libraries of [`RUNTIME_LIBRARIES`] the loader cannot find: each binary is run with `--version` (a
/// binary that cannot load exits 127 with the loader's message, and one that can, cannot be told apart from a missing
/// library by `which`).
pub fn missing_runtime_libraries(deps: &dyn HostDeps) -> Vec<&'static RuntimeLibrary> {
    RUNTIME_LIBRARIES
        .iter()
        .filter(|lib| {
            deps.which(lib.needed_by).is_some()
                && deps
                    .version(&[lib.needed_by.to_owned(), "--version".to_owned()])
                    .is_none()
        })
        .collect()
}

/// The `runtime:` line of `doctor --host`: `ok`, or every program the runtime execs that is not on `PATH` and every
/// library one of the image's own binaries cannot load, with the feature that needs each.
pub fn render_runtime_programs(
    missing: &[&RuntimeProgram],
    unloadable: &[&RuntimeLibrary],
) -> String {
    if missing.is_empty() && unloadable.is_empty() {
        return "runtime: ok".to_owned();
    }
    let said: Vec<String> = missing
        .iter()
        .map(|p| format!("{} is not on PATH (needed by {})", p.program, p.need))
        .chain(unloadable.iter().map(|lib| {
            format!(
                "{} cannot load ({} needs it; install {})",
                lib.library, lib.needed_by, lib.package
            )
        }))
        .collect();
    format!("runtime: {}", said.join(", "))
}
/// What `doctor_host` asks of the host.
pub trait HostDeps {
    /// The command's path (a bare name is looked up in the runtime's `bin/`, then on `PATH`; an absolute path is
    /// checked as it is), or none.
    fn which(&self, cmd: &str) -> Option<String>;
    /// The link `<root>/bin/<name>` the installer made for an npm package, when it names a file; never looked up on
    /// `PATH`, where another install of the package may be.
    fn linked(&self, name: &str) -> Option<String>;
    /// What the command printed, or none when it could not run.
    fn version(&self, argv: &[String]) -> Option<String>;
    /// The provider check ([`check_provider`]): what answered, or what is wrong.
    fn provider(&self) -> Result<String, String>;
}

/// Where one tool stands against its pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Missing,
    /// Older than the row's minimum.
    TooOld,
    /// Not the pinned version, but at least the minimum.
    Mismatch,
}

impl Status {
    fn word(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Missing => "MISSING",
            Status::TooOld => "TOO OLD",
            Status::Mismatch => "mismatch",
        }
    }
}

/// One tool's line of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRow {
    pub tool: String,
    /// `hard`, or the one feature that needs the tool.
    pub need: String,
    pub found: bool,
    /// The first `x.y.z` in its version output; none when none is there.
    pub version: Option<String>,
    pub pinned: String,
    pub min: String,
    pub status: Status,
    /// The exact command that puts the pinned version in place; none for a tool that is already as pinned.
    pub fix: Option<String>,
    /// Whether `doctor --host --fix` installs it (not the OS's own, not the runtime's bun).
    pub fixable: bool,
}

impl HostRow {
    fn is_hard(&self) -> bool {
        self.need == tool_pins::HARD
    }
}

/// The whole check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostReport {
    /// No hard tool is missing or older than its minimum: the provider, the per-feature tools and a mismatch do not count.
    pub ok: bool,
    pub rows: Vec<HostRow>,
    /// The provider: what answered, or what is wrong.
    pub provider: Result<String, String>,
}

impl HostReport {
    /// Every tool not as pinned: missing, too old or mismatched.
    pub fn off_pin(&self) -> impl Iterator<Item = &HostRow> {
        self.rows.iter().filter(|r| r.status != Status::Ok)
    }
}

/// The rows the doctor checks: what is installed or provided as a program (binaries, apps, toolchains, the OS's own,
/// npm packages), in `pins.lock`'s order. Off macOS, macOS's own parts (`launchctl`) are left out: no other host has them.
fn checked(pins: &[Pin]) -> impl Iterator<Item = &Pin> {
    checked_on(pins, cfg!(target_os = "macos"))
}

/// [`checked`] on a host that is macOS or not.
fn checked_on(pins: &[Pin], macos: bool) -> impl Iterator<Item = &Pin> {
    pins.iter().filter(move |p| {
        matches!(
            p.kind,
            Kind::Binary | Kind::App | Kind::Toolchain | Kind::System | Kind::Npm
        ) && (macos || !p.macos_only())
    })
}

/// TS `Number` of each dot-separated part, missing parts 0.
fn parts(version: &str) -> Vec<f64> {
    version
        .split('.')
        .map(|part| part.parse::<f64>().unwrap_or(f64::NAN))
        .collect()
}

/// True when `version` is at least `min`, over `min`'s parts (TS `Number`s): unlike the pins' `accept=` ranges, a
/// leading `v` is not dropped, and a part that is no number (NaN, TS `a !== b` for everything, itself included) is
/// never equal and never greater, so it makes the version too old.
pub fn at_least(version: &str, min: &str) -> bool {
    tool_pins::parts_at_least(&parts(version), &parts(min), 0.0)
}

/// The first `x.y.z` in what `<cmd> --version` said; none when none is there.
pub fn version_in(said: &str) -> Option<String> {
    SEMVER
        .as_ref()
        .and_then(|re| re.find(said))
        .map(|m| m.as_str().to_owned())
}

static SEMVER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"[0-9]+\.[0-9]+\.[0-9]+").ok());

/// The command that installs `pin` at its pinned version.
fn fix_of(pin: &Pin) -> String {
    match pin.kind {
        _ if pin.runtime_managed() => {
            "installed with the runtime: run packaging/macos/install again".to_owned()
        }
        _ if pin.user_managed() => crate::omp::OMP_INSTALL.to_owned(),
        Kind::System if pin.name == "git" => {
            "xcode-command-line-tools: xcode-select --install".to_owned()
        }
        Kind::System => "part of macOS".to_owned(),
        _ => format!("overlord doctor --host --fix --tool {}", pin.name),
    }
}

/// Probe the tool of `pin`.
fn probe(deps: &dyn HostDeps, pin: &Pin) -> HostRow {
    let program = pin.program();
    let resolved = deps.which(program);
    let located = match pin.kind {
        Kind::Npm => pin.probe().and_then(|p| deps.linked(p)),
        _ => pin.probe().and_then(|p| deps.which(p)),
    };
    let found = if pin.probe().is_some() {
        located.is_some()
    } else {
        resolved.is_some()
    };
    let version = if found {
        let mut argv = pin.check();
        if let (Some(first), Some(path)) = (argv.first_mut(), &resolved) {
            first.clone_from(path);
        }
        if let Some(path) = &located {
            for word in &mut argv {
                if word == "{path}" {
                    word.clone_from(path);
                }
            }
        }
        deps.version(&argv).as_deref().and_then(version_in)
    } else {
        None
    };
    // A version of 0 is a tool the OS ships without one (launchctl): there is nothing to compare.
    let unversioned = pin.version == "0";
    let status = if !found {
        Status::Missing
    } else if unversioned || pin.kind == Kind::System {
        // The OS's own tools are found or not: their version is shown, never held against the pin.
        Status::Ok
    } else {
        match version.as_deref() {
            Some(v) if !at_least(v, pin.min()) => Status::TooOld,
            Some(v) if pin.accepts(v) || pin.user_managed() => Status::Ok,
            _ => Status::Mismatch,
        }
    };
    HostRow {
        tool: pin.name.clone(),
        need: pin.need().to_owned(),
        found,
        version,
        pinned: pin.version.clone(),
        min: pin.min().to_owned(),
        status,
        fix: (status != Status::Ok).then(|| fix_of(pin)),
        fixable: matches!(
            pin.kind,
            Kind::Binary | Kind::App | Kind::Toolchain | Kind::Npm
        ) && !pin.runtime_managed()
            && !pin.user_managed(),
    }
}

/// Probe every tool of `pins`, without the provider.
pub fn check_tools(deps: &dyn HostDeps, pins: &[Pin]) -> Vec<HostRow> {
    checked(pins).map(|pin| probe(deps, pin)).collect()
}

/// What overlordd says at start about each tool off its pin: one warning each, naming what needs it and the command
/// that fixes it. It never refuses to start: a tool only one feature needs is that feature's problem.
pub fn warn_off_pin(env: &Env) {
    let host = SystemHost {
        env: env.clone(),
        exec: Arc::new(overlord_core::exec::RealExec::new(env.clone())),
    };
    for row in check_tools(&host, tool_pins::all()) {
        if row.status == Status::Ok {
            continue;
        }
        let fix = row.fix.as_deref().unwrap_or("");
        let found = row.version.as_deref().unwrap_or("no version");
        let need = if row.is_hard() {
            "a hard requirement".to_owned()
        } else {
            format!("needed by {}", row.need)
        };
        tracing::warn!(
            "overlordd: {} is {} ({need}): found {found}, pinned {}; {fix}",
            row.tool,
            row.status.word(),
            row.pinned
        );
    }
}

/// What overlordd says at start about each program of [`RUNTIME_PROGRAMS`] that is not on `PATH`: one warning each,
/// naming the feature that dies without it. Like [`warn_off_pin`], it never refuses to start — the program's feature
/// is what fails, and this says why before it does.
pub fn warn_missing_programs(env: &Env) {
    let host = SystemHost {
        env: env.clone(),
        exec: Arc::new(overlord_core::exec::RealExec::new(env.clone())),
    };
    for program in missing_runtime_programs(&host) {
        tracing::warn!(
            "overlordd: {} is not on PATH (needed by {}): that feature fails until it is installed",
            program.program,
            program.need
        );
    }
    for lib in missing_runtime_libraries(&host) {
        tracing::warn!(
            "overlordd: {} cannot load ({} provides it, needed by {}): that feature fails until it is installed",
            lib.library,
            lib.package,
            lib.needed_by
        );
    }
}

/// Probe every tool of `pins` and the provider.
pub fn doctor_host_of(deps: &dyn HostDeps, pins: &[Pin]) -> HostReport {
    let rows = check_tools(deps, pins);
    HostReport {
        ok: !rows
            .iter()
            .any(|r| r.is_hard() && matches!(r.status, Status::Missing | Status::TooOld)),
        rows,
        provider: deps.provider(),
    }
}

/// Probe every tool of the embedded `pins.lock` and the provider.
pub fn doctor_host(deps: &dyn HostDeps) -> HostReport {
    doctor_host_of(deps, tool_pins::all())
}

/// The table, then the command that fixes each tool not as pinned, then the provider's check.
pub fn render_host(report: &HostReport) -> String {
    let header = [
        "tool", "need", "found", "version", "pinned", "min", "status",
    ]
    .map(str::to_owned);
    let cells: Vec<[String; 7]> = report
        .rows
        .iter()
        .map(|r| {
            [
                r.tool.clone(),
                r.need.clone(),
                if r.found { "yes" } else { "no" }.to_owned(),
                r.version
                    .clone()
                    .unwrap_or_else(|| if r.found { "unknown" } else { "-" }.to_owned()),
                r.pinned.clone(),
                r.min.clone(),
                r.status.word().to_owned(),
            ]
        })
        .collect();
    let mut widths = header.clone().map(|h| h.chars().count());
    for row in &cells {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let line = |row: &[String; 7]| -> String {
        row.iter()
            .zip(widths)
            .map(|(cell, width)| format!("{cell:<width$}"))
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_owned()
    };
    let mut out = vec![line(&header)];
    out.extend(cells.iter().map(line));
    let fixes: Vec<String> = report
        .off_pin()
        .filter_map(|r| r.fix.as_ref().map(|fix| format!("{}: {fix}", r.tool)))
        .collect();
    if !fixes.is_empty() {
        out.push(String::new());
        out.extend(fixes);
    }
    out.push(String::new());
    out.push(match &report.provider {
        Ok(answered) => format!("provider: ok ({answered})"),
        // Not a failure of the check: sessions need it, the install does not.
        Err(why) => format!("provider: not ready: {why}"),
    });
    out.join("\n")
}

/// How long the version command may run.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// This host's probes: the runtime's `bin/` then `PATH` from `env`, the version command through `exec` (stdout then stderr, 5 s at most), the
/// provider of `<agent dir>/models.yml` (`env`'s `OVERLORD_AGENT_DIR`, else under its Overlord root).
#[derive(Debug, Clone)]
pub struct SystemHost {
    pub env: Env,
    pub exec: Arc<dyn Exec>,
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The program `cmd` names on this host: an absolute path as it is (when executable), else the runtime's `bin/` (the
/// pinned tools the installer links there), else the first `PATH` entry holding it. The one lookup the doctor, the
/// installer and the lavish runtime share: node and npm are the pinned ones wherever they are, `<root>/bin` or Homebrew's.
pub fn find_program(env: &Env, cmd: &str) -> Option<PathBuf> {
    if cmd.starts_with('/') {
        return is_executable(Path::new(cmd)).then(|| PathBuf::from(cmd));
    }
    let pinned = overlord_root(env).join("bin").join(cmd);
    if is_executable(&pinned) {
        return Some(pinned);
    }
    which_on_path(env, cmd).map(PathBuf::from)
}

/// Bun's `which`: the first `PATH` entry holding an executable regular file of that name.
pub fn which_on_path(env: &Env, cmd: &str) -> Option<String> {
    env.get("PATH")?
        .split(':')
        .filter(|dir| !dir.is_empty())
        .map(|dir| Path::new(dir).join(cmd))
        .find(|path| is_executable(path))
        .map(|path| path.to_string_lossy().into_owned())
}

impl HostDeps for SystemHost {
    /// The runtime's `bin/` first (the pinned tools the installer links there, as the jobs' `PATH` has them), then the
    /// first `PATH` entry holding an executable regular file of that name; an absolute path as it is.
    fn which(&self, cmd: &str) -> Option<String> {
        find_program(&self.env, cmd).map(|path| path.to_string_lossy().into_owned())
    }

    fn linked(&self, name: &str) -> Option<String> {
        let link = overlord_root(&self.env).join("bin").join(name);
        link.is_file().then(|| link.to_string_lossy().into_owned())
    }

    /// Bun's `spawnSync`: both pipes, even after the timeout's kill; none when it never started.
    fn version(&self, argv: &[String]) -> Option<String> {
        let ran = self.exec.run(&Call::new(argv).timeout(VERSION_TIMEOUT));
        if ran.code == 127 && ran.out.is_empty() && !ran.timed_out {
            return None;
        }
        Some(format!("{}\n{}", ran.out, ran.err))
    }

    /// [`check_provider`] on a runtime of its own: `doctor --host` runs outside any.
    fn provider(&self) -> Result<String, String> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("no runtime to check the provider on: {e}"))?
            .block_on(check_provider(&self.env))
    }
}

/// The provider, as a session finds it: Mimic at `mimic.url` answers its `GET /v1/models` with the key. What answered, or
/// what is wrong (`Mimic unreachable at <url>: …`, `Mimic is not set up: …`).
pub async fn check_provider(env: &Env) -> Result<String, String> {
    let gateway = Gateway::of(env).map_err(|e| e.report())?;
    let models = gateway.models().await.map_err(|e| e.report())?;
    Ok(format!(
        "Mimic at {} lists {} models",
        gateway.url(),
        models.len()
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const LOCK: &str = "\
system git 2.54.0 - xcode-command-line-tools need=hard
system launchctl 0 - macos need=hard
gh-extension gh-x v1 - o/gh-x need=x
app mimic 1.12.0 0000000000000000000000000000000000000000000000000000000000000000 gh:o/tap@mimic-v{version}/Mimic-{version}.zip dest=/Applications bundle=Mimic.app probe=/Applications/Mimic.app/Contents/MacOS/Mimic min=1.8.0 need=mimic
";

    fn names(pins: &[Pin], macos: bool) -> Vec<&str> {
        checked_on(pins, macos).map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn off_macos_the_doctor_leaves_out_macoss_own_parts_and_apps_and_keeps_git() {
        let pins = crate::tool_pins::read(LOCK).unwrap();
        assert_eq!(names(&pins, false), ["git"]);
        assert_eq!(names(&pins, true), ["git", "launchctl", "mimic"]);
    }
}
