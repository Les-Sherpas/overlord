#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::time::Duration;

use overlord_node_proto::vault::Provider;
use tokio::net::UnixListener;

use super::*;
use crate::node::local_approval::{Confirmed, LocalConfirm as _};

/// What the fake helper read from one connection: the magic line, the arguments, the stdin bytes.
#[derive(Debug, PartialEq, Eq)]
struct Request {
    magic: String,
    token: String,
    args: Vec<String>,
    stdin: Vec<u8>,
}

/// The node's token file in `dir`, as `overlord-mac-node install` writes it: one line.
fn token_file(dir: &Path) -> PathBuf {
    let path = dir.join("helper.token");
    std::fs::write(&path, format!("{TOKEN}\n")).unwrap();
    path
}

const TOKEN: &str = "abababababababababababababababababababababababababababababababab";

/// A directory whose socket path fits `sun_path` (108 bytes): the session's TMPDIR can be longer.
fn short_dir() -> tempfile::TempDir {
    tempfile::tempdir_in("/tmp").unwrap()
}

fn parse_request(bytes: &[u8]) -> Request {
    let mut rest = bytes;
    let mut line = || {
        let end = rest.iter().position(|b| *b == b'\n').expect("a line");
        let (head, tail) = rest.split_at(end);
        rest = tail.get(1..).unwrap();
        String::from_utf8(head.to_vec()).unwrap()
    };
    let magic = line();
    let token = line();
    let count: usize = line().parse().unwrap();
    let args = (0..count)
        .map(|_| String::from_utf8(BASE64.decode(line()).unwrap()).unwrap())
        .collect();
    Request {
        magic,
        token,
        args,
        stdin: rest.to_vec(),
    }
}

/// A helper socket in `dir` answering each connection with `answer` (raw bytes) and returning what it read.
fn serve(dir: &Path, answer: Vec<u8>) -> (PathBuf, tokio::task::JoinHandle<Request>) {
    let path = dir.join("helper.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let served = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut read = Vec::new();
        stream.read_to_end(&mut read).await.unwrap();
        stream.write_all(&answer).await.unwrap();
        stream.shutdown().await.unwrap();
        parse_request(&read)
    });
    (path, served)
}

fn answer(code: i32, stdout: &str, stderr: &str) -> Vec<u8> {
    format!(
        "{code}\n{}\n{}\n",
        BASE64.encode(stdout),
        BASE64.encode(stderr)
    )
    .into_bytes()
}

#[tokio::test]
async fn an_unlock_over_the_socket_sends_its_arguments_and_returns_the_password_the_helper_printed()
{
    let dir = short_dir();
    let (path, served) = serve(dir.path(), answer(0, "master password\n", ""));
    let helper = MacHelper::at_socket(path, token_file(dir.path()));

    let unlocked = helper
        .unlock(
            Provider::OnePassword,
            "unlock 1Password for 1 hour\nRequested by x",
            Duration::from_secs(60),
            false,
        )
        .await;

    let UnlockAnswer::Password(secret) = unlocked else {
        panic!("expected the password, got {unlocked:?}");
    };
    assert_eq!(secret.expose(), "master password\n");
    let request = served.await.unwrap();
    assert_eq!(request.magic, "overlord-mac-helper/2");
    assert_eq!(request.token, TOKEN);
    assert_eq!(
        request.args,
        [
            "unlock",
            Provider::OnePassword.as_str(),
            "--reason",
            "unlock 1Password for 1 hour\nRequested by x",
            "--timeout",
            "60",
        ]
    );
    assert_eq!(request.stdin, b"");
}

#[tokio::test]
async fn a_seal_over_the_socket_puts_the_secret_on_stdin_never_in_the_arguments() {
    let dir = short_dir();
    let (path, served) = serve(dir.path(), answer(0, "", ""));
    let helper = MacHelper::at_socket(path, token_file(dir.path()));

    helper
        .reseal(Provider::Bitwarden, &Secret::new("s3cret pass"), false)
        .await
        .unwrap();

    let request = served.await.unwrap();
    assert_eq!(
        request.args,
        ["seal", Provider::Bitwarden.as_str(), "--from-stdin"]
    );
    assert_eq!(request.stdin, b"s3cret pass");
}

#[tokio::test]
async fn a_confirm_over_the_socket_reads_the_helpers_exit_and_stderr() {
    let dir = short_dir();
    let (path, served) = serve(dir.path(), answer(1, "", "cancelled by the user\n"));
    let helper = MacHelper::at_socket(path, token_file(dir.path()));

    let answered = helper
        .confirm(
            "Overlord: run?",
            "rm -rf ~/scratch",
            Duration::from_secs(30),
        )
        .await;

    assert_eq!(answered, Confirmed::Cancelled);
    let request = served.await.unwrap();
    assert_eq!(
        request.args,
        ["confirm", "--title", "Overlord: run?", "--timeout", "30"]
    );
    assert_eq!(request.stdin, b"rm -rf ~/scratch");
}

#[tokio::test]
async fn an_answer_that_is_not_the_wire_format_unlocks_nothing() {
    let dir = short_dir();
    let (path, _served) = serve(dir.path(), b"0\nnot base64!\n\n".to_vec());
    let helper = MacHelper::at_socket(path, token_file(dir.path()));

    let unlocked = helper
        .unlock(Provider::OnePassword, "why", Duration::from_secs(5), false)
        .await;

    assert!(
        !matches!(unlocked, UnlockAnswer::Password(_)),
        "a garbled answer must not unlock: {unlocked:?}"
    );
}

