//! `overlord omp`: the hidden verb's command is the contained omp (`crate::omp`) with its overlay and no extension,
//! the three `PI_*` variables and `OVERLORD_EXE` set, and a named profile's variables removed.

use std::collections::BTreeMap;
use std::path::Path;

use overlord_core::Env;

/// The environment `command` would hand its child: what it sets, less what it removes (it starts from none).
fn child_env(command: &std::process::Command) -> BTreeMap<String, String> {
    command
        .get_envs()
        .filter_map(|(name, value)| {
            Some((
                name.to_string_lossy().into_owned(),
                value?.to_string_lossy().into_owned(),
            ))
        })
        .collect()
}

/// The contained omp's command from a bare environment in `dir` plus `extra`, with `token` written as the state dir's
/// `api-token` when some.
fn omp_command(dir: &Path, extra: &[(&str, &str)], token: Option<&str>) -> std::process::Command {
    let state = dir.join("state");
    std::fs::create_dir_all(&state).unwrap();
    if let Some(token) = token {
        std::fs::write(state.join("api-token"), format!("{token}\n")).unwrap();
    }
    let mut env = Env::empty()
        .with("PATH", "/usr/bin:/bin")
        .with("HOME", dir.join("home").to_str().unwrap())
        .with("OVERLORD_ROOT", dir.join("root").to_str().unwrap())
        .with("OVERLORD_AGENT_DIR", dir.join("agent").to_str().unwrap())
        .with("OVERLORD_STATE_DIR", state.to_str().unwrap())
        .with("OVERLORD_OMP", dir.join("omp-stub").to_str().unwrap())
        .with("OVERLORD_API_PORT", "7391");
    for (name, value) in extra {
        env = env.with(name, *value);
    }
    crate::cli::omp::command(&env, "/opt/overlord").unwrap()
}

#[test]
fn overlord_omp_runs_the_contained_omp_with_its_overlay_and_no_inherited_profile() {
    let dir = tempfile::tempdir().unwrap();
    let command = omp_command(
        dir.path(),
        &[("OMPCODE", "1"), ("OMP_PROFILE", "work")],
        None,
    );
    assert_eq!(
        command.get_program().to_string_lossy(),
        dir.path().join("omp-stub").to_str().unwrap()
    );
    let args: Vec<_> = command
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        [
            "--config".to_owned(),
            dir.path()
                .join("root/omp/config.yml")
                .to_str()
                .unwrap()
                .to_owned()
        ]
    );
    let env = child_env(&command);
    for name in ["PI_CODING_AGENT_DIR", "OMP_DAEMON_DIR"] {
        assert!(env.contains_key(name), "{name} missing:\n{env:?}");
    }
    assert_eq!(env["OVERLORD_EXE"], "/opt/overlord");
    assert!(!env.contains_key("OMPCODE"), "{env:?}");
    assert!(!env.contains_key("OMP_PROFILE"), "{env:?}");
}

#[test]
fn overlord_omp_gives_omp_overlordds_url_and_the_api_token_for_its_overlord_entry() {
    let dir = tempfile::tempdir().unwrap();
    let env = child_env(&omp_command(dir.path(), &[], Some("api-secret")));
    assert_eq!(env["OVERLORD_URL"], "http://127.0.0.1:7391");
    assert_eq!(env["OVERLORD_TOKEN"], "api-secret");
}

#[test]
fn an_overlord_url_and_token_already_in_the_shell_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let env = child_env(&omp_command(
        dir.path(),
        &[
            ("OVERLORD_URL", "https://o.example"),
            ("OVERLORD_TOKEN", "ovl_u_mine"),
        ],
        Some("api-secret"),
    ));
    assert_eq!(env["OVERLORD_URL"], "https://o.example");
    assert_eq!(env["OVERLORD_TOKEN"], "ovl_u_mine");
}

#[test]
fn no_api_token_on_this_host_sets_neither_variable() {
    let dir = tempfile::tempdir().unwrap();
    let env = child_env(&omp_command(dir.path(), &[], None));
    assert!(
        !env.contains_key("OVERLORD_URL") && !env.contains_key("OVERLORD_TOKEN"),
        "{env:?}"
    );
}
