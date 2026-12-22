//! The server browser end to end without Chrome: a fake browser host on a Unix socket answers the handful of CDP
//! methods the gateway and a session use, and the gateway (`browser::gateway`, `browser::http`) is driven through its
//! handle and its loopback endpoint. The confinement rules themselves are `browser::mux`'s tests.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tower::ServiceExt as _;

use crate::browser::gateway::{Browser, Connection, Unreachable, Viewing};
use crate::browser::mux::ViewerOut;
use crate::browser::{proof, setting_id};
use crate::profile::Profile;
use crate::store::sessions::{NewSession, add_session, retire_worker};
use crate::store::stored::store_value;
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_db::testdb;

const KEY: &str = "/w";
const T0: f64 = 1_800_000_000.0;

/// A browser host that answers like Chrome: sessions `S1`, `S2`… in attach order, tabs `T1`, `T2`… in creation order,
/// each creation announced to every session that turned discovery on, and `Target.getTargets` listing every tab.
async fn fake_host(stream: UnixStream) {
    let (read, mut write) = stream.into_split();
    let mut reader = BufReader::new(read);
    let (mut sessions, mut tabs, mut discovering) = (0, 0, Vec::<String>::new());
    let mut all: Vec<Value> = Vec::new();
    loop {
        let mut buf = Vec::new();
        if reader.read_until(0, &mut buf).await.unwrap_or(0) == 0 {
            return;
        }
        buf.pop();
        let msg: Value = serde_json::from_slice(&buf).unwrap();
        let id = msg["id"].clone();
        let sid = msg.get("sessionId").cloned();
        let mut out = Vec::new();
        let result = match msg["method"].as_str().unwrap() {
            "Browser.getVersion" => json!({ "product": "FakeChrome/1", "protocolVersion": "1.3" }),
            "Target.attachToBrowserTarget" | "Target.attachToTarget" => {
                sessions += 1;
                json!({ "sessionId": format!("S{sessions}") })
            }
            "Target.setDiscoverTargets" => {
                discovering.push(sid.clone().unwrap().as_str().unwrap().to_owned());
                json!({})
            }
            "Target.createTarget" => {
                tabs += 1;
                let info = json!({ "targetId": format!("T{tabs}"), "type": "page", "title": "", "url": msg["params"]["url"] });
                all.push(info.clone());
                for s in &discovering {
                    out.push(json!({ "method": "Target.targetCreated", "sessionId": s, "params": { "targetInfo": info } }));
                }
                json!({ "targetId": format!("T{tabs}") })
            }
            "Target.getTargets" => json!({ "targetInfos": all }),
            _ => json!({}),
        };
        let mut reply = json!({ "id": id, "result": result });
        if let Some(sid) = sid {
            reply["sessionId"] = sid;
        }
        out.push(reply);
        for m in out {
            let mut bytes = m.to_string().into_bytes();
            bytes.push(0);
            if write.write_all(&bytes).await.is_err() {
                return;
            }
        }
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    browser: Arc<Browser>,
}

async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let socket: PathBuf = dir.path().join("cdp.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            fake_host(stream).await;
        }
    });
    let browser = Arc::new(Browser::new(Some(socket)));
    browser.spawn();
    // The actor connects on its own: wait until it is up and Chrome told its version.
    for _ in 0..200 {
        if browser
            .snapshot()
            .await
            .is_ok_and(|s| s.up && s.version.is_some())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Rig { _dir: dir, browser }
}