#[tokio::test]
async fn no_helper_listening_on_the_socket_unlocks_nothing() {
    let dir = short_dir();
    let helper = MacHelper::at_socket(dir.path().join("absent.sock"), token_file(dir.path()));

    assert_eq!(helper.capabilities().await, Ok(None));
    assert!(!matches!(
        helper
            .unlock(Provider::OnePassword, "why", Duration::from_secs(5), false)
            .await,
        UnlockAnswer::Password(_)
    ));
}

#[tokio::test]
async fn the_capability_probe_distinguishes_contention_from_helper_failure() {
    for (exit, want) in [(75, Err(ProbeBusy)), (6, Ok(None))] {
        let dir = short_dir();
        let (path, served) = serve(dir.path(), answer(exit, "", "synthetic refusal"));
        let helper = MacHelper::at_socket(path, token_file(dir.path()));

        assert_eq!(helper.capabilities().await, want);
        assert_eq!(served.await.unwrap().args, ["capabilities"]);
    }
}

#[test]
fn the_answer_parser_reads_each_part() {
    let run = parse_answer(&answer(3, "", "no sealed password\n")).unwrap();
    assert_eq!(run.code, Some(3));
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, "no sealed password\n");
    assert!(parse_answer(b"").is_err());
    assert!(parse_answer(b"x\n\n\n").is_err());
}

/// The Mac's real wrapper (docker/server/mac-node/overlord-mac-helper) behind a socket in `dir`, run once per
/// connection as socket activation runs it, checking requests against the node token in `token` (the Mac's copy), with
/// a fake `swiftc` whose "compiled helper" answers `ask` with a code and `confirm` by reading stdin. Returns the socket
/// and the wrapper's home.
fn real_wrapper(dir: &Path, token: PathBuf) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt as _;

    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let fake = |name: &str, body: &str| {
        let path = bin.join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    fake(
        "swiftc",
        "#!/bin/sh\nwhile [ \"$1\" != -o ]; do shift; done\ncat > \"$2\" <<'H'\n#!/bin/sh\ncase $1 in\n  ask) printf 'typed in %s' \"$3\" ;;\n  confirm) cat > \"$HOME/confirmed\" ;;\n  *) echo nope >&2; exit 9 ;;\nesac\nH\n",
    );
    fake("codesign", "#!/bin/sh\nexit 0\n");
    let wrapper = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docker/server/mac-node/overlord-mac-helper");
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let path = dir.join("helper.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let env_path = format!("{}:/usr/bin:/bin", bin.display());
    let home_for = home.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let std_stream = stream.into_std().unwrap();
            std_stream.set_nonblocking(false).unwrap();
            let out = std_stream.try_clone().unwrap();
            let mut child = std::process::Command::new("bash")
                .arg(&wrapper)
                .env_clear()
                .env("PATH", &env_path)
                .env("HOME", &home_for)
                .env("OVERLORD_MAC_HELPER_TOKEN_FILE", &token)
                .stdin(std::process::Stdio::from(std::os::fd::OwnedFd::from(
                    std_stream,
                )))
                .stdout(std::process::Stdio::from(std::os::fd::OwnedFd::from(out)))
                .spawn()
                .unwrap();
            tokio::task::spawn_blocking(move || child.wait())
                .await
                .unwrap()
                .unwrap();
        }
    });
    (path, home)
}

/// The node's side and the Mac's real wrapper agree on the wire, the token included.
#[tokio::test]
async fn the_node_and_the_macs_wrapper_agree_on_the_wire() {
    let dir = short_dir();
    let token = token_file(dir.path());
    let (path, home) = real_wrapper(dir.path(), token.clone());
    let helper = MacHelper::at_socket(path, token);

    let asked = helper
        .ask(
            "Your Bitwarden two-step code",
            AskKind::Code,
            Duration::from_secs(30),
        )
        .await;
    let Asked::Given(code) = asked else {
        panic!("expected the helper's code, got {asked:?}");
    };
    assert_eq!(code.expose(), "typed in Your Bitwarden two-step code");

    let confirmed = helper
        .confirm(
            "Overlord: run?",
            "line one\nline two",
            Duration::from_secs(30),
        )
        .await;
    assert_eq!(confirmed, Confirmed::Approved);
    assert_eq!(
        std::fs::read_to_string(home.join("confirmed")).unwrap(),
        "line one\nline two"
    );
}

/// Anyone else who reaches the helper's port (another local process, another container) without the node's token
/// gets no answer and no secret, and the helper never runs: no prompt is drawn for them.
#[tokio::test]
async fn a_request_without_the_nodes_token_is_refused_before_the_helper_runs() {
    let dir = short_dir();
    let (path, home) = real_wrapper(dir.path(), token_file(dir.path()));
    let wrong = dir.path().join("other.token");
    std::fs::write(
        &wrong,
        "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd\n",
    )
    .unwrap();
    let intruder = MacHelper::at_socket(path, wrong);

    let run = intruder
        .run(
            &["ask", "--title", "t", "--kind", "code", "--timeout", "5"],
            None,
            Duration::from_secs(5),
        )
        .await
        .expect("the wrapper answers");
    assert_eq!(run.code, Some(64), "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains("token"), "{}", run.stderr);
    assert!(
        !home.join("Library/Caches/overlord-mac-helper").exists(),
        "the helper must not be built nor run for a request without the token"
    );
}
