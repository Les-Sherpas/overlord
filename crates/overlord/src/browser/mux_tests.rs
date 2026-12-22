#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::assert_is_empty,
    clippy::needless_pass_by_value
)]

use super::*;

/// What Chrome would be sent: the messages of `outs` going upstream.
fn upstream(outs: &[Out]) -> Vec<Value> {
    outs.iter()
        .filter_map(|o| match o {
            Out::Upstream(v) => Some(v.clone()),
            _ => None,
        })
        .collect()
}

/// What `conn` is sent.
fn to_client(outs: &[Out], conn: ConnId) -> Vec<Value> {
    outs.iter()
        .filter_map(|o| match o {
            Out::Client(c, v) if *c == conn => Some(v.clone()),
            _ => None,
        })
        .collect()
}

fn only(mut msgs: Vec<Value>) -> Value {
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    msgs.remove(0)
}

fn target_info(id: &str, kind: &str) -> Value {
    json!({ "targetId": id, "type": kind, "title": id, "url": format!("https://{id}/") })
}

/// A multiplexer past its handshake with a Chrome that named its sessions after their numbers.
struct Rig {
    mux: Mux,
}

impl Rig {
    fn new() -> Rig {
        let (mut mux, first) = Mux::start(1);
        let ids: Vec<u64> = upstream(&first)
            .iter()
            .map(|m| m["id"].as_u64().unwrap())
            .collect();
        mux.upstream(
            json!({ "id": ids[0], "result": { "product": "Chrome/1", "protocolVersion": "1.3" } }),
        );
        let outs = mux.upstream(json!({ "id": ids[1], "result": { "sessionId": "DISCOVERY" } }));
        assert_eq!(upstream(&outs)[0]["method"], "Target.setDiscoverTargets");
        Rig { mux }
    }

    /// Chrome's answer to the newest upstream message with this method.
    fn connect(&mut self, session: &str) -> (ConnId, String) {
        let (conn, outs) = self.mux.connect(session);
        let attach = only(upstream(&outs));
        assert_eq!(attach["method"], "Target.attachToBrowserTarget");
        let sid = format!("BROWSER-{session}");
        self.mux
            .upstream(json!({ "id": attach["id"], "result": { "sessionId": sid } }));
        (conn, sid)
    }

    /// `session` creates a page and Chrome answers with `target`; the target is created (as the discovery session
    /// sees it) before the answer.
    fn create_tab(&mut self, conn: ConnId, sid: &str, target: &str) {
        let outs = self.mux.client(
            conn,
            json!({ "id": 1, "method": "Target.createTarget", "params": { "url": "https://x/" } }),
        );
        let create = only(upstream(&outs));
        assert_eq!(create["sessionId"], sid);
        assert_eq!(create["params"]["newWindow"], true);
        self.mux.upstream(json!({
            "method": "Target.targetCreated", "sessionId": "DISCOVERY",
            "params": { "targetInfo": target_info(target, "page") }
        }));
        let outs = self
            .mux
            .upstream(json!({ "id": create["id"], "result": { "targetId": target } }));
        assert!(!to_client(&outs, conn).is_empty());
    }

    /// `conn` asks `method` with `params` on its browser session, and Chrome answers `result`; what `conn` reads.
    fn ask(&mut self, conn: ConnId, method: &str, params: Value, result: Value) -> Value {
        let outs = self
            .mux
            .client(conn, json!({ "id": 7, "method": method, "params": params }));
        let sent = only(upstream(&outs));
        let outs = self
            .mux
            .upstream(json!({ "id": sent["id"], "result": result }));
        only(to_client(&outs, conn))
    }
}

fn error_of(outs: &[Out], conn: ConnId) -> String {
    let reply = only(to_client(outs, conn));
    assert!(
        upstream(outs).is_empty(),
        "a refused message must not reach Chrome: {outs:?}"
    );
    reply["error"]["message"].as_str().unwrap().to_owned()
}

