//! `overlord doctor --host`: every tool of `packaging/pins.lock` at its pinned version, what is missing, too old or another
//! version, the exact command that fixes each, and whether the provider answers (which never fails the check). Every
//! probe is injected, so nothing here reads the host; the `SystemHost` cases run its probes on a temp `PATH` and root.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::doctor::host::{
    HostDeps, HostReport, HostRow, Status, SystemHost, check_provider, doctor_host, find_program,
    missing_runtime_libraries, missing_runtime_programs, render_host, render_runtime_programs,
};
use crate::tool_pins::{self, Kind, Pin};
use overlord_core::Env;
use overlord_core::exec::{FakeExec, Ran};
use overlord_testkit::fake_anthropic::{FakeAnthropic, refused_origin};

/// Every pin the doctor checks on this host: what is installed or provided as a program; macOS's own parts only on macOS.
fn checked() -> Vec<&'static Pin> {
    tool_pins::all()
        .iter()
        .filter(|p| {
            matches!(
                p.kind,
                Kind::Binary | Kind::App | Kind::Toolchain | Kind::System | Kind::Npm
            ) && (cfg!(target_os = "macos") || !p.macos_only())
        })
        .collect()
}

/// A host with every tool at its pinned version, but `missing` and the versions `says` overrides (by tool name).
struct Deps {
    missing: BTreeSet<&'static str>,
    says: Vec<(&'static str, &'static str)>,
    /// Tools whose version command answers nothing: on `PATH`, but every run of them dies (a library the loader
    /// cannot find).
    unloadable: BTreeSet<&'static str>,
    provider: Result<String, String>,
}

impl Deps {
    fn new() -> Deps {
        Deps {
            missing: BTreeSet::new(),
            says: Vec::new(),
            unloadable: BTreeSet::new(),
            provider: Ok("fake lists 1 models".to_owned()),
        }
    }

    fn provider_fails(mut self, why: &str) -> Deps {
        self.provider = Err(why.to_owned());
        self
    }

    fn missing(mut self, tools: &[&'static str]) -> Deps {
        self.missing.extend(tools);
        self
    }

    fn version(mut self, tool: &'static str, said: &'static str) -> Deps {
        self.says.push((tool, said));
        self
    }

    /// `tool` on `PATH` whose version command answers nothing, as a binary that cannot load does.
    fn loads(mut self, tool: &'static str, loads: bool) -> Deps {
        if !loads {
            self.unloadable.insert(tool);
        }
        self
    }

    /// The pin whose program and arguments `argv` is.
    fn pin_of(argv: &[String]) -> Option<&'static Pin> {
        let program = argv.first()?.rsplit('/').next()?;
        checked().into_iter().find(|p| {
            let check = p.check();
            p.program() == program
                && check.len() == argv.len()
                && check[1..]
                    .iter()
                    .zip(&argv[1..])
                    .all(|(want, got)| want == "{path}" || want == got)
        })
    }
}

impl HostDeps for Deps {
    fn which(&self, cmd: &str) -> Option<String> {
        let name = checked()
            .into_iter()
            .find(|p| p.program() == cmd || p.probe() == Some(cmd))
            .map_or(cmd, |p| p.name.as_str());
        (!self.missing.contains(name)).then(|| format!("/opt/homebrew/bin/{cmd}"))
    }

    fn linked(&self, name: &str) -> Option<String> {
        self.which(name)
    }

    fn version(&self, argv: &[String]) -> Option<String> {
        let pin = Deps::pin_of(argv)?;
        if self.unloadable.contains(pin.name.as_str()) {
            return None;
        }
        match self.says.iter().find(|(tool, _)| *tool == pin.name) {
            Some((_, said)) => Some((*said).to_owned()),
            None => Some(format!("{} version {}", pin.name, pin.version)),
        }
    }

    fn provider(&self) -> Result<String, String> {
        self.provider.clone()
    }
}

