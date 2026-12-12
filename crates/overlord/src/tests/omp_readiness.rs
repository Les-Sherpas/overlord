//! Whether omp can run sessions (`omp --version`, contained, within its bound and at least the pinned minimum), and the
//! file helpers its contained directories are written with.

use std::time::Duration;

use overlord_core::Env;
use overlord_core::exec::{CallEnv, FakeExec, Ran};

use crate::omp::{ensure_mcp_json, omp_min, overlord_exe, readiness_with, write_if_changed};

fn env() -> Env {
    Env::empty().with("OVERLORD_OMP", "/opt/omp")
}

fn required(found: &str) -> String {
    format!(
        "omp ≥ {} is required: {}; found {found}",
        omp_min(),
        crate::omp::OMP_INSTALL
    )
}

#[tokio::test]
async fn omp_is_ready_when_it_prints_a_version_at_least_the_pinned_minimum() {
    let exec = FakeExec::new().on("--version", Ran::ok("omp 999.1.2\n"));
    assert_eq!(
        readiness_with(&env(), &exec).await,
        Ok("999.1.2".to_owned())
    );
    let calls = exec.calls();
    assert_eq!(calls[0].argv, ["/opt/omp", "--version"]);
    assert_eq!(calls[0].timeout, Duration::from_secs(5));
    let CallEnv::Add(vars) = &calls[0].env;
    assert!(
        vars.contains_key("PI_CODING_AGENT_DIR"),
        "omp is asked contained, never in ~/.omp"
    );
    assert!(calls[0].unset.contains(&"OMP_PROFILE".to_owned()));
    // The version may come on stderr.
    let on_stderr = FakeExec::new().on("--version", Ran::ok("").with_err("omp 999.1.2\n"));
    assert_eq!(
        readiness_with(&env(), &on_stderr).await,
        Ok("999.1.2".to_owned())
    );
}

#[tokio::test]
async fn an_omp_that_is_old_unreadable_missing_slow_or_failing_says_what_was_found() {
    let said = |ran: Ran| async move {
        let exec = FakeExec::new().on("--version", ran);
        readiness_with(&env(), &exec).await.unwrap_err()
    };
    assert_eq!(
        said(Ran::ok("omp 0.0.1\n")).await,
        required("omp 0.0.1 (/opt/omp)")
    );
    assert_eq!(
        said(Ran::ok("hello\n")).await,
        required("an omp whose version is unreadable (/opt/omp)")
    );
    assert_eq!(
        said(Ran::code(127).with_err("ENOENT: no such file or directory, posix_spawn '/opt/omp'"))
            .await,
        required("no omp (/opt/omp)")
    );
    let slow = Ran {
        code: 137,
        timed_out: true,
        ..Ran::default()
    };
    assert_eq!(
        said(slow).await,
        required("no answer from /opt/omp --version within 5s")
    );
    assert_eq!(
        said(Ran::code(2)).await,
        required("/opt/omp --version failed (exit 2)")
    );
}

#[test]
fn a_file_is_rewritten_only_when_its_contents_change_and_never_left_half_written() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.yml");
    write_if_changed(&file, b"one", None).unwrap();
    let before = std::fs::metadata(&file).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(20));
    write_if_changed(&file, b"one", None).unwrap();
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        before,
        "the same contents are not written again"
    );
    write_if_changed(
        &file,
        b"two",
        Some(std::os::unix::fs::PermissionsExt::from_mode(0o600)),
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions())
            & 0o777,
        0o600
    );
    // A directory where the file goes cannot be read as one, and no temp file is left beside it.
    let blocked = dir.path().join("blocked");
    std::fs::create_dir(&blocked).unwrap();
    let e = write_if_changed(&blocked, b"x", None).unwrap_err();
    assert!(
        e.message().starts_with(&blocked.display().to_string()),
        "{}",
        e.message()
    );
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names
            .iter()
            .all(|n| !n.to_ascii_lowercase().ends_with(".tmp")),
        "{names:?}"
    );
}

#[test]
fn an_mcp_json_that_is_a_symlink_loop_is_refused_and_a_link_is_written_through() {
    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    let env = Env::empty()
        .with("OVERLORD_AGENT_DIR", agent.to_string_lossy())
        .with("HOME", dir.path().to_string_lossy());
    std::os::unix::fs::symlink("mcp.json", agent.join("mcp.json")).unwrap();
    let e = ensure_mcp_json(&env).unwrap_err();
    assert!(
        e.message()
            .ends_with("mcp.json: too many levels of symbolic links"),
        "{}",
        e.message()
    );
    std::fs::remove_file(agent.join("mcp.json")).unwrap();
    std::fs::write(dir.path().join("real.json"), "{}").unwrap();
    std::os::unix::fs::symlink("../real.json", agent.join("mcp.json")).unwrap();
    ensure_mcp_json(&env).unwrap();
    assert!(
        agent
            .join("mcp.json")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link stays a link"
    );
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("real.json")).unwrap())
            .unwrap();
    assert_eq!(
        written["mcpServers"]["overlord"],
        crate::omp::managed_entry()
    );
}

#[test]
fn overlords_own_executable_is_the_override_else_this_one() {
    let over = Env::empty().with("OVERLORD_EXE_BIN", "/x/overlord");
    assert_eq!(overlord_exe(&over), "/x/overlord");
    assert_eq!(
        overlord_exe(&Env::empty()),
        std::env::current_exe().unwrap().to_string_lossy()
    );
}