#[test]
fn a_session_lists_only_its_own_tabs() {
    let mut rig = Rig::new();
    let (a, sa) = rig.connect("A");
    let (b, sb) = rig.connect("B");
    rig.create_tab(a, &sa, "TA");
    rig.create_tab(b, &sb, "TB");
    // A tab the user opened belongs to no session.
    rig.mux.upstream(json!({
        "method": "Target.targetCreated", "sessionId": "DISCOVERY",
        "params": { "targetInfo": target_info("TUSER", "page") }
    }));
    let all = json!({ "targetInfos": [target_info("TA", "page"), target_info("TB", "page"), target_info("TUSER", "page")] });
    let read = rig.ask(a, "Target.getTargets", json!({}), all.clone());
    let ids = |v: &Value| -> Vec<String> {
        v["result"]["targetInfos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["targetId"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids(&read), ["TA"]);
    assert_eq!(read["id"], 7, "the session's own id comes back");
    assert!(read.get("sessionId").is_none());
    assert_eq!(
        ids(&rig.ask(b, "Target.getTargets", json!({}), all)),
        ["TB"]
    );
    let tabs = rig.mux.tabs();
    let owner = |id: &str| tabs.iter().find(|t| t.id == id).unwrap().owner.clone();
    assert_eq!(
        (
            owner("TA").as_deref(),
            owner("TB").as_deref(),
            owner("TUSER")
        ),
        (Some("A"), Some("B"), None)
    );
}

#[test]
fn a_session_cannot_attach_to_activate_or_close_another_sessions_tab() {
    let mut rig = Rig::new();
    let (a, sa) = rig.connect("A");
    let (b, sb) = rig.connect("B");
    rig.create_tab(b, &sb, "TB");
    let _ = sa;
    for method in [
        "Target.attachToTarget",
        "Target.activateTarget",
        "Target.closeTarget",
        "Target.getTargetInfo",
    ] {
        let outs = rig.mux.client(
            a,
            json!({ "id": 3, "method": method, "params": { "targetId": "TB", "flatten": true } }),
        );
        let why = error_of(&outs, a);
        assert!(why.contains("no tab TB of session A"), "{method}: {why}");
    }
    // Its own tab passes.
    rig.create_tab(a, "BROWSER-A", "TA");
    let outs = rig.mux.client(a, json!({ "id": 4, "method": "Target.attachToTarget", "params": { "targetId": "TA", "flatten": true } }));
    assert_eq!(only(upstream(&outs))["params"]["targetId"], "TA");
}

#[test]
fn an_auto_attach_to_another_sessions_tab_is_detached_and_never_reported() {
    let mut rig = Rig::new();
    let (a, sa) = rig.connect("A");
    let (b, sb) = rig.connect("B");
    rig.create_tab(b, &sb, "TB");
    rig.create_tab(a, &sa, "TA");
    let attached = |target: &str, child: &str, sid: &str| {
        json!({ "method": "Target.attachedToTarget", "sessionId": sid,
                "params": { "sessionId": child, "targetInfo": target_info(target, "page"), "waitingForDebugger": true } })
    };
    let outs = rig.mux.upstream(attached("TB", "CHILD-B-FOR-A", &sa));
    assert!(to_client(&outs, a).is_empty());
    let detach = only(upstream(&outs));
    assert_eq!(detach["method"], "Target.detachFromTarget");
    assert_eq!(detach["params"]["sessionId"], "CHILD-B-FOR-A");
    // Its own tab is reported, and the child session it gets is its.
    let outs = rig.mux.upstream(attached("TA", "CHILD-A", &sa));
    let reported = only(to_client(&outs, a));
    assert!(reported.get("sessionId").is_none());
    let outs = rig.mux.client(a, json!({ "id": 9, "method": "Page.navigate", "sessionId": "CHILD-A", "params": { "url": "https://ok/" } }));
    assert_eq!(only(upstream(&outs))["sessionId"], "CHILD-A");
    // Another session's connection cannot use A's child session.
    let outs = rig.mux.client(b, json!({ "id": 9, "method": "Page.navigate", "sessionId": "CHILD-A", "params": { "url": "https://x/" } }));
    assert!(error_of(&outs, b).contains("Session with given id not found"));
}

#[test]
fn a_session_never_hears_of_another_sessions_tabs_events() {
    let mut rig = Rig::new();
    let (a, sa) = rig.connect("A");
    let (b, sb) = rig.connect("B");
    rig.create_tab(b, &sb, "TB");
    for method in ["Target.targetCreated", "Target.targetInfoChanged"] {
        let ev = |sid: &str| json!({ "method": method, "sessionId": sid, "params": { "targetInfo": target_info("TB", "page") } });
        assert!(
            to_client(&rig.mux.upstream(ev(&sa)), a).is_empty(),
            "{method}"
        );
        assert_eq!(
            to_client(&rig.mux.upstream(ev(&sb)), b).len(),
            1,
            "{method}"
        );
    }
    let outs = rig.mux.upstream(json!({ "method": "Target.targetDestroyed", "sessionId": sa, "params": { "targetId": "TB" } }));
    assert!(to_client(&outs, a).is_empty());
}

#[test]
fn what_would_read_the_profile_or_widen_a_session_is_refused() {
    let mut rig = Rig::new();
    let (a, _) = rig.connect("A");
    for method in [
        "Target.attachToBrowserTarget",
        "Target.exposeDevToolsProtocol",
        "Browser.close",
        "Browser.crash",
        "Storage.getCookies",
        "Storage.setCookies",
        "Network.getAllCookies",
        "Network.getCookies",
        "Network.setCookie",
        "Network.clearBrowserCookies",
        "DOM.setFileInputFiles",
        "Extensions.loadUnpacked",
        "Target.openDevTools",
    ] {
        let outs = rig
            .mux
            .client(a, json!({ "id": 5, "method": method, "params": {} }));
        assert!(!error_of(&outs, a).is_empty(), "{method}");
    }
    for url in [
        "file:///etc/passwd",
        "chrome://settings",
        "  FILE:///x",
        "devtools://devtools/bundled/inspector.html",
    ] {
        for method in ["Target.createTarget", "Page.navigate"] {
            let outs = rig.mux.client(
                a,
                json!({ "id": 6, "method": method, "params": { "url": url } }),
            );
            assert!(
                error_of(&outs, a).contains("web pages only"),
                "{method} {url}"
            );
        }
    }
    let outs = rig.mux.client(a, json!({ "id": 8, "method": "Browser.setDownloadBehavior", "params": { "behavior": "allow", "downloadPath": "/etc" } }));
    assert!(error_of(&outs, a).contains("downloads"));
    let outs = rig.mux.client(a, json!({ "id": 8, "method": "Input.dispatchDragEvent", "params": { "type": "drop", "x": 1, "y": 1, "data": { "files": ["/etc/passwd"], "items": [] } } }));
    assert!(error_of(&outs, a).contains("files"));
    // A page's own commands pass.
    let outs = rig.mux.client(
        a,
        json!({ "id": 9, "method": "Browser.getVersion", "params": {} }),
    );
    assert_eq!(only(upstream(&outs))["method"], "Browser.getVersion");
}

#[test]
fn a_browser_context_belongs_to_the_session_that_made_it() {
    let mut rig = Rig::new();
    let (a, _) = rig.connect("A");
    let (b, _) = rig.connect("B");
    rig.ask(
        a,
        "Target.createBrowserContext",
        json!({}),
        json!({ "browserContextId": "CTX" }),
    );
    let listed = rig.ask(
        b,
        "Target.getBrowserContexts",
        json!({}),
        json!({ "browserContextIds": ["CTX"] }),
    );
    assert_eq!(listed["result"]["browserContextIds"], json!([]));
    let outs = rig.mux.client(b, json!({ "id": 2, "method": "Target.createTarget", "params": { "url": "https://x/", "browserContextId": "CTX" } }));
    assert!(error_of(&outs, b).contains("no browser context CTX"));
    let outs = rig.mux.client(b, json!({ "id": 3, "method": "Target.disposeBrowserContext", "params": { "browserContextId": "CTX" } }));
    assert!(error_of(&outs, b).contains("no browser context CTX"));
    let outs = rig.mux.client(a, json!({ "id": 3, "method": "Target.createTarget", "params": { "url": "https://x/", "browserContextId": "CTX" } }));
    assert_eq!(only(upstream(&outs))["params"]["browserContextId"], "CTX");
}

#[test]
fn a_disposed_browser_context_is_forgotten_and_a_refused_dispose_keeps_it() {
    let mut rig = Rig::new();
    let (a, _) = rig.connect("A");
    for ctx in ["KEPT", "GONE"] {
        rig.ask(
            a,
            "Target.createBrowserContext",
            json!({}),
            json!({ "browserContextId": ctx }),
        );
    }
    let outs = rig.mux.client(a, json!({ "id": 4, "method": "Target.disposeBrowserContext", "params": { "browserContextId": "KEPT" } }));
    let sent = only(upstream(&outs));
    rig.mux.upstream(
        json!({ "id": sent["id"], "error": { "code": -32000, "message": "Failed to find context" } }),
    );
    rig.ask(
        a,
        "Target.disposeBrowserContext",
        json!({ "browserContextId": "GONE" }),
        json!({}),
    );
    assert_eq!(
        rig.mux.contexts.keys().collect::<Vec<_>>(),
        ["KEPT"],
        "a dispose Chrome answered forgets its context; one it refused keeps it"
    );
    let outs = rig.mux.client(a, json!({ "id": 5, "method": "Target.createTarget", "params": { "url": "https://x/", "browserContextId": "GONE" } }));
    assert!(error_of(&outs, a).contains("no browser context GONE"));
}

#[test]
fn a_popup_belongs_to_its_openers_session() {
    let mut rig = Rig::new();
    let (a, sa) = rig.connect("A");
    rig.create_tab(a, &sa, "TA");
    let mut popup = target_info("POP", "page");
    popup["openerId"] = json!("TA");
    rig.mux.upstream(json!({ "method": "Target.targetCreated", "sessionId": "DISCOVERY", "params": { "targetInfo": popup } }));
    let tabs = rig.mux.tabs();
    assert_eq!(
        tabs.iter()
            .find(|t| t.id == "POP")
            .unwrap()
            .owner
            .as_deref(),
        Some("A")
    );
}

#[test]
fn two_sessions_creating_at_once_each_get_their_own_tab() {
    let mut rig = Rig::new();
    let (a, sa) = rig.connect("A");
    let (b, sb) = rig.connect("B");
    let first = rig.mux.client(
        a,
        json!({ "id": 1, "method": "Target.createTarget", "params": { "url": "https://a/" } }),
    );
    let first = only(upstream(&first));
    // B's creation waits for A's answer, so Chrome's new target is known to be A's.
    let queued = rig.mux.client(
        b,
        json!({ "id": 1, "method": "Target.createTarget", "params": { "url": "https://b/" } }),
    );
    assert!(queued.is_empty());
    rig.mux.upstream(json!({ "method": "Target.targetCreated", "sessionId": "DISCOVERY", "params": { "targetInfo": target_info("TA", "page") } }));
    let outs = rig
        .mux
        .upstream(json!({ "id": first["id"], "result": { "targetId": "TA" } }));
    assert_eq!(only(to_client(&outs, a))["result"]["targetId"], "TA");
    let second = only(upstream(&outs));
    assert_eq!(second["sessionId"], sb);
    rig.mux.upstream(json!({ "method": "Target.targetCreated", "sessionId": "DISCOVERY", "params": { "targetInfo": target_info("TB", "page") } }));
    rig.mux
        .upstream(json!({ "id": second["id"], "result": { "targetId": "TB" } }));
    let owners: Vec<(String, Option<String>)> = rig
        .mux
        .tabs()
        .into_iter()
        .map(|t| (t.id, t.owner))
        .collect();
    assert_eq!(
        owners,
        [
            ("TA".into(), Some("A".into())),
            ("TB".into(), Some("B".into()))
        ]
    );
    let _ = sa;
}

#[test]
fn a_creation_chrome_refuses_does_not_block_the_next() {
    let mut rig = Rig::new();
    let (a, _) = rig.connect("A");
    let (b, _) = rig.connect("B");
    let first = only(upstream(&rig.mux.client(
        a,
        json!({ "id": 1, "method": "Target.createTarget", "params": { "url": "https://a/" } }),
    )));
    assert!(rig.mux.client(b, json!({ "id": 1, "method": "Target.createTarget", "params": { "url": "https://b/" } })).is_empty());
    let outs = rig
        .mux
        .upstream(json!({ "id": first["id"], "error": { "code": -32000, "message": "no" } }));
    assert_eq!(only(to_client(&outs, a))["error"]["message"], "no");
    assert_eq!(only(upstream(&outs))["params"]["url"], "https://b/");
}

/// Chrome announces a created page's `tab` target first and auto-attaches the creator's browser session to that tab,
/// never to the page: omp's `browser.open` waits for that `Target.attachedToTarget`.
#[test]
fn the_tab_target_of_a_created_page_is_attached_to_its_creator_only() {
    let mut rig = Rig::new();
    let (a, a_sid) = rig.connect("A");
    let (b, _) = rig.connect("B");
    let outs = rig.mux.client(
        a,
        json!({ "id": 1, "method": "Target.createTarget", "params": { "url": "https://x/", "background": true } }),
    );
    let create = only(upstream(&outs));
    let tab = json!({ "targetId": "TAB1", "type": "tab", "title": "", "url": "" });
    rig.mux.upstream(json!({
        "method": "Target.targetCreated", "sessionId": "DISCOVERY", "params": { "targetInfo": tab }
    }));
    let outs = rig.mux.upstream(json!({
        "method": "Target.attachedToTarget", "sessionId": a_sid,
        "params": { "sessionId": "TABSESSION", "targetInfo": tab, "waitingForDebugger": true }
    }));
    let attached = only(to_client(&outs, a));
    assert_eq!(attached["method"], "Target.attachedToTarget");
    assert_eq!(attached["params"]["sessionId"], "TABSESSION");
    assert!(to_client(&outs, b).is_empty());
    assert!(
        upstream(&outs).is_empty(),
        "the creator's tab must not be detached: {outs:?}"
    );
    rig.mux.upstream(json!({
        "method": "Target.targetCreated", "sessionId": "DISCOVERY",
        "params": { "targetInfo": target_info("T1", "page") }
    }));
    let outs = rig
        .mux
        .upstream(json!({ "id": create["id"], "result": { "targetId": "T1" } }));
    assert_eq!(only(to_client(&outs, a))["result"]["targetId"], "T1");

    // A tab nobody created is another's or the user's: detached at once, never reported.
    let other = json!({ "targetId": "TAB0", "type": "tab", "title": "", "url": "" });
    let outs = rig.mux.upstream(json!({
        "method": "Target.attachedToTarget", "sessionId": a_sid,
        "params": { "sessionId": "OTHERSESSION", "targetInfo": other, "waitingForDebugger": false }
    }));
    assert!(to_client(&outs, a).is_empty());
    assert_eq!(only(upstream(&outs))["method"], "Target.detachFromTarget");
}

/// A viewer on `target`, attached and streaming, its CDP session `VIEW`.
fn watch(rig: &mut Rig, target: &str) -> ViewerId {
    let (viewer, outs) = rig.mux.watch(target).unwrap();
    let attach = only(upstream(&outs));
    assert_eq!(attach["sessionId"], "DISCOVERY");
    let outs = rig
        .mux
        .upstream(json!({ "id": attach["id"], "result": { "sessionId": "VIEW" } }));
    let methods: Vec<String> = upstream(&outs)
        .iter()
        .map(|m| m["method"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        methods,
        [
            "Page.enable",
            "Emulation.setFocusEmulationEnabled",
            "Page.startScreencast"
        ]
    );
    viewer
}

#[test]
fn a_taken_tab_holds_its_sessions_messages_until_the_user_hands_it_back() {
    let mut rig = Rig::new();
    let (b, sb) = rig.connect("B");
    rig.create_tab(b, &sb, "TB");
    let outs = rig.mux.client(b, json!({ "id": 2, "method": "Target.attachToTarget", "params": { "targetId": "TB", "flatten": true } }));
    let attach = only(upstream(&outs));
    rig.mux
        .upstream(json!({ "id": attach["id"], "result": { "sessionId": "PAGE-B" } }));
    let viewer = watch(&mut rig, "TB");
    // Not held yet: the user's input goes nowhere.
    assert!(rig.mux.input(viewer, Input::Text("x".into())).is_empty());
    let taken = rig.mux.take(viewer);
    assert_eq!(upstream(&taken)[0]["method"], "Target.activateTarget");
    assert!(rig.mux.tab("TB").unwrap().held);
    // The session's commands wait; the user's go through.
    let held1 = rig.mux.client(b, json!({ "id": 10, "method": "Page.navigate", "sessionId": "PAGE-B", "params": { "url": "https://a/" } }));
    let held2 = rig.mux.client(b, json!({ "id": 11, "method": "Runtime.evaluate", "sessionId": "PAGE-B", "params": { "expression": "1" } }));
    assert!(held1.is_empty() && held2.is_empty());
    let typed = rig.mux.input(viewer, Input::Text("hunter2".into()));
    let typed = only(upstream(&typed));
    assert_eq!(
        (typed["method"].as_str(), typed["sessionId"].as_str()),
        (Some("Input.insertText"), Some("VIEW"))
    );
    let click = rig.mux.input(
        viewer,
        Input::Mouse {
            event: "mousePressed".into(),
            x: 1.0,
            y: 2.0,
            button: "left".into(),
            click_count: 1,
            modifiers: 0,
        },
    );
    assert_eq!(only(upstream(&click))["params"]["button"], "left");
    let back = rig.mux.release(viewer);
    let methods: Vec<String> = upstream(&back)
        .iter()
        .map(|m| m["method"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        methods,
        ["Page.navigate", "Runtime.evaluate"],
        "in the order the session sent them"
    );
    assert!(!rig.mux.tab("TB").unwrap().held);
    assert!(rig.mux.input(viewer, Input::Text("x".into())).is_empty());
    // After the hand back the session's messages flow again.
    let free = rig.mux.client(
        b,
        json!({ "id": 12, "method": "Page.reload", "sessionId": "PAGE-B", "params": {} }),
    );
    assert_eq!(upstream(&free).len(), 1);
}

#[test]
fn closing_the_live_view_hands_the_tab_back_and_a_gone_session_drops_what_it_held() {
    let mut rig = Rig::new();
    let (b, sb) = rig.connect("B");
    rig.create_tab(b, &sb, "TB");
    let outs = rig.mux.client(b, json!({ "id": 2, "method": "Target.attachToTarget", "params": { "targetId": "TB", "flatten": true } }));
    rig.mux.upstream(
        json!({ "id": only(upstream(&outs))["id"], "result": { "sessionId": "PAGE-B" } }),
    );
    let viewer = watch(&mut rig, "TB");
    rig.mux.take(viewer);
    rig.mux.client(b, json!({ "id": 10, "method": "Page.navigate", "sessionId": "PAGE-B", "params": { "url": "https://a/" } }));
    let outs = rig.mux.unwatch(viewer);
    let methods: Vec<String> = upstream(&outs)
        .iter()
        .map(|m| m["method"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(methods[0], "Page.navigate");
    assert!(
        methods.contains(&"Target.detachFromTarget".to_owned()),
        "the screencast session is detached"
    );
    assert!(!rig.mux.tab("TB").unwrap().held);

    let viewer = watch(&mut rig, "TB");
    rig.mux.take(viewer);
    let upstream_id = rig.mux.next_id;
    rig.mux.client(b, json!({ "id": 11, "method": "Page.navigate", "sessionId": "PAGE-B", "params": { "url": "https://a/" } }));
    rig.mux.disconnect(b);
    assert!(
        !rig.mux.pending.contains_key(&upstream_id),
        "a command never sent to Chrome cannot wait for a reply"
    );
    assert!(
        upstream(&rig.mux.release(viewer)).is_empty(),
        "a session that left sends nothing when the tab is handed back"
    );
}

#[test]
fn a_viewer_is_told_when_its_tab_closes_and_frames_are_acknowledged_by_the_viewer() {
    let mut rig = Rig::new();
    let (b, sb) = rig.connect("B");
    rig.create_tab(b, &sb, "TB");
    let viewer = watch(&mut rig, "TB");
    let outs = rig.mux.upstream(json!({
        "method": "Page.screencastFrame", "sessionId": "VIEW",
        "params": { "data": "AAAA", "sessionId": 42, "metadata": { "deviceWidth": 800.0, "deviceHeight": 600.0 } }
    }));
    assert_eq!(
        outs,
        [Out::Viewer(
            viewer,
            ViewerOut::Frame {
                data: "AAAA".into(),
                width: 800.0,
                height: 600.0,
                ack: 42
            }
        )]
    );
    let ack = only(upstream(&rig.mux.ack(viewer, 42)));
    assert_eq!(
        (ack["method"].as_str(), ack["params"]["sessionId"].as_i64()),
        (Some("Page.screencastFrameAck"), Some(42))
    );
    let outs = rig.mux.upstream(json!({ "method": "Target.targetDestroyed", "sessionId": "DISCOVERY", "params": { "targetId": "TB" } }));
    assert!(outs.contains(&Out::Viewer(
        viewer,
        ViewerOut::Gone("the tab closed".into())
    )));
    assert!(rig.mux.tab("TB").is_none());
    assert!(rig.mux.watch("TB").is_none());
}

#[test]
fn a_screencast_chrome_refused_while_the_page_loaded_starts_once_it_has_loaded() {
    let mut rig = Rig::new();
    let (b, sb) = rig.connect("B");
    rig.create_tab(b, &sb, "TB");
    let (_viewer, outs) = rig.mux.watch("TB").unwrap();
    let attach = only(upstream(&outs));
    let outs = rig
        .mux
        .upstream(json!({ "id": attach["id"], "result": { "sessionId": "VIEW" } }));
    let cast = upstream(&outs).pop().unwrap();
    rig.mux.upstream(json!({ "id": cast["id"], "sessionId": "VIEW", "error": { "code": -32000, "message": "Not attached to an active page" } }));
    let again = rig
        .mux
        .upstream(json!({ "method": "Page.loadEventFired", "sessionId": "VIEW", "params": {} }));
    let again = only(upstream(&again));
    assert_eq!(again["method"], "Page.startScreencast");
    rig.mux
        .upstream(json!({ "id": again["id"], "sessionId": "VIEW", "result": {} }));
    let later = rig
        .mux
        .upstream(json!({ "method": "Page.loadEventFired", "sessionId": "VIEW", "params": {} }));
    assert!(
        upstream(&later).is_empty(),
        "a running screencast is not started twice"
    );
}

#[test]
fn a_disconnecting_session_detaches_its_sessions_and_keeps_its_tabs() {
    let mut rig = Rig::new();
    let (a, sa) = rig.connect("A");
    rig.create_tab(a, &sa, "TA");
    let outs = rig.mux.client(a, json!({ "id": 2, "method": "Target.attachToTarget", "params": { "targetId": "TA", "flatten": true } }));
    rig.mux.upstream(
        json!({ "id": only(upstream(&outs))["id"], "result": { "sessionId": "PAGE-A" } }),
    );
    let outs = rig.mux.disconnect(a);
    let detached: Vec<String> = upstream(&outs)
        .iter()
        .map(|m| m["params"]["sessionId"].as_str().unwrap().to_owned())
        .collect();
    assert!(detached.contains(&"PAGE-A".to_owned()) && detached.contains(&sa));
    assert!(!rig.mux.has_conn(a));
    assert_eq!(rig.mux.tab("TA").unwrap().owner.as_deref(), Some("A"));
    // A reconnect of the same session sees its tab.
    let (a2, _) = rig.connect("A");
    let read = rig.ask(
        a2,
        "Target.getTargets",
        json!({}),
        json!({ "targetInfos": [target_info("TA", "page")] }),
    );
    assert_eq!(read["result"]["targetInfos"].as_array().unwrap().len(), 1);
}

#[test]
fn a_browser_attach_that_finishes_after_disconnect_is_detached() {
    let mut rig = Rig::new();
    let (conn, outs) = rig.mux.connect("A");
    let attach = only(upstream(&outs));
    assert!(
        rig.mux
            .client(conn, json!({ "id": 1, "method": "Target.getTargets" }))
            .is_empty()
    );
    assert!(rig.mux.disconnect(conn).is_empty());

    let outs = rig
        .mux
        .upstream(json!({ "id": attach["id"], "result": { "sessionId": "LATE" } }));
    let detach = only(upstream(&outs));
    assert_eq!(detach["method"], "Target.detachFromTarget");
    assert_eq!(detach["params"]["sessionId"], "LATE");
    assert!(detach.get("sessionId").is_none());
    assert!(to_client(&outs, conn).is_empty());
}

#[test]
fn disconnecting_with_a_held_creation_sends_the_next_queued_creation() {
    let mut rig = Rig::new();
    let (a, sa) = rig.connect("A");
    let (b, sb) = rig.connect("B");
    rig.create_tab(a, &sa, "TA");
    let attach = only(upstream(&rig.mux.client(
        a,
        json!({ "id": 2, "method": "Target.attachToTarget", "params": { "targetId": "TA", "flatten": true } }),
    )));
    rig.mux
        .upstream(json!({ "id": attach["id"], "result": { "sessionId": "PAGE-A" } }));
    let viewer = watch(&mut rig, "TA");
    rig.mux.take(viewer);
    let held = rig.mux.client(
        a,
        json!({ "id": 3, "method": "Target.createTarget", "sessionId": "PAGE-A", "params": { "url": "about:blank" } }),
    );
    let queued = rig.mux.client(
        b,
        json!({ "id": 4, "method": "Target.createTarget", "params": { "url": "about:blank" } }),
    );
    assert!(held.is_empty() && queued.is_empty());

    let next = only(
        upstream(&rig.mux.disconnect(a))
            .into_iter()
            .filter(|m| m["method"] == "Target.createTarget")
            .collect(),
    );
    assert_eq!(next["sessionId"], sb);
    let outs = rig
        .mux
        .upstream(json!({ "id": next["id"], "result": { "targetId": "TB" } }));
    assert_eq!(only(to_client(&outs, b))["id"], 4);
}

#[test]
fn what_a_connection_sends_before_its_browser_session_exists_waits_for_it() {
    let mut rig = Rig::new();
    let (conn, outs) = rig.mux.connect("A");
    let attach = only(upstream(&outs));
    assert!(rig.mux.client(conn, json!({ "id": 1, "method": "Target.setDiscoverTargets", "params": { "discover": true } })).is_empty());
    let outs = rig
        .mux
        .upstream(json!({ "id": attach["id"], "result": { "sessionId": "BROWSER-A" } }));
    let sent = only(upstream(&outs));
    assert_eq!(
        (sent["method"].as_str(), sent["sessionId"].as_str()),
        (Some("Target.setDiscoverTargets"), Some("BROWSER-A"))
    );
}

/// Chrome announces page `target` to the discovery session; what the multiplexer sends, with the guard's attach answered.
fn announce_page(rig: &mut Rig, target: &str, guard: &str) -> Vec<Out> {
    let outs = rig.mux.upstream(json!({
        "method": "Target.targetCreated", "sessionId": "DISCOVERY",
        "params": { "targetInfo": target_info(target, "page") }
    }));
    let attach = upstream(&outs)
        .into_iter()
        .find(|m| m["method"] == "Target.attachToTarget" && m["params"]["targetId"] == target)
        .unwrap();
    assert_eq!(attach["sessionId"], "DISCOVERY");
    rig.mux
        .upstream(json!({ "id": attach["id"], "result": { "sessionId": guard } }))
}

#[test]
fn every_page_gets_a_guard_with_a_virtual_security_key() {
    let mut rig = Rig::new();
    let outs = announce_page(&mut rig, "T1", "GUARD1");
    let methods: Vec<String> = upstream(&outs)
        .iter()
        .map(|m| m["method"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        methods,
        [
            "Page.enable",
            "WebAuthn.enable",
            "WebAuthn.addVirtualAuthenticator"
        ]
    );
    let key = &upstream(&outs)[2]["params"]["options"];
    assert_eq!(
        (
            key["isUserVerified"].as_bool(),
            key["automaticPresenceSimulation"].as_bool()
        ),
        (Some(false), Some(false)),
        "the key never answers a user-presence check, so a page's request waits without a native dialog"
    );
    let again = rig.mux.upstream(json!({
        "method": "Target.targetInfoChanged", "sessionId": "DISCOVERY",
        "params": { "targetInfo": target_info("T1", "page") }
    }));
    assert!(
        upstream(&again).is_empty(),
        "a page has one guard for its whole life"
    );
}

#[test]
fn a_session_cannot_make_the_page_ignore_the_users_input_or_use_webauthn() {
    for method in [
        "Input.setIgnoreInputEvents",
        "Overlay.setInspectMode",
        "WebAuthn.enable",
        "WebAuthn.addVirtualAuthenticator",
    ] {
        assert!(refusal(method).is_some(), "{method} must be refused");
    }
}

#[test]
fn a_dialog_the_page_opens_shows_on_its_tab_until_it_closes() {
    let mut rig = Rig::new();
    announce_page(&mut rig, "T1", "GUARD1");
    rig.mux.upstream(json!({
        "method": "Page.javascriptDialogOpening", "sessionId": "GUARD1",
        "params": { "type": "confirm", "message": "sure?", "defaultPrompt": "" }
    }));
    let dialog = rig.mux.tab("T1").unwrap().dialog.unwrap();
    assert_eq!(
        (dialog.kind.as_str(), dialog.message.as_str()),
        ("confirm", "sure?")
    );
    rig.mux.upstream(json!({
        "method": "Page.javascriptDialogClosed", "sessionId": "GUARD1", "params": { "result": true }
    }));
    assert_eq!(rig.mux.tab("T1").unwrap().dialog, None);
}

#[test]
fn closing_a_tab_by_the_user_answers_the_owners_held_call_and_later_calls_with_the_reason() {
    let mut rig = Rig::new();
    let (ann, ann_sid) = rig.connect("Ann");
    rig.create_tab(ann, &ann_sid, "T1");
    let outs = rig.mux.client(
        ann,
        json!({ "id": 2, "method": "Target.attachToTarget", "params": { "targetId": "T1", "flatten": true } }),
    );
    let attach = only(upstream(&outs));
    rig.mux
        .upstream(json!({ "id": attach["id"], "result": { "sessionId": "PAGE" } }));
    let (viewer, outs) = rig.mux.watch("T1").unwrap();
    let view_attach = only(upstream(&outs));
    rig.mux
        .upstream(json!({ "id": view_attach["id"], "result": { "sessionId": "VIEW" } }));
    rig.mux.take(viewer);
    let outs = rig.mux.client(
        ann,
        json!({ "id": 9, "method": "Runtime.evaluate", "sessionId": "PAGE", "params": { "expression": "1" } }),
    );
    assert!(
        outs.is_empty(),
        "the call waits while the user holds the tab"
    );

    let outs = rig.mux.close_by_user("T1");
    assert_eq!(only(upstream(&outs))["method"], "Target.closeTarget");
    let outs = rig.mux.upstream(json!({
        "method": "Target.targetDestroyed", "sessionId": "DISCOVERY", "params": { "targetId": "T1" }
    }));
    let held = only(to_client(&outs, ann));
    assert_eq!(held["id"], 9, "the error carries the owner's own id");
    assert!(
        held["error"]["message"]
            .as_str()
            .unwrap()
            .contains("closed by the user")
    );

    rig.mux.upstream(json!({
        "method": "Target.detachedFromTarget", "sessionId": "BROWSER-Ann", "params": { "sessionId": "PAGE" }
    }));
    let outs = rig.mux.client(
        ann,
        json!({ "id": 10, "method": "Runtime.evaluate", "sessionId": "PAGE", "params": { "expression": "1" } }),
    );
    assert!(error_of(&outs, ann).contains("closed by the user"));
}

#[test]
fn only_an_open_page_can_be_closed_by_the_user() {
    let mut rig = Rig::new();
    assert!(rig.mux.close_by_user("nope").is_empty());
}