fn row<'a>(report: &'a HostReport, tool: &str) -> &'a HostRow {
    report.rows.iter().find(|r| r.tool == tool).unwrap()
}

#[test]
fn every_tool_at_its_pin_is_ok_with_nothing_to_fix() {
    let report = doctor_host(&Deps::new());
    assert!(report.ok);
    let names: Vec<&str> = report.rows.iter().map(|r| r.tool.as_str()).collect();
    let pinned: Vec<&str> = checked().iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, pinned);
    assert!(
        report
            .rows
            .iter()
            .all(|r| r.status == Status::Ok && r.fix.is_none())
    );
    assert!(!render_host(&report).contains("--fix"));
}

#[test]
fn a_missing_tool_only_one_feature_needs_is_reported_with_its_fix_and_passes_the_check() {
    let report = doctor_host(&Deps::new().missing(&["fd"]));
    assert!(report.ok);
    let fd = row(&report, "fd");
    assert_eq!((fd.found, fd.status), (false, Status::Missing));
    assert_eq!(fd.need, "agents");
    assert_eq!(
        fd.fix.as_deref(),
        Some("overlord doctor --host --fix --tool fd")
    );
    let text = render_host(&report);
    assert!(
        text.contains("\nfd: overlord doctor --host --fix --tool fd\n"),
        "{text}"
    );
    let squeezed: Vec<String> = text
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert!(
        squeezed.contains(&"fd agents no - 10.4.2 10.4.2 MISSING".to_owned()),
        "{text}"
    );
}

#[test]
fn a_missing_hard_tool_fails_the_check() {
    let macos_only = ["launchctl"];
    for tool in ["gh", "just", "omp", "git"]
        .into_iter()
        .chain(macos_only.into_iter().filter(|_| cfg!(target_os = "macos")))
    {
        let report = doctor_host(&Deps::new().missing(&[tool]));
        assert!(!report.ok, "{tool}");
        assert_eq!(row(&report, tool).status, Status::Missing);
        assert_eq!(row(&report, tool).need, "hard");
    }
    let git = doctor_host(&Deps::new().missing(&["git"]));
    assert_eq!(
        row(&git, "git").fix.as_deref(),
        Some("xcode-command-line-tools: xcode-select --install")
    );
    assert!(!row(&git, "git").fixable);
}

#[test]
fn an_omp_below_its_minimum_is_too_old_and_fails_with_omps_own_install_as_the_fix() {
    let report = doctor_host(&Deps::new().version("omp", "omp 19.0.0"));
    assert!(!report.ok);
    let omp = row(&report, "omp");
    assert_eq!(
        (omp.status, omp.version.as_deref()),
        (Status::TooOld, Some("19.0.0"))
    );
    assert_eq!(omp.fix.as_deref(), Some(crate::omp::OMP_INSTALL));
    assert!(!omp.fixable, "overlord never installs omp");
    assert!(render_host(&report).contains("TOO OLD"));
}

#[test]
fn an_omp_at_any_version_from_its_minimum_is_ok_since_omp_upgrades_itself() {
    for said in ["omp/19.4.0 darwin-arm64 bun-1.3", "omp/99.0.0"] {
        let report = doctor_host(&Deps::new().version("omp", said));
        assert!(report.ok);
        assert_eq!(row(&report, "omp").status, Status::Ok, "{said}");
    }
}

#[test]
fn a_version_that_is_not_the_pin_but_passes_the_minimum_is_a_mismatch_that_does_not_fail() {
    // A newer jq is no pin: the deterministic install is the pinned one.
    let newer = doctor_host(&Deps::new().version("jq", "jq-9.9.9"));
    assert!(newer.ok);
    assert_eq!(row(&newer, "jq").status, Status::Mismatch);
    assert!(render_host(&newer).contains("mismatch"));
}