async fn next(conn: &mut Connection) -> Value {
    tokio::time::timeout(Duration::from_secs(5), conn.from_chrome.recv())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn a_sessions_tab_is_its_own_through_the_real_actor() {
    let rig = rig().await;
    let mut a = rig.browser.connect("Ann").await.unwrap();
    let mut b = rig.browser.connect("Bob").await.unwrap();
    rig.browser
        .send(a.id, json!({ "id": 1, "method": "Target.createTarget", "params": { "url": "https://a.example/" } }))
        .await;
    let created = next(&mut a).await;
    assert_eq!(created, json!({ "id": 1, "result": { "targetId": "T1" } }));
    let snapshot = rig.browser.snapshot().await.unwrap();
    assert!(snapshot.up);
    assert_eq!(snapshot.tabs.len(), 1);
    assert_eq!(snapshot.tabs[0].owner.as_deref(), Some("Ann"));
    assert_eq!(snapshot.version.unwrap()["product"], "FakeChrome/1");

    rig.browser
        .send(
            b.id,
            json!({ "id": 5, "method": "Target.getTargets", "params": {} }),
        )
        .await;
    assert_eq!(
        next(&mut b).await,
        json!({ "id": 5, "result": { "targetInfos": [] } })
    );
    rig.browser
        .send(b.id, json!({ "id": 6, "method": "Target.attachToTarget", "params": { "targetId": "T1", "flatten": true } }))
        .await;
    let refused = next(&mut b).await;
    assert_eq!(refused["id"], 6);
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no tab T1 of session Bob")
    );
}

async fn open_and_watch_tab(browser: &Browser) -> (Connection, Viewing) {
    let mut conn = browser.connect("Ann").await.unwrap();
    browser
        .send(
            conn.id,
            json!({ "id": 1, "method": "Target.createTarget", "params": { "url": "about:blank" } }),
        )
        .await;
    let reply = next(&mut conn).await;
    let tab = reply["result"]["targetId"].as_str().unwrap();
    let view = browser.watch(tab).await.unwrap().unwrap();
    (conn, view)
}

