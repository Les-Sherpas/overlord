//! `overlord __browser-host`: runs the server's Chrome and serves its CDP pipe on a Unix socket, so the one process
//! allowed to talk to it (overlordd, by the socket's group) never needs a TCP port a session's user could reach.
//! It runs as the browser's own Unix user. It starts Xvfb when asked, starts Chrome with `--remote-debugging-pipe`,
//! and forwards NUL-framed CDP messages between the pipe and one client at a time; a client going away has the
//! sessions it attached detached, so the next one starts from a clean Chrome (tabs stay open). It exits when Chrome
//! does and restarts nothing: its supervisor (compose `restart:`, systemd) does.

use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{Child, Command};

/// What `__browser-host` is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub chrome: PathBuf,
    pub profile: PathBuf,
    pub socket: PathBuf,
    /// Xvfb's path: Chrome runs headful on its display; none: `--headless=new`.
    pub xvfb: Option<PathBuf>,
}

const USAGE: &str = "usage: overlord __browser-host --chrome <path> --profile <dir> --socket <path> [--xvfb <path>]";

/// The window Chrome opens and Xvfb's screen: what the live view streams.
const WINDOW: &str = "1440,900";
const SCREEN: &str = "1440x900x24";
/// A frame longer than this is a broken peer, not a page.
const MAX_FRAME: usize = 64 * 1024 * 1024;
/// The ids of the host's own commands: far above any client's.
const OWN_ID_BASE: u64 = 1 << 40;

/// Parses `args` (what follows `__browser-host`).
pub fn parse(args: &[String]) -> Result<Options, String> {
    let (mut chrome, mut profile, mut socket, mut xvfb) = (None, None, None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let value = it
            .next()
            .ok_or_else(|| format!("{flag} takes a value\n{USAGE}"))?;
        let slot = match flag.as_str() {
            "--chrome" => &mut chrome,
            "--profile" => &mut profile,
            "--socket" => &mut socket,
            "--xvfb" => &mut xvfb,
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        };
        *slot = Some(PathBuf::from(value));
    }
    let need =
        |v: Option<PathBuf>, name: &str| v.ok_or_else(|| format!("{name} is required\n{USAGE}"));
    Ok(Options {
        chrome: need(chrome, "--chrome")?,
        profile: need(profile, "--profile")?,
        socket: need(socket, "--socket")?,
        xvfb,
    })
}

/// Chrome's arguments (after its path): the profile, the pipe, no first-run pages, the window the live view streams,
/// timers and renderers that keep running when no one looks, Blink's `AutomationControlled` off, and `about:blank`.
/// The sandbox stays on.
///
/// `--remote-debugging-pipe` (and `--headless`) turn Blink's `AutomationControlled` feature on
/// (`content/child/runtime_features.cc`), which sets `navigator.webdriver = true`; Google's sign-in then refuses the
/// browser ("This browser or app may not be secure") at the identifier step. `--disable-blink-features` is applied
/// after those switches, so it wins: the pipe and CDP keep working, the page sees an ordinary Chrome.
pub fn chrome_args(profile: &Path, headless: bool) -> Vec<String> {
    let mut args = vec![
        format!("--user-data-dir={}", profile.display()),
        "--remote-debugging-pipe".to_owned(),
        "--no-first-run".to_owned(),
        "--no-default-browser-check".to_owned(),
        "--password-store=basic".to_owned(),
        format!("--window-size={WINDOW}"),
        "--disable-backgrounding-occluded-windows".to_owned(),
        "--disable-renderer-backgrounding".to_owned(),
        "--disable-background-timer-throttling".to_owned(),
        "--disable-blink-features=AutomationControlled".to_owned(),
    ];
    if headless {
        args.push("--headless=new".to_owned());
    }
    args.push("about:blank".to_owned());
    args
}

/// `overlord __browser-host …`'s exit code.
pub fn main(args: &[String]) -> i32 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("overlord __browser-host: {e}");
            return 2;
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("overlord __browser-host: {e}");
            return 1;
        }
    };
    match runtime.block_on(run(&options)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("overlord __browser-host: {e}");
            1
        }
    }
}