#[test]
fn a_mimic_inside_the_rows_accept_range_is_ok_and_past_it_a_mismatch() {
    if !cfg!(target_os = "macos") {
        return;
    }
    // Mimic ships often: `accept=^1.12.0` takes every later 1.x without a mismatch, while the row keeps the one
    // version and sha256 `--fix` installs.
    let later = doctor_host(&Deps::new().version("mimic", "1.13.4"));
    assert!(later.ok);
    assert_eq!(row(&later, "mimic").status, Status::Ok);
    let next = doctor_host(&Deps::new().version("mimic", "2.0.0"));
    assert!(next.ok);
    assert_eq!(row(&next, "mimic").status, Status::Mismatch);
}

#[test]
fn a_version_that_does_not_parse_is_unknown_and_a_mismatch() {
    let report = doctor_host(&Deps::new().version("omp", "omp dev"));
    let omp = row(&report, "omp");
    assert_eq!(
        (omp.status, omp.version.as_deref()),
        (Status::Mismatch, None)
    );
    assert!(render_host(&report).contains("unknown"));
}

#[test]
fn macos_tools_without_a_version_pass_when_found_and_bun_is_fixed_by_the_runtime() {
    let report = doctor_host(&Deps::new().version("launchctl", "usage: launchctl"));
    if cfg!(target_os = "macos") {
        let launchctl = row(&report, "launchctl");
        assert_eq!((launchctl.found, launchctl.status), (true, Status::Ok));
    } else {
        // Off macOS it is not checked at all.
        assert!(report.rows.iter().all(|r| r.tool != "launchctl"));
    }
    let bun = doctor_host(&Deps::new().version("bun", "1.0.0"));
    let bun = row(&bun, "bun");
    assert_eq!(bun.status, Status::TooOld);
    assert!(!bun.fixable);
    assert!(
        bun.fix
            .as_deref()
            .is_some_and(|f| f.contains("packaging/macos/install"))
    );
}

#[test]
fn off_macos_mimic_app_is_never_reported_missing_its_hub_is_asked_instead() {
    // A server's Mimic is its own service (the compose stack's `mimic` container): no /Applications/Mimic.app, and
    // `doctor --host --fix --tool mimic` would install nothing there. Only the provider check asks it.
    let report = doctor_host(&Deps::new().missing(&["mimic"]));
    let text = render_host(&report);
    if cfg!(target_os = "macos") {
        assert_eq!(row(&report, "mimic").status, Status::Missing);
    } else {
        assert!(report.rows.iter().all(|r| r.tool != "mimic"), "{text}");
        assert!(!text.contains("--tool mimic"), "{text}");
    }
}

#[test]
fn an_os_tool_is_found_or_not_whatever_its_version() {
    let report = doctor_host(&Deps::new().version("git", "git version 2.50.1"));
    let git = row(&report, "git");
    assert_eq!(
        (git.status, git.version.as_deref()),
        (Status::Ok, Some("2.50.1"))
    );
    assert!(git.fix.is_none());
}

#[test]
fn the_toolchain_and_the_app_are_read_through_their_own_commands() {
    let report = doctor_host(
        &Deps::new()
            .missing(&["mimic"])
            .version("cargo", "cargo 1.99.0"),
    );
    if cfg!(target_os = "macos") {
        assert_eq!(row(&report, "mimic").status, Status::Missing);
    }
    assert_eq!(row(&report, "cargo").status, Status::TooOld);
    assert_eq!(row(&report, "cargo").pinned, "1.100.1");
    assert!(report.ok);
}

#[test]
fn a_runtime_program_the_host_lacks_is_named_with_the_feature_that_needs_it() {
    // The image shipped without rsync: every off-host backup died at exec with 127, three hours in.
    let missing = missing_runtime_programs(&Deps::new().missing(&["rsync"]));
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(missing[0].program, "rsync");
    assert_eq!(missing[0].need, "backup");
    assert_eq!(
        render_runtime_programs(&missing, &[]),
        "runtime: rsync is not on PATH (needed by backup)"
    );
}