#[tokio::test]
async fn stale_handles_do_not_touch_reconnected_clients_or_views() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("cdp.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let browser = Browser::new(Some(socket));
    browser.spawn();

    let (stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let old_host = tokio::spawn(fake_host(stream));
    let (old_conn, mut old_view) = open_and_watch_tab(&browser).await;
    old_host.abort();
    assert!(old_host.await.unwrap_err().is_cancelled());
    let gone = tokio::time::timeout(Duration::from_secs(5), old_view.out.recv())
        .await
        .unwrap();
    assert!(matches!(gone, Some(ViewerOut::Gone(_))));

    let (stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let new_host = tokio::spawn(fake_host(stream));
    let (mut conn, view) = open_and_watch_tab(&browser).await;
    assert_ne!(conn.id, old_conn.id);
    assert_ne!(view.id, old_view.id);

    browser.disconnect(old_conn.id).await;
    browser.unwatch(old_view.id).await;
    browser
        .send(conn.id, json!({ "id": 2, "method": "Browser.getVersion" }))
        .await;
    assert_eq!(next(&mut conn).await["result"]["product"], "FakeChrome/1");
    browser.take(view.id).await;
    let snapshot = browser.snapshot().await.unwrap();
    assert!(snapshot.tabs.iter().any(|tab| tab.held));
    new_host.abort();
    assert!(new_host.await.unwrap_err().is_cancelled());
}

#[tokio::test]
async fn without_a_socket_the_browser_is_off_and_without_a_host_it_is_down() {
    let off = Browser::new(None);
    assert_eq!(off.snapshot().await.unwrap_err(), Unreachable::Off);
    assert_eq!(off.connect("Ann").await.unwrap_err(), Unreachable::Off);
    let dir = tempfile::tempdir().unwrap();
    let down = Browser::new(Some(dir.path().join("none.sock")));
    down.spawn();
    let snapshot = down.snapshot().await.unwrap();
    assert!(!snapshot.up && snapshot.tabs.is_empty());
    assert_eq!(down.connect("Ann").await.unwrap_err(), Unreachable::Down);
}

/// The endpoint's router over a db holding workspace `/w` with sessions Ann (a worker) and Rex (an orchestrator).
async fn endpoint() -> (Rig, axum::Router, Arc<Mutex<overlord_db::Db>>) {
    let rig = rig().await;
    let db = testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    for (name, profile) in [("Ann", Profile::Worker), ("Rex", Profile::Orchestrator)] {
        add_session(
            &db,
            KEY,
            NewSession {
                name,
                profile: Some(profile),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }
    let db = Arc::new(Mutex::new(db));
    let router = crate::browser::http::router_for(
        Arc::clone(&rig.browser),
        Arc::clone(&db),
        "k".into(),
        7385,
    );
    (rig, router, db)
}

async fn get(router: &axum::Router, path: &str) -> (StatusCode, Value) {
    let res = router
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_endpoint_answers_a_live_allowed_session_with_its_own_proof_only() {
    let (_rig, router, db) = endpoint().await;
    let ann = proof("k", KEY, "Ann");
    let (status, version) = get(&router, &format!("/s/Ann/{ann}/json/version")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(version["Browser"], "FakeChrome/1");
    assert_eq!(
        version["webSocketDebuggerUrl"],
        format!("ws://127.0.0.1:7385/s/Ann/{ann}/ws")
    );
    let (status, list) = get(&router, &format!("/s/Ann/{ann}/json")).await;
    assert_eq!((status, list), (StatusCode::OK, json!([])));

    // Another session's proof, a made-up one, and a session that does not exist.
    assert_eq!(
        get(&router, &format!("/s/Bob/{ann}/json/version")).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&router, "/s/Ann/00ff/json/version").await.0,
        StatusCode::NOT_FOUND
    );
    let wrong_key = proof("other", KEY, "Ann");
    assert_eq!(
        get(&router, &format!("/s/Ann/{wrong_key}/json/version"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // An orchestrator's role is off by default; turned on, it passes.
    let rex = proof("k", KEY, "Rex");
    assert_eq!(
        get(&router, &format!("/s/Rex/{rex}/json/version")).await.0,
        StatusCode::NOT_FOUND
    );
    store_value(
        &db.lock().unwrap(),
        KEY,
        setting_id(Profile::Orchestrator),
        "on",
        T0,
    )
    .unwrap();
    assert_eq!(
        get(&router, &format!("/s/Rex/{rex}/json/version")).await.0,
        StatusCode::OK
    );

    // A worker whose role was turned off, then a retired session, are refused.
    store_value(
        &db.lock().unwrap(),
        KEY,
        setting_id(Profile::Worker),
        "off",
        T0,
    )
    .unwrap();
    assert_eq!(
        get(&router, &format!("/s/Ann/{ann}/json/version")).await.0,
        StatusCode::NOT_FOUND
    );
    store_value(
        &db.lock().unwrap(),
        KEY,
        setting_id(Profile::Worker),
        "on",
        T0,
    )
    .unwrap();
    retire_worker(&db.lock().unwrap(), KEY, "Ann", T0, false).unwrap();
    assert_eq!(
        get(&router, &format!("/s/Ann/{ann}/json/version")).await.0,
        StatusCode::NOT_FOUND
    );
}

/// Against a real Chrome (`OVERLORD_TEST_CHROME=<path>`; run with `--ignored`): the host starts it headless, the actor
/// connects, a session opens a page, another session does not see it, and the live view streams a frame and types into it.
#[tokio::test]
#[ignore = "needs a Chrome binary: OVERLORD_TEST_CHROME"]
async fn a_real_chrome_streams_a_sessions_tab_and_takes_the_users_typing() {
    use crate::browser::host::{Options, run};
    use crate::browser::mux::{Input, ViewerOut};
    let chrome = std::env::var("OVERLORD_TEST_CHROME").expect("OVERLORD_TEST_CHROME");
    let dir = tempfile::tempdir().unwrap();
    let options = Options {
        chrome: chrome.into(),
        profile: dir.path().join("profile"),
        socket: dir.path().join("cdp.sock"),
        xvfb: None,
    };
    let host = tokio::spawn({
        let options = options.clone();
        async move { run(&options).await }
    });
    let browser = Arc::new(Browser::new(Some(options.socket.clone())));
    browser.spawn();
    for _ in 0..600 {
        if browser
            .snapshot()
            .await
            .is_ok_and(|s| s.up && s.version.is_some())
        {
            break;
        }
        assert!(!host.is_finished(), "the host ended: {:?}", host.await);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut ann = browser.connect("Ann").await.unwrap();
    let mut bob = browser.connect("Bob").await.unwrap();
    let page = r#"data:text/html,<input id=i autofocus style='width:300px;height:80px' onkeydown="window.k=(window.k||'')+event.key">"#;
    browser
        .send(
            ann.id,
            json!({ "id": 1, "method": "Target.createTarget", "params": { "url": page } }),
        )
        .await;
    let created = next(&mut ann).await;
    let tab = created["result"]["targetId"].as_str().unwrap().to_owned();
    browser
        .send(
            bob.id,
            json!({ "id": 2, "method": "Target.getTargets", "params": {} }),
        )
        .await;
    let seen = next(&mut bob).await;
    assert_eq!(
        seen["result"]["targetInfos"],
        json!([]),
        "Bob must not see Ann's tab"
    );
    browser
        .send(bob.id, json!({ "id": 3, "method": "Target.attachToTarget", "params": { "targetId": tab, "flatten": true } }))
        .await;
    assert!(next(&mut bob).await["error"].is_object());
    browser
        .send(
            bob.id,
            json!({ "id": 4, "method": "Storage.getCookies", "params": {} }),
        )
        .await;
    assert!(next(&mut bob).await["error"].is_object());
    // Ann drives her own tab.
    browser
        .send(ann.id, json!({ "id": 5, "method": "Target.attachToTarget", "params": { "targetId": tab, "flatten": true } }))
        .await;
    let attached = loop {
        let m = next(&mut ann).await;
        if m["id"] == 5 {
            break m;
        }
    };
    let page_session = attached["result"]["sessionId"].as_str().unwrap().to_owned();

    let mut viewing = browser.watch(&tab).await.unwrap().unwrap();
    let frame = tokio::time::timeout(Duration::from_secs(20), viewing.out.recv())
        .await
        .unwrap()
        .unwrap();
    let ViewerOut::Frame { data, width, .. } = frame else {
        panic!("not a frame")
    };
    assert!(data.len() > 100 && width > 0.0);
    browser.ack(viewing.id, 1).await;

    browser.take(viewing.id).await;
    browser
        .input(
            viewing.id,
            Input::Mouse {
                event: "mousePressed".into(),
                x: 20.0,
                y: 20.0,
                button: "left".into(),
                click_count: 1,
                modifiers: 0,
            },
        )
        .await;
    browser
        .input(
            viewing.id,
            Input::Mouse {
                event: "mouseReleased".into(),
                x: 20.0,
                y: 20.0,
                button: "left".into(),
                click_count: 1,
                modifiers: 0,
            },
        )
        .await;
    for c in "secret-2fa".chars() {
        let key = c.to_string();
        browser
            .input(
                viewing.id,
                Input::Key {
                    event: "keyDown".into(),
                    key: key.clone(),
                    code: String::new(),
                    text: Some(key.clone()),
                    key_code: None,
                    modifiers: 0,
                },
            )
            .await;
        browser
            .input(
                viewing.id,
                Input::Key {
                    event: "keyUp".into(),
                    key,
                    code: String::new(),
                    text: None,
                    key_code: None,
                    modifiers: 0,
                },
            )
            .await;
    }
    // Ann's read of the keys the page saw waits while the user holds the tab, then answers what the user typed.
    browser
        .send(ann.id, json!({ "id": 6, "method": "Runtime.evaluate", "sessionId": page_session, "params": { "expression": "window.k" } }))
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        ann.from_chrome.try_recv().is_err(),
        "Ann's command waits while the tab is held"
    );
    browser.release(viewing.id).await;
    let answer = loop {
        let m = next(&mut ann).await;
        if m["id"] == 6 {
            break m;
        }
    };
    assert_eq!(answer["result"]["result"]["value"], "secret-2fa");
    host.abort();
}

/// Against a real Chrome (`OVERLORD_TEST_CHROME=<path>`; run with `--ignored`): omp's `browser.open` handshake, as its
/// CDP client sends it. Auto-attach to everything but pages turned on with `waitForDebuggerOnStart`, then a background
/// `createTarget`; the client waits for `Target.attachedToTarget` of the new page's tab target and never attaches it itself.
#[tokio::test]
#[ignore = "needs a Chrome binary: OVERLORD_TEST_CHROME"]
async fn a_real_chrome_attaches_the_page_omps_browser_open_creates() {
    use crate::browser::host::{Options, run};
    let chrome = std::env::var("OVERLORD_TEST_CHROME").expect("OVERLORD_TEST_CHROME");
    let dir = tempfile::tempdir().unwrap();
    let options = Options {
        chrome: chrome.into(),
        profile: dir.path().join("profile"),
        socket: dir.path().join("cdp.sock"),
        xvfb: None,
    };
    let host = tokio::spawn({
        let options = options.clone();
        async move { run(&options).await }
    });
    let browser = Arc::new(Browser::new(Some(options.socket.clone())));
    browser.spawn();
    for _ in 0..600 {
        if browser
            .snapshot()
            .await
            .is_ok_and(|s| s.up && s.version.is_some())
        {
            break;
        }
        assert!(!host.is_finished(), "the host ended: {:?}", host.await);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut ann = browser.connect("Ann").await.unwrap();
    for (id, method, params) in [
        (1, "Target.getBrowserContexts", json!({})),
        (
            2,
            "Target.setDiscoverTargets",
            json!({ "discover": true, "filter": [{}] }),
        ),
        (
            3,
            "Target.setAutoAttach",
            json!({
                "waitForDebuggerOnStart": true,
                "flatten": true,
                "autoAttach": true,
                "filter": [{ "type": "page", "exclude": true }, {}],
            }),
        ),
        (
            4,
            "Target.createTarget",
            json!({ "url": "about:blank", "background": true }),
        ),
    ] {
        browser
            .send(
                ann.id,
                json!({ "id": id, "method": method, "params": params }),
            )
            .await;
    }
    let mut created = None;
    let mut attached = None;
    for _ in 0..40 {
        let msg = tokio::time::timeout(Duration::from_secs(10), ann.from_chrome.recv())
            .await
            .expect("no message from Chrome: the client would wait for ever")
            .unwrap();
        if msg["id"] == 4 {
            created = Some(msg["result"]["targetId"].as_str().unwrap().to_owned());
        } else if msg["method"] == "Target.attachedToTarget" {
            attached = Some(
                msg["params"]["targetInfo"]["type"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
        }
        if created.is_some() && attached.is_some() {
            break;
        }
    }
    assert!(created.is_some(), "Chrome answered the creation");
    assert_eq!(
        attached.as_deref(),
        Some("tab"),
        "Chrome attaches the creating session to the new page's tab target"
    );
    host.abort();
}

/// Serves `html` to every request on a loopback port: a page with a origin WebAuthn accepts (`rpId` `localhost`).
async fn serve_page(html: String) -> u16 {
    use tokio::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let html: Arc<str> = html.into();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let html = Arc::clone(&html);
            tokio::spawn(async move {
                let mut head = [0u8; 4096];
                let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut head).await;
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{html}",
                    html.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    port
}

/// A real Chrome behind the host, with the session `Ann`'s connection and its own tab at `url`.
struct Real {
    browser: Arc<Browser>,
    host: tokio::task::JoinHandle<Result<(), String>>,
    ann: crate::browser::gateway::Connection,
    tab: String,
    page: String,
    _dir: tempfile::TempDir,
}

async fn real_chrome(url: &str) -> Real {
    use crate::browser::host::{Options, run};
    let chrome = std::env::var("OVERLORD_TEST_CHROME").expect("OVERLORD_TEST_CHROME");
    let dir = tempfile::tempdir().unwrap();
    let options = Options {
        chrome: chrome.into(),
        profile: dir.path().join("profile"),
        socket: dir.path().join("cdp.sock"),
        xvfb: None,
    };
    let host = tokio::spawn({
        let options = options.clone();
        async move { run(&options).await }
    });
    let browser = Arc::new(Browser::new(Some(options.socket.clone())));
    browser.spawn();
    for _ in 0..600 {
        if browser
            .snapshot()
            .await
            .is_ok_and(|s| s.up && s.version.is_some())
        {
            break;
        }
        assert!(!host.is_finished(), "the host ended: {:?}", host.await);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut ann = browser.connect("Ann").await.unwrap();
    browser
        .send(
            ann.id,
            json!({ "id": 1, "method": "Target.createTarget", "params": { "url": url } }),
        )
        .await;
    let created = next(&mut ann).await;
    let tab = created["result"]["targetId"].as_str().unwrap().to_owned();
    browser
        .send(ann.id, json!({ "id": 2, "method": "Target.attachToTarget", "params": { "targetId": tab, "flatten": true } }))
        .await;
    let page = loop {
        let m = next(&mut ann).await;
        if m["id"] == 2 {
            break m["result"]["sessionId"].as_str().unwrap().to_owned();
        }
    };
    Real {
        browser,
        host,
        ann,
        tab,
        page,
        _dir: dir,
    }
}

/// Waits for the tab's first frame, so the live view is attached and its input lands.
async fn first_frame(browser: &Browser, tab: &str) -> crate::browser::gateway::Viewing {
    use crate::browser::mux::ViewerOut;
    let mut viewing = browser.watch(tab).await.unwrap().unwrap();
    let frame = tokio::time::timeout(Duration::from_secs(20), viewing.out.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(frame, ViewerOut::Frame { .. }), "not a frame");
    viewing
}

fn press_at(x: f64, y: f64) -> [crate::browser::mux::Input; 2] {
    use crate::browser::mux::Input;
    ["mousePressed", "mouseReleased"].map(|event| Input::Mouse {
        event: event.into(),
        x,
        y,
        button: "left".into(),
        click_count: 1,
        modifiers: 0,
    })
}

/// The page's `document.title`, read through the owner's session once the user has handed the tab back.
async fn title_after_release(real: &mut Real, viewing: u64) -> String {
    real.browser.release(viewing).await;
    real.browser
        .send(
            real.ann.id,
            json!({ "id": 90, "method": "Runtime.evaluate", "sessionId": real.page, "params": { "expression": "document.title" } }),
        )
        .await;
    let answer = loop {
        let m = next(&mut real.ann).await;
        if m["id"] == 90 {
            break m;
        }
    };
    answer["result"]["result"]["value"]
        .as_str()
        .unwrap()
        .to_owned()
}

const LINK_PAGE: &str = r##"<!doctype html><title>waiting</title>
<a id=a href="#" style="position:absolute;left:10px;top:10px;display:block;width:300px;height:60px;background:red" onclick="document.title='clicked';return false">Try another way</a>"##;

/// Against a real Chrome (`OVERLORD_TEST_CHROME`; run with `--ignored`): a page that asks for a security key (a
/// WebAuthn `get`, as Google's 2-Step Verification does) keeps the user's click on its link landing.
#[tokio::test]
#[ignore = "needs a Chrome binary: OVERLORD_TEST_CHROME"]
async fn a_real_chrome_click_lands_while_the_page_waits_for_a_security_key() {
    let page = format!(
        "{LINK_PAGE}<script>navigator.credentials.get({{publicKey:{{challenge:new Uint8Array(32),timeout:120000,rpId:'localhost',allowCredentials:[{{type:'public-key',id:new Uint8Array(16)}}],userVerification:'discouraged'}}}}).catch(() => {{}});</script>"
    );
    let port = serve_page(page).await;
    let mut real = real_chrome(&format!("http://localhost:{port}/")).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let viewing = first_frame(&real.browser, &real.tab).await;
    real.browser.take(viewing.id).await;
    for input in press_at(40.0, 30.0) {
        real.browser.input(viewing.id, input).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(title_after_release(&mut real, viewing.id).await, "clicked");
    real.host.abort();
}

/// Against a real Chrome: a page sees `navigator.webdriver` false although the host drives Chrome over CDP's pipe.
/// Google's sign-in refuses a browser whose `navigator.webdriver` is true ("This browser or app may not be secure").
#[tokio::test]
#[ignore = "needs a Chrome binary: OVERLORD_TEST_CHROME"]
async fn a_real_chrome_page_does_not_see_navigator_webdriver() {
    let page =
        "<!doctype html><script>document.title = 'webdriver=' + navigator.webdriver;</script>"
            .to_owned();
    let port = serve_page(page).await;
    let mut real = real_chrome(&format!("http://localhost:{port}/")).await;
    let viewing = first_frame(&real.browser, &real.tab).await;
    assert_eq!(
        title_after_release(&mut real, viewing.id).await,
        "webdriver=false"
    );
    real.host.abort();
}

/// Against a real Chrome: a page's alert waits for an answer the screencast does not show. The live view reports the
/// dialog on the tab, and the user's answer (`dialog`) lets the page go on, so the next click lands.
#[tokio::test]
#[ignore = "needs a Chrome binary: OVERLORD_TEST_CHROME"]
async fn a_real_chrome_dialog_is_reported_and_answered_from_the_live_view() {
    use crate::browser::mux::Input;
    let page = format!("{LINK_PAGE}<script>setTimeout(() => alert('leave?'), 200);</script>");
    let port = serve_page(page).await;
    let mut real = real_chrome(&format!("http://localhost:{port}/")).await;
    let viewing = first_frame(&real.browser, &real.tab).await;
    real.browser.take(viewing.id).await;
    let mut shown = None;
    for _ in 0..100 {
        let tab = real
            .browser
            .snapshot()
            .await
            .unwrap()
            .tabs
            .into_iter()
            .find(|t| t.id == real.tab);
        if let Some(dialog) = tab.and_then(|t| t.dialog) {
            shown = Some(dialog);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let dialog = shown.expect("the dialog is reported on the tab");
    assert_eq!(
        (dialog.kind.as_str(), dialog.message.as_str()),
        ("alert", "leave?")
    );
    real.browser
        .input(
            viewing.id,
            Input::Dialog {
                accept: true,
                prompt_text: None,
            },
        )
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    for input in press_at(40.0, 30.0) {
        real.browser.input(viewing.id, input).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(title_after_release(&mut real, viewing.id).await, "clicked");
    real.host.abort();
}

/// Against a real Chrome: a page whose script never yields. The user's Stop ends the script, so the next click lands.
#[tokio::test]
#[ignore = "needs a Chrome binary: OVERLORD_TEST_CHROME"]
async fn a_real_chrome_stop_frees_a_page_whose_script_never_yields() {
    use crate::browser::mux::Input;
    let page =
        format!("{LINK_PAGE}<script>setTimeout(() => {{ while (true) {{}} }}, 200);</script>");
    let port = serve_page(page).await;
    let mut real = real_chrome(&format!("http://localhost:{port}/")).await;
    let viewing = first_frame(&real.browser, &real.tab).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    real.browser.take(viewing.id).await;
    real.browser.input(viewing.id, Input::Stop).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    for input in press_at(40.0, 30.0) {
        real.browser.input(viewing.id, input).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(title_after_release(&mut real, viewing.id).await, "clicked");
    real.host.abort();
}

/// Against a real Chrome: the user closes a tab an agent drives. The agent's call that waits on the held tab, and its
/// next call on the page, both fail with "closed by the user" rather than hang.
#[tokio::test]
#[ignore = "needs a Chrome binary: OVERLORD_TEST_CHROME"]
async fn a_real_chrome_user_close_answers_the_owners_calls_with_a_reason() {
    let mut real = real_chrome("about:blank").await;
    let viewing = first_frame(&real.browser, &real.tab).await;
    real.browser.take(viewing.id).await;
    real.browser
        .send(
            real.ann.id,
            json!({ "id": 7, "method": "Runtime.evaluate", "sessionId": real.page, "params": { "expression": "1" } }),
        )
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    real.browser.close(&real.tab).await;
    let queued = loop {
        let m = next(&mut real.ann).await;
        if m["id"] == 7 {
            break m;
        }
    };
    assert!(
        queued["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("closed by the user")),
        "the held call fails with the reason: {queued}"
    );
    real.browser
        .send(
            real.ann.id,
            json!({ "id": 8, "method": "Runtime.evaluate", "sessionId": real.page, "params": { "expression": "1" } }),
        )
        .await;
    let later = loop {
        let m = next(&mut real.ann).await;
        if m["id"] == 8 {
            break m;
        }
    };
    assert!(
        later["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("closed by the user")),
        "the next call fails with the reason: {later}"
    );
    real.host.abort();
}