/// Starts Xvfb with `-displayfd 1` and reads the display number it chose.
async fn start_xvfb(path: &Path) -> Result<(Child, String), String> {
    let mut child = Command::new(path)
        .args([
            "-screen",
            "0",
            SCREEN,
            "-nolisten",
            "tcp",
            "-displayfd",
            "1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let out = child.stdout.take().ok_or("Xvfb has no stdout")?;
    let mut line = String::new();
    BufReader::new(out)
        .read_line(&mut line)
        .await
        .map_err(|e| format!("Xvfb: {e}"))?;
    let number = line.trim();
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Xvfb told no display number: {number:?}"));
    }
    Ok((child, format!(":{number}")))
}

/// Chrome with its pipe on its stdin and stdout: the shell moves them to descriptors 3 and 4, where Chrome reads and
/// writes the pipe, and gives Chrome nothing on its own stdin and a stdout that is the host's stderr.
fn start_chrome(options: &Options, display: Option<&str>) -> Result<Child, String> {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >&2"#])
        .arg(&options.chrome)
        .args(chrome_args(&options.profile, display.is_none()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    if let Some(display) = display {
        command.env("DISPLAY", display);
    }
    command
        .spawn()
        .map_err(|e| format!("{}: {e}", options.chrome.display()))
}

fn bind(socket: &Path) -> Result<UnixListener, String> {
    if let Some(dir) = socket.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    match std::fs::remove_file(socket) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", socket.display())),
    }
    let listener = UnixListener::bind(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    // The socket's group (the user's primary one, `overlord-cdp`) connects; no one else does.
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o660))
        .map_err(|e| format!("{}: {e}", socket.display()))?;
    Ok(listener)
}

/// Reads one NUL-terminated frame into `buf` (kept across calls: a cancelled read loses nothing); the frame without
/// its NUL once complete, none at end of stream.
async fn read_frame<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> std::io::Result<Option<Vec<u8>>> {
    loop {
        if reader.read_until(0, buf).await? == 0 {
            return Ok(None);
        }
        if buf.last() == Some(&0) {
            buf.pop();
            return Ok(Some(std::mem::take(buf)));
        }
        if buf.len() > MAX_FRAME {
            return Err(std::io::Error::other("a CDP frame past 64 MiB"));
        }
    }
}

/// The CDP sessions the client attached, from its attach commands and Chrome's answers to them.
#[derive(Debug, Default)]
pub struct Tracker {
    attaching: HashSet<u64>,
    sessions: HashSet<String>,
    detach_id: u64,
}

impl Tracker {
    /// A frame from the client: an attach command's id is remembered.
    pub fn from_client(&mut self, frame: &[u8]) {
        if !contains(frame, b"Target.attachTo") {
            return;
        }
        let Ok(msg) = serde_json::from_slice::<Value>(frame) else {
            return;
        };
        if matches!(
            msg.get("method").and_then(Value::as_str),
            Some("Target.attachToTarget" | "Target.attachToBrowserTarget")
        ) && let Some(id) = msg.get("id").and_then(Value::as_u64)
        {
            self.attaching.insert(id);
        }
    }

    /// A frame from Chrome: the answer to an attach names a session; a detach event ends one.
    pub fn from_chrome(&mut self, frame: &[u8]) {
        if frame.starts_with(b"{\"id\":")
            && !self.attaching.is_empty()
            && contains(frame, b"\"sessionId\"")
        {
            if let Ok(msg) = serde_json::from_slice::<Value>(frame)
                && let Some(id) = msg.get("id").and_then(Value::as_u64)
                && self.attaching.remove(&id)
                && let Some(session) = msg.pointer("/result/sessionId").and_then(Value::as_str)
            {
                self.sessions.insert(session.to_owned());
            }
        } else if frame.len() < 4096
            && contains(frame, b"Target.detachedFromTarget")
            && let Ok(msg) = serde_json::from_slice::<Value>(frame)
            && let Some(session) = msg.pointer("/params/sessionId").and_then(Value::as_str)
        {
            self.sessions.remove(session);
        }
    }

    /// The frames that detach every session the client attached, which are forgotten.
    pub fn detach_all(&mut self) -> Vec<Vec<u8>> {
        self.attaching.clear();
        let sessions: Vec<String> = self.sessions.drain().collect();
        sessions
            .into_iter()
            .map(|session| {
                self.detach_id += 1;
                let mut frame = json!({
                    "id": OWN_ID_BASE + self.detach_id,
                    "method": "Target.detachFromTarget",
                    "params": { "sessionId": session },
                })
                .to_string()
                .into_bytes();
                frame.push(0);
                frame
            })
            .collect()
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

struct Client {
    reader: BufReader<tokio::net::unix::OwnedReadHalf>,
    writer: tokio::net::unix::OwnedWriteHalf,
    buf: Vec<u8>,
}

impl Client {
    fn new(stream: UnixStream) -> Client {
        let (read, writer) = stream.into_split();
        Client {
            reader: BufReader::new(read),
            writer,
            buf: Vec::new(),
        }
    }
}

pub async fn run(options: &Options) -> Result<(), String> {
    let (_xvfb, display) = match &options.xvfb {
        Some(path) => {
            let (child, display) = start_xvfb(path).await?;
            (Some(child), Some(display))
        }
        None => (None, None),
    };
    std::fs::create_dir_all(&options.profile)
        .map_err(|e| format!("{}: {e}", options.profile.display()))?;
    let mut chrome = start_chrome(options, display.as_deref())?;
    let mut chrome_in = chrome.stdin.take().ok_or("Chrome has no stdin")?;
    let mut chrome_out = BufReader::new(chrome.stdout.take().ok_or("Chrome has no stdout")?);
    let mut chrome_buf = Vec::new();
    let listener = bind(&options.socket)?;
    let mut tracker = Tracker::default();
    let mut client: Option<Client> = None;
    loop {
        tokio::select! {
            status = chrome.wait() => {
                return Err(format!("Chrome exited: {}", status.map_or_else(|e| e.to_string(), |s| s.to_string())));
            }
            frame = read_frame(&mut chrome_out, &mut chrome_buf) => {
                let Some(frame) = frame.map_err(|e| format!("Chrome's pipe: {e}"))? else {
                    return Err("Chrome closed its pipe".to_owned());
                };
                tracker.from_chrome(&frame);
                if let Some(c) = client.as_mut() {
                    let mut out = frame;
                    out.push(0);
                    if c.writer.write_all(&out).await.is_err() {
                        client = None;
                        send_detaches(&mut tracker, &mut chrome_in).await?;
                    }
                }
            }
            accepted = listener.accept(), if client.is_none() => {
                let (stream, _) = accepted.map_err(|e| format!("the socket: {e}"))?;
                send_detaches(&mut tracker, &mut chrome_in).await?;
                client = Some(Client::new(stream));
            }
            frame = async {
                match client.as_mut() {
                    Some(c) => read_frame(&mut c.reader, &mut c.buf).await,
                    None => std::future::pending().await,
                }
            } => {
                if let Ok(Some(frame)) = frame {
                    tracker.from_client(&frame);
                    let mut out = frame;
                    out.push(0);
                    chrome_in.write_all(&out).await.map_err(|e| format!("Chrome's pipe: {e}"))?;
                } else {
                    client = None;
                    send_detaches(&mut tracker, &mut chrome_in).await?;
                }
            }
        }
    }
}

async fn send_detaches(
    tracker: &mut Tracker,
    chrome_in: &mut tokio::process::ChildStdin,
) -> Result<(), String> {
    for frame in tracker.detach_all() {
        chrome_in
            .write_all(&frame)
            .await
            .map_err(|e| format!("Chrome's pipe: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::assert_is_empty
)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_command_line_names_chrome_the_profile_and_the_socket() {
        let o = parse(&args(&[
            "--chrome",
            "/c",
            "--profile",
            "/p",
            "--socket",
            "/s",
            "--xvfb",
            "/x",
        ]))
        .unwrap();
        assert_eq!(o.chrome, PathBuf::from("/c"));
        assert_eq!(o.xvfb, Some(PathBuf::from("/x")));
        assert!(
            parse(&args(&["--chrome", "/c"]))
                .unwrap_err()
                .contains("--profile is required")
        );
        assert!(
            parse(&args(&["--bogus", "1"]))
                .unwrap_err()
                .contains("unknown option")
        );
    }

    #[test]
    fn chrome_runs_headless_only_without_a_display_and_keeps_its_sandbox_and_hides_automation() {
        let headful = chrome_args(Path::new("/p"), false);
        let headless = chrome_args(Path::new("/p"), true);
        assert!(!headful.iter().any(|a| a.starts_with("--headless")));
        assert!(headless.contains(&"--headless=new".to_owned()));
        for list in [&headful, &headless] {
            assert!(list.contains(&"--user-data-dir=/p".to_owned()));
            assert!(list.contains(&"--remote-debugging-pipe".to_owned()));
            // Google's sign-in refuses a page whose `navigator.webdriver` is true, which the pipe alone turns on.
            assert!(list.contains(&"--disable-blink-features=AutomationControlled".to_owned()));
            assert!(!list.iter().any(|a| a.contains("enable-automation")));
            assert!(
                !list
                    .iter()
                    .any(|a| a.contains("no-sandbox") || a.contains("remote-debugging-port"))
            );
            assert_eq!(list.last().map(String::as_str), Some("about:blank"));
        }
    }

    /// A "Chrome" that echoes its pipe: what it reads on descriptor 3 it writes on 4.
    #[tokio::test]
    async fn a_client_of_the_socket_speaks_to_chromes_pipe_and_the_socket_is_its_groups_alone() {
        let dir = tempfile::tempdir().unwrap();
        let chrome = dir.path().join("chrome");
        std::fs::write(&chrome, "#!/bin/sh\nexec cat <&3 >&4\n").unwrap();
        std::fs::set_permissions(&chrome, std::fs::Permissions::from_mode(0o755)).unwrap();
        let options = Options {
            chrome,
            profile: dir.path().join("profile"),
            socket: dir.path().join("run/cdp.sock"),
            xvfb: None,
        };
        let host = tokio::spawn({
            let options = options.clone();
            async move { run(&options).await }
        });
        let mut stream = None;
        for _ in 0..200 {
            if let Ok(s) = UnixStream::connect(&options.socket).await {
                stream = Some(s);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let stream = stream.expect("the host binds its socket");
        let mode = std::fs::metadata(&options.socket)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o660);
        let (read, mut write) = stream.into_split();
        write
            .write_all(b"{\"id\":1,\"method\":\"Browser.getVersion\"}\0")
            .await
            .unwrap();
        let mut reader = BufReader::new(read);
        let mut buf = Vec::new();
        let frame = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            read_frame(&mut reader, &mut buf),
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap();
        assert_eq!(frame, b"{\"id\":1,\"method\":\"Browser.getVersion\"}");
        host.abort();
    }

    #[test]
    fn the_tracker_detaches_each_session_the_client_attached_once() {
        let mut t = Tracker::default();
        t.from_client(br#"{"id":1,"method":"Target.attachToBrowserTarget","params":{}}"#);
        t.from_client(br#"{"id":2,"method":"Target.attachToTarget","params":{"targetId":"T","flatten":true}}"#);
        t.from_client(br#"{"id":3,"method":"Page.navigate","params":{}}"#);
        t.from_chrome(br#"{"id":1,"result":{"sessionId":"S1"}}"#);
        t.from_chrome(br#"{"id":2,"result":{"sessionId":"S2"}}"#);
        t.from_chrome(br#"{"id":3,"result":{}}"#);
        assert_eq!(t.sessions.len(), 2);
        t.from_chrome(br#"{"method":"Target.detachedFromTarget","params":{"sessionId":"S2"}}"#);
        let frames = t.detach_all();
        assert_eq!(frames.len(), 1);
        let text = String::from_utf8(frames[0].clone()).unwrap();
        assert!(
            text.ends_with('\0') && text.contains("\"S1\"") && text.contains("detachFromTarget")
        );
        assert!(t.detach_all().is_empty());
    }
}