#[test]
fn a_host_with_every_runtime_program_says_ok_and_the_list_names_no_pinned_tool() {
    assert_eq!(render_runtime_programs(&[], &[]), "runtime: ok");
    let none = missing_runtime_programs(&Deps::new());
    assert!(none.is_empty(), "{none:?}");
    // `ssh` is openssh-client's, `sh` the base image's: the table covers what the runtime execs, not what it links.
    let programs: Vec<&str> = crate::doctor::host::RUNTIME_PROGRAMS
        .iter()
        .map(|p| p.program)
        .collect();
    for pinned in [
        "git", "gh", "just", "omp", "bun", "jq", "rg", "fd", "age", "sops", "yq", "uv",
    ] {
        assert!(!programs.contains(&pinned), "{pinned} has a pins.lock row");
    }
    assert!(programs.contains(&"rsync"), "{programs:?}");
}

#[test]
fn a_library_the_images_own_binary_cannot_load_is_named_with_its_package() {
    // This image's node: on PATH, and every run of it dies `error while loading shared libraries: libatomic.so.1`.
    let broken = Deps::new().loads("node", false);
    assert_eq!(missing_runtime_libraries(&broken).len(), 1);
    let lib = missing_runtime_libraries(&broken)[0];
    assert_eq!(
        (lib.library, lib.needed_by, lib.package),
        ("libatomic.so.1", "node", "libatomic1")
    );
    assert_eq!(
        render_runtime_programs(&[], &missing_runtime_libraries(&broken)),
        "runtime: libatomic.so.1 cannot load (node needs it; install libatomic1)"
    );
    // A node that answers, and a node that is not there at all (the pin check owns that), are both quiet here.
    let none: Vec<&crate::doctor::host::RuntimeLibrary> = Vec::new();
    assert_eq!(missing_runtime_libraries(&Deps::new()), none);
    assert_eq!(
        missing_runtime_libraries(&Deps::new().missing(&["node"])),
        none
    );
}

#[test]
fn vigie_is_a_feature_tool_the_doctor_reports_and_installs_by_name_and_never_fails_on() {
    let report = doctor_host(&Deps::new().missing(&["vigie"]));
    let vigie = row(&report, "vigie");
    assert_eq!(vigie.status, Status::Missing);
    assert_eq!(vigie.need, "vigie");
    assert!(vigie.fixable);
    assert_eq!(
        vigie.fix.as_deref(),
        Some("overlord doctor --host --fix --tool vigie")
    );
    assert!(report.ok);
    let pin = tool_pins::get(Kind::Binary, "vigie").unwrap();
    assert!(
        pin.url().starts_with("gh:Les-Sherpas/vigie@v"),
        "{}",
        pin.url()
    );
    assert_eq!(pin.bins(), ["vigie", "vigied"]);
}

#[test]
fn the_table_has_a_header_and_a_fix_line_for_each_tool_off_its_pin_then_the_provider() {
    let report = doctor_host(&Deps::new().missing(&["fd"]));
    let text = render_host(&report);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[0].split_whitespace().collect::<Vec<_>>(),
        [
            "tool", "need", "found", "version", "pinned", "min", "status"
        ]
    );
    assert!(lines.contains(&"provider: ok (fake lists 1 models)"));
    assert_eq!(
        lines.iter().filter(|l| l.contains("--fix --tool")).count(),
        1,
        "{text}"
    );
}

#[test]
fn a_provider_that_does_not_answer_says_why_but_passes_the_check() {
    // A fresh install has no provider yet: the installer runs this check, so only a missing hard tool may stop it.
    let report = doctor_host(&Deps::new().provider_fails("fake: GET /v1/models: 503"));
    assert!(report.ok);
    assert!(render_host(&report).ends_with("\nprovider: not ready: fake: GET /v1/models: 503"));
}

