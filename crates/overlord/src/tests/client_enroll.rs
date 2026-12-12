//! `overlord client enroll`: a token of the user's written to a client file, from his own shell alone.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use crate::tests::verb_support::{CliOut, run_client};
use overlord_core::Env;

/// `overlord client enroll --name laptop` under a fresh home and state dir, with exactly `vars` on top.
fn enroll(root: &Path, vars: &[(&str, &str)]) -> CliOut {
    let mut env = Env::empty()
        .with("HOME", root.to_string_lossy())
        .with("OVERLORD_STATE_DIR", root.join("state").to_string_lossy())
        .with("PATH", "/usr/bin:/bin");
    for (name, value) in vars {
        env = env.with(name, *value);
    }
    run_client(&env, &["client", "enroll", "--name", "laptop"])
}

fn client_file(root: &Path) -> std::path::PathBuf {
    root.join(".config/overlord/client.json")
}

#[test]
fn a_session_never_mints_a_the_user_token() {
    let root = tempfile::tempdir().unwrap();
    let out = enroll(root.path(), &[("OVERLORD_SESSION", "Ann")]);
    assert!(
        out.code != 0 && out.stdout.contains("only the user enrolls a client"),
        "{}",
        out.stdout
    );
    assert!(!client_file(root.path()).exists());
}

#[test]
fn the_user_s_shell_enrolls_a_client_file_only_he_reads() {
    let root = tempfile::tempdir().unwrap();
    let out = enroll(root.path(), &[]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let file = client_file(root.path());
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        (
            mode,
            written
                .get("token")
                .and_then(serde_json::Value::as_str)
                .unwrap()
                .starts_with("ovl_u_")
        ),
        (0o600, true)
    );
    assert!(!out.stdout.contains("ovl_u_"));
}