#[tokio::test]
async fn the_provider_check_asks_mimic_with_its_key_and_says_what_is_wrong() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["m1", "m2"], 10);
    let env = fake.mimic_env(dir.path());
    assert_eq!(
        check_provider(&env).await,
        Ok(format!("Mimic at {} lists 2 models", fake.url()))
    );
    fake.fail_models(Some(503));
    let failing = check_provider(&env).await.unwrap_err();
    assert!(failing.contains("503 api_error"), "{failing}");
    fake.fail_models(None);
    fake.require_key("another-key-1");
    assert!(
        check_provider(&env)
            .await
            .unwrap_err()
            .contains("refused its key")
    );
    let url = refused_origin(&env);
    std::fs::write(
        dir.path().join("overlordd.json"),
        format!(r#"{{"OVERLORD_MIMIC_URL": "{url}"}}"#),
    )
    .unwrap();
    let down = check_provider(&env).await.unwrap_err();
    assert!(
        down.starts_with(&format!("Mimic unreachable at {url}: ")),
        "{down}"
    );
    let bare = Env::empty()
        .with(
            "HOME",
            dir.path().join("none").to_string_lossy().into_owned(),
        )
        .with("OVERLORD_UNDER_TEST", "1");
    assert!(
        check_provider(&bare)
            .await
            .unwrap_err()
            .starts_with("Mimic is not set up")
    );
}

#[test]
fn the_system_host_looks_in_the_runtime_bin_then_path_and_reads_a_version_from_argv() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let root_bin = dir.path().join("root/bin");
    for d in [&bin, &root_bin] {
        std::fs::create_dir_all(d).unwrap();
    }
    let exe = |path: std::path::PathBuf| {
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    exe(bin.join("just"));
    exe(bin.join("jq"));
    exe(root_bin.join("jq"));
    std::fs::write(bin.join("gh"), "not executable").unwrap();
    let exec = FakeExec::new()
        .on("just --version", Ran::ok("just 1.40.0").with_err("warn"))
        .on("gone --version", Ran::code(127).with_err("not found"));
    let host = SystemHost {
        env: Env::empty()
            .with("PATH", format!(":{}:/nonexistent", bin.display()))
            .with(
                "OVERLORD_ROOT",
                dir.path().join("root").to_string_lossy().into_owned(),
            )
            .with("HOME", dir.path().to_string_lossy().into_owned()),
        exec: Arc::new(exec),
    };
    assert_eq!(
        host.which("just"),
        Some(bin.join("just").to_string_lossy().into_owned())
    );
    // The pinned tool the installer linked into the runtime's bin wins over the same name on PATH.
    assert_eq!(
        host.which("jq"),
        Some(root_bin.join("jq").to_string_lossy().into_owned())
    );
    assert_eq!(host.which("gh"), None);
    let argv = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        host.version(&argv(&["just", "--version"])).as_deref(),
        Some("just 1.40.0\nwarn")
    );
    assert_eq!(host.version(&argv(&["gone", "--version"])), None);
    let abs = bin.join("just").to_string_lossy().into_owned();
    assert_eq!(host.which(&abs), Some(abs.clone()));
    assert_eq!(host.which("/nonexistent/x"), None);
}

#[test]
fn find_program_looks_in_the_runtime_bin_then_on_path_and_takes_an_absolute_path_as_it_is() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    let path_dir = tempfile::tempdir().unwrap();
    for (dir, name) in [
        (root.path().join("bin"), "pinned"),
        (path_dir.path().to_owned(), "onpath"),
    ] {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let env = Env::empty()
        .with("OVERLORD_ROOT", root.path().to_string_lossy())
        .with("PATH", path_dir.path().to_string_lossy());
    assert_eq!(
        find_program(&env, "pinned"),
        Some(root.path().join("bin/pinned"))
    );
    assert_eq!(
        find_program(&env, "onpath"),
        Some(path_dir.path().join("onpath"))
    );
    assert_eq!(find_program(&env, "nowhere"), None);
    let absolute = path_dir.path().join("onpath");
    assert_eq!(
        find_program(&env, &absolute.to_string_lossy()),
        Some(absolute)
    );
}
