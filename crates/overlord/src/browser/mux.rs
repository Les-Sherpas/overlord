//! The CDP multiplexer: one upstream connection to Chrome (through the browser host's socket), many sessions' omp
//! connections, the live view's own CDP sessions. Pure state, no IO: each call returns the messages to send
//! ([`Out`]); `browser::gateway` does the sending. The rules are `docs/specs/2026-12-15-server-chrome.md`'s:
//!
//! - every omp connection gets its own browser-target CDP session (`Target.attachToBrowserTarget`); its commands without
//!   a `sessionId` go there, and what comes back on it reaches that connection alone, without the `sessionId`;
//! - a tab (a target) belongs to the session that created it, a popup to its opener's owner, a target of a browser
//!   context to that context's creator; a session sees, attaches to and acts on its own targets only;
//! - the methods in [`refusal`] are refused, whatever the session;
//! - a tab the user took over holds its owner's messages to it until the user hands it back;
//! - every tab has a guard: the gateway's own CDP session on it for its whole life, so nothing the page or a session
//!   does swallows the user's input (see [`Mux::guard_event`]).

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde_json::{Map, Value, json};

/// One omp connection of a session.
pub type ConnId = u64;
/// One live view of a tab.
pub type ViewerId = u64;

/// What to send after a call.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// To Chrome.
    Upstream(Value),
    /// To an omp connection.
    Client(ConnId, Value),
    /// To a live view.
    Viewer(ViewerId, ViewerOut),
    /// The tabs, their titles, owners or holders changed: the live views and the tab list read them again.
    Changed,
}

/// What a live view is sent.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewerOut {
    /// A screencast frame, base64 JPEG, and the page's size in CSS pixels; [`Mux::ack`] it with `ack` once sent.
    Frame {
        data: String,
        width: f64,
        height: f64,
        ack: i64,
    },
    /// The tab closed, or the browser went away.
    Gone(String),
}

/// A tab as the live view and the tab list read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: String,
    pub title: String,
    pub url: String,
    /// The session that drives it; none for a tab the user opened, or one from before overlordd's start.
    pub owner: Option<String>,
    /// The user took it over.
    pub held: bool,
    /// A JavaScript dialog the page waits on: its input is blocked until someone answers it.
    pub dialog: Option<Dialog>,
}

/// A JavaScript dialog open on a tab, as `Page.javascriptDialogOpening` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog {
    /// `alert`, `confirm`, `prompt` or `beforeunload`.
    pub kind: String,
    pub message: String,
    /// A `prompt`'s default answer.
    pub default_prompt: String,
}

/// What the user's input in a live view is, forwarded as `Input.dispatch*` while they hold the tab.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Mouse {
        event: String,
        x: f64,
        y: f64,
        button: String,
        click_count: i64,
        modifiers: i64,
    },
    Wheel {
        x: f64,
        y: f64,
        delta_x: f64,
        delta_y: f64,
        modifiers: i64,
    },
    Key {
        event: String,
        key: String,
        code: String,
        text: Option<String>,
        key_code: Option<i64>,
        modifiers: i64,
    },
    Text(String),
    /// The answer to the tab's open JavaScript dialog.
    Dialog {
        accept: bool,
        prompt_text: Option<String>,
    },
    /// Ends the script the page runs (a loop that never yields), so the page takes input again.
    Stop,
}

#[derive(Debug, Clone)]
struct Target {
    kind: String,
    title: String,
    url: String,
    owner: Option<String>,
}

#[derive(Debug)]
struct Conn {
    session: String,
    /// Its browser-target CDP session, once Chrome answered the attach.
    browser_session: Option<String>,
    /// What it sent before that.
    early: Vec<Value>,
}

#[derive(Debug)]
struct Viewer {
    target: String,
    cdp_session: Option<String>,
    /// Chrome accepted its `Page.startScreencast`: a page still loading refuses it, asked again once it loaded.
    casting: bool,
}

#[derive(Debug)]
enum Pending {
    /// An omp connection's command: its own id, and the `sessionId` it sent (none: its browser session).
    Client {
        conn: ConnId,
        id: Value,
        session_id: Option<String>,
        method: String,
        named: Named,
    },
    ConnBrowser(ConnId),
    DiscoveryAttach,
    ViewerAttach(ViewerId),
    ViewerCast(ViewerId),
    /// The guard's attach to this tab.
    GuardAttach(String),
    Version,
    Ignore,
}

/// What an omp command named in its params, kept until Chrome answers it.
#[derive(Debug)]
struct Named {
    /// The `targetId`.
    target: Option<String>,
    /// The `browserContextId`.
    context: Option<String>,
}

/// The tab ids a creation in flight would own, and whose.
#[derive(Debug)]
struct Creating {
    session: String,
    upstream_id: u64,
}

/// A client command with a pending ID but not yet sent to Chrome.
#[derive(Debug)]
struct HeldCommand {
    conn: ConnId,
    upstream_id: u64,
    msg: Value,
}

/// How many destroyed targets keep their owner, so a late `targetDestroyed` still reaches the owner.
const GONE_KEPT: usize = 512;

/// The multiplexer's whole state. A new one per upstream connection: Chrome's sessions die with it.
#[derive(Debug, Default)]
pub struct Mux {
    next_id: u64,
    next_handle: u64,
    pending: HashMap<u64, Pending>,
    targets: BTreeMap<String, Target>,
    gone: VecDeque<(String, Option<String>)>,
    contexts: HashMap<String, String>,
    conns: HashMap<ConnId, Conn>,
    browser_sessions: HashMap<String, ConnId>,
    /// An omp connection's page (or nested) CDP session: its connection and the tab it belongs to.
    children: HashMap<String, (ConnId, String)>,
    discovery: Option<String>,
    creating: Option<Creating>,
    create_queue: VecDeque<(ConnId, Value)>,
    /// The tabs the user holds: the viewer holding it and the owner's messages held meanwhile, by connection.
    held: HashMap<String, (ViewerId, Vec<HeldCommand>)>,
    viewers: HashMap<ViewerId, Viewer>,
    viewer_sessions: HashMap<String, ViewerId>,
    /// Each page tab's guard session: none while its attach is in flight.
    guards: HashMap<String, Option<String>>,
    /// A guard session's tab.
    guard_sessions: HashMap<String, String>,
    /// The JavaScript dialog open on a tab.
    dialogs: HashMap<String, Dialog>,
    /// The tabs the user closed, newest last: their owner's calls on them say so.
    closed_by_user: VecDeque<String>,
    /// The page sessions of destroyed tabs, with their tab: a call on one says why it is gone.
    gone_sessions: VecDeque<(String, String)>,
    version: Option<Value>,
}

/// The guard's virtual authenticator: the server has no security key, so a page's WebAuthn request finds this one, which
/// never sees a user's presence; the request waits unanswered until the page's own timeout, and no native "use your
/// security key" dialog (unseen in the screencast, and swallowing every click on the page) opens. Neither does a
/// `create` register a credential that would vanish with the tab.
fn absent_security_key() -> Value {
    json!({ "options": {
        "protocol": "ctap2",
        "transport": "usb",
        "hasResidentKey": true,
        "hasUserVerification": true,
        "isUserVerified": false,
        "automaticPresenceSimulation": false,
    } })
}

/// Why a method is refused to every session, whatever its params; none: it may pass on its params.
pub fn refusal(method: &str) -> Option<&'static str> {
    match method {
        "Target.attachToBrowserTarget" | "Target.exposeDevToolsProtocol" => Some(
            "a session's connection is a browser session already; a second one would see every session's tabs",
        ),
        "Target.sendMessageToTarget"
        | "Target.setRemoteLocations"
        | "Target.openDevTools"
        | "Tethering.bind"
        | "Browser.executeBrowserCommand"
        | "PWA.install" => Some("not available on the server browser"),
        "Input.setIgnoreInputEvents" | "Overlay.setInspectMode" => Some(
            "the user's input to a tab must always land: a session never makes the page ignore it or capture it",
        ),
        m if m.starts_with("WebAuthn.") => Some(
            "the server browser has no security key: every tab's WebAuthn requests wait unanswered, so a page's \
             security-key prompt never blocks the user's input",
        ),
        "DOM.setFileInputFiles" => Some(
            "uploads are not available on the server browser: it reads its own disk, never the session's",
        ),
        m if m.starts_with("Extensions.") => {
            Some("the server browser's extensions are not a session's")
        }
        "Browser.close" | "Browser.crash" | "Browser.crashGpuProcess" => {
            Some("the server browser is shared: a session never closes it")
        }
        "Storage.getCookies"
        | "Storage.setCookies"
        | "Storage.clearCookies"
        | "Network.getAllCookies"
        | "Network.getCookies"
        | "Network.setCookie"
        | "Network.setCookies"
        | "Network.deleteCookies"
        | "Network.clearBrowserCookies" => Some(
            "the server browser's cookies are the user's sign-ins: a session uses them through pages, never reads or writes the jar",
        ),
        _ => None,
    }
}

/// URL schemes a session never opens: the browser's own files and pages.
fn refused_url(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    [
        "file:",
        "chrome:",
        "chrome-untrusted:",
        "devtools:",
        "view-source:",
        "chrome-extension:",
    ]
    .iter()
    .any(|scheme| lower.starts_with(scheme))
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

impl Mux {
    /// A fresh multiplexer and what to send Chrome first: the browser's version, and the discovery session.
    pub fn start(next_handle: u64) -> (Mux, Vec<Out>) {
        let mut mux = Mux {
            next_id: 1,
            next_handle,
            ..Mux::default()
        };
        let version = mux.request(Pending::Version, "Browser.getVersion", json!({}), None);
        let attach = mux.request(
            Pending::DiscoveryAttach,
            "Target.attachToBrowserTarget",
            json!({}),
            None,
        );
        (mux, vec![version, attach])
    }

    /// The next downstream handle, carried forward by the gateway when it reconnects.
    pub(super) fn next_handle(&self) -> u64 {
        self.next_handle
    }

    fn allocate_handle(&mut self) -> u64 {
        let handle = self.next_handle;
        self.next_handle += 1;
        handle
    }

    #[allow(clippy::needless_pass_by_value)]
    fn request(
        &mut self,
        pending: Pending,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Out {
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(id, pending);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let (Some(session), Some(obj)) = (session, msg.as_object_mut()) {
            obj.insert("sessionId".into(), Value::String(session.to_owned()));
        }
        Out::Upstream(msg)
    }

    /// `Browser.getVersion`'s answer, once Chrome gave it.
    pub fn version(&self) -> Option<&Value> {
        self.version.as_ref()
    }

    /// The open tabs (page targets), with their owners and whether the user holds them.
    pub fn tabs(&self) -> Vec<Tab> {
        self.targets
            .iter()
            .filter(|(_, t)| t.kind == "page")
            .map(|(id, t)| Tab {
                id: id.clone(),
                title: t.title.clone(),
                url: t.url.clone(),
                owner: t.owner.clone(),
                held: self.held.contains_key(id),
                dialog: self.dialogs.get(id).cloned(),
            })
            .collect()
    }

    /// The tab `id`, when open.
    pub fn tab(&self, id: &str) -> Option<Tab> {
        self.tabs().into_iter().find(|t| t.id == id)
    }

    fn owner_of(&self, target: &str) -> Option<&str> {
        match self.targets.get(target) {
            Some(t) => t.owner.as_deref(),
            None => self
                .gone
                .iter()
                .find(|(id, _)| id == target)
                .and_then(|(_, owner)| owner.as_deref()),
        }
    }

    /// The target `info` names, recorded at its first sight with the owner the rules give it; updated after.
    fn see_target(&mut self, info: &Value) -> Option<String> {
        let id = str_of(info, "targetId")?.to_owned();
        let kind = str_of(info, "type").unwrap_or_default().to_owned();
        let title = str_of(info, "title").unwrap_or_default().to_owned();
        let url = str_of(info, "url").unwrap_or_default().to_owned();
        if let Some(t) = self.targets.get_mut(&id) {
            t.title = title;
            t.url = url;
            return Some(id);
        }
        let owner = str_of(info, "openerId")
            .and_then(|opener| self.owner_of(opener))
            .map(str::to_owned)
            .or_else(|| {
                str_of(info, "browserContextId").and_then(|ctx| self.contexts.get(ctx).cloned())
            })
            .or_else(|| {
                // Chrome announces a creation's `tab` target before its page, and auto-attach reports the tab: both
                // belong to the creator, or its `Target.attachedToTarget` would be taken for a foreign tab's.
                (kind == "page" || kind == "tab")
                    .then(|| self.creating.as_ref().map(|c| c.session.clone()))
                    .flatten()
            });
        self.targets.insert(
            id.clone(),
            Target {
                kind,
                title,
                url,
                owner,
            },
        );
        Some(id)
    }

    /// An omp page session ended: its tab is remembered, so a late call on it can say why it is gone.
    fn forget_child(&mut self, sid: &str) {
        if let Some((_, tab)) = self.children.remove(sid) {
            self.gone_sessions.push_back((sid.to_owned(), tab));
            while self.gone_sessions.len() > GONE_KEPT {
                self.gone_sessions.pop_front();
            }
        }
    }

    fn forget_target(&mut self, id: &str) {
        if let Some(t) = self.targets.remove(id) {
            self.gone.push_back((id.to_owned(), t.owner));
            while self.gone.len() > GONE_KEPT {
                self.gone.pop_front();
            }
        }
    }

    // ── omp connections ─────────────────────────────────────────────────────────────────────────────────────────

    /// A session's omp connected: its id, and the attach of its browser session.
    pub fn connect(&mut self, session: &str) -> (ConnId, Vec<Out>) {
        let conn = self.allocate_handle();
        self.conns.insert(
            conn,
            Conn {
                session: session.to_owned(),
                browser_session: None,
                early: Vec::new(),
            },
        );
        let attach = self.request(
            Pending::ConnBrowser(conn),
            "Target.attachToBrowserTarget",
            json!({}),
            None,
        );
        (conn, vec![attach])
    }

    /// The connection went: its CDP sessions are detached, queued and held messages dropped, and tabs kept open.
    pub fn disconnect(&mut self, conn: ConnId) -> Vec<Out> {
        let Some(c) = self.conns.remove(&conn) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let children: Vec<String> = self
            .children
            .iter()
            .filter(|(_, (owner, _))| *owner == conn)
            .map(|(sid, _)| sid.clone())
            .collect();
        for sid in children {
            self.children.remove(&sid);
            if let Some(bs) = &c.browser_session {
                out.push(self.request(
                    Pending::Ignore,
                    "Target.detachFromTarget",
                    json!({ "sessionId": sid }),
                    Some(&bs.clone()),
                ));
            }
        }
        if let Some(bs) = &c.browser_session {
            self.browser_sessions.remove(bs);
            out.push(self.request(
                Pending::Ignore,
                "Target.detachFromTarget",
                json!({ "sessionId": bs }),
                None,
            ));
        }
        self.create_queue.retain(|(c, _)| *c != conn);
        let creating = self.creating.as_ref().map(|creating| creating.upstream_id);
        let mut abandoned_creation = false;
        for (_, queue) in self.held.values_mut() {
            queue.retain(|queued| {
                if queued.conn != conn {
                    return true;
                }
                self.pending.remove(&queued.upstream_id);
                abandoned_creation |= creating == Some(queued.upstream_id);
                false
            });
        }
        // Keep ConnBrowser so its reply can detach an attach that finishes after disconnect.
        for p in self.pending.values_mut() {
            if matches!(p, Pending::Client { conn: c, .. } if *c == conn) {
                *p = Pending::Ignore;
            }
        }
        if abandoned_creation {
            out.extend(self.created(None));
        }
        out
    }

    fn error_to(conn: ConnId, id: &Value, session_id: Option<&str>, message: &str) -> Out {
        let mut msg = json!({ "id": id, "error": { "code": -32000, "message": message } });
        if let (Some(sid), Some(obj)) = (session_id, msg.as_object_mut()) {
            obj.insert("sessionId".into(), Value::String(sid.to_owned()));
        }
        Out::Client(conn, msg)
    }

    /// Why `conn`'s `params` name what is not its session's; none when they name only its own.
    fn foreign_param(
        &self,
        conn: ConnId,
        session: &str,
        method: &str,
        params: &Value,
    ) -> Option<String> {
        if let Some(target) = str_of(params, "targetId") {
            if self.closed_by_user.iter().any(|id| id == target) {
                return Some(format!("tab {target} was closed by the user"));
            }
            if self.targets.get(target).and_then(|t| t.owner.as_deref()) != Some(session) {
                return Some(format!("no tab {target} of session {session}"));
            }
        }
        if let Some(sid) = str_of(params, "sessionId")
            && self.children.get(sid).is_none_or(|(c, _)| *c != conn)
        {
            return Some(format!("no session {sid} of this connection"));
        }
        if let Some(ctx) = str_of(params, "browserContextId")
            && self.contexts.get(ctx).map(String::as_str) != Some(session)
        {
            return Some(format!("no browser context {ctx} of session {session}"));
        }
        if str_of(params, "url").is_some_and(refused_url) {
            return Some(
                "the server browser opens web pages only, never its own files or pages".to_owned(),
            );
        }
        if method.ends_with(".setDownloadBehavior") && params.get("downloadPath").is_some() {
            return Some("downloads are not available on the server browser".to_owned());
        }
        if method == "Input.dispatchDragEvent"
            && params
                .pointer("/data/files")
                .and_then(Value::as_array)
                .is_some_and(|files| !files.is_empty())
        {
            return Some(
                "dropping files is not available on the server browser: it reads its own disk, never the session's"
                    .to_owned(),
            );
        }
        None
    }

    /// One message from `conn`'s omp.
    pub fn client(&mut self, conn: ConnId, msg: Value) -> Vec<Out> {
        let Some(c) = self.conns.get_mut(&conn) else {
            return Vec::new();
        };
        let Some(browser_session) = c.browser_session.clone() else {
            c.early.push(msg);
            return Vec::new();
        };
        let session = c.session.clone();
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        let method = str_of(&msg, "method").unwrap_or_default().to_owned();
        let session_id = str_of(&msg, "sessionId").map(str::to_owned);
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        if let Some(why) = refusal(&method) {
            return vec![Self::error_to(conn, &id, session_id.as_deref(), why)];
        }
        // The tab the message acts on: its page session's, or the browser-level command's `targetId`.
        let tab = match &session_id {
            Some(sid) => match self.children.get(sid) {
                Some((owner, tab)) if *owner == conn => Some(tab.clone()),
                _ => {
                    if let Some((_, tab)) = self.gone_sessions.iter().find(|(s, _)| s == sid)
                        && self.closed_by_user.iter().any(|t| t == tab)
                    {
                        return vec![Self::error_to(
                            conn,
                            &id,
                            session_id.as_deref(),
                            &format!("tab {tab} was closed by the user"),
                        )];
                    }
                    return vec![Self::error_to(
                        conn,
                        &id,
                        session_id.as_deref(),
                        &format!("Session with given id not found: {sid}"),
                    )];
                }
            },
            None => str_of(&params, "targetId").map(str::to_owned),
        };
        if let Some(tab) = &tab
            && self.closed_by_user.iter().any(|t| t == tab)
        {
            return vec![Self::error_to(
                conn,
                &id,
                session_id.as_deref(),
                &format!("tab {tab} was closed by the user"),
            )];
        }
        if let Some(why) = self.foreign_param(conn, &session, &method, &params) {
            return vec![Self::error_to(conn, &id, session_id.as_deref(), &why)];
        }
        if method == "Target.createTarget" && self.creating.is_some() {
            self.create_queue.push_back((conn, msg));
            return Vec::new();
        }
        let mut params = params;
        if method == "Target.createTarget"
            && let Some(obj) = params.as_object_mut()
        {
            // Each session's tab is a window of its own: a background tab paints no frame for the live view.
            obj.entry("newWindow").or_insert(Value::Bool(true));
        }
        let upstream_id = self.next_id;
        self.next_id += 1;
        self.pending.insert(
            upstream_id,
            Pending::Client {
                conn,
                id,
                session_id: session_id.clone(),
                method: method.clone(),
                named: Named {
                    target: str_of(&params, "targetId").map(str::to_owned),
                    context: str_of(&params, "browserContextId").map(str::to_owned),
                },
            },
        );
        let mut forward = Map::new();
        forward.insert("id".into(), json!(upstream_id));
        forward.insert("method".into(), Value::String(method.clone()));
        forward.insert("params".into(), params);
        forward.insert(
            "sessionId".into(),
            Value::String(session_id.unwrap_or(browser_session)),
        );
        if method == "Target.createTarget" {
            self.creating = Some(Creating {
                session,
                upstream_id,
            });
        }
        let forward = Value::Object(forward);
        if let Some(tab) = tab
            && let Some((_, queue)) = self.held.get_mut(&tab)
        {
            queue.push(HeldCommand {
                conn,
                upstream_id,
                msg: forward,
            });
            return Vec::new();
        }
        vec![Out::Upstream(forward)]
    }

    // ── Chrome's messages ───────────────────────────────────────────────────────────────────────────────────────

    /// One message from Chrome.
    pub fn upstream(&mut self, msg: Value) -> Vec<Out> {
        match msg.get("id").and_then(Value::as_u64) {
            Some(id) => self.response(id, msg),
            None => self.event(msg),
        }
    }

    fn response(&mut self, id: u64, msg: Value) -> Vec<Out> {
        let Some(pending) = self.pending.remove(&id) else {
            return Vec::new();
        };
        let result = msg.get("result");
        let mut out = Vec::new();
        if self.creating.as_ref().is_some_and(|c| c.upstream_id == id) {
            out.extend(self.created(result.and_then(|r| str_of(r, "targetId"))));
        }
        match pending {
            Pending::Ignore => {}
            Pending::Version => self.version = result.cloned(),
            Pending::DiscoveryAttach => {
                if let Some(sid) = result.and_then(|r| str_of(r, "sessionId")) {
                    self.discovery = Some(sid.to_owned());
                    out.push(self.request(
                        Pending::Ignore,
                        "Target.setDiscoverTargets",
                        json!({ "discover": true }),
                        Some(sid),
                    ));
                }
            }
            Pending::ConnBrowser(conn) => {
                let Some(sid) = result
                    .and_then(|r| str_of(r, "sessionId"))
                    .map(str::to_owned)
                else {
                    return out;
                };
                let Some(c) = self.conns.get_mut(&conn) else {
                    out.push(self.request(
                        Pending::Ignore,
                        "Target.detachFromTarget",
                        json!({ "sessionId": sid }),
                        None,
                    ));
                    return out;
                };
                c.browser_session = Some(sid.clone());
                let early = std::mem::take(&mut c.early);
                self.browser_sessions.insert(sid, conn);
                for m in early {
                    out.extend(self.client(conn, m));
                }
            }
            Pending::ViewerAttach(viewer) => {
                let Some(sid) = result
                    .and_then(|r| str_of(r, "sessionId"))
                    .map(str::to_owned)
                else {
                    out.push(Out::Viewer(
                        viewer,
                        ViewerOut::Gone("the tab could not be watched".into()),
                    ));
                    return out;
                };
                match self.viewers.get_mut(&viewer) {
                    Some(v) => {
                        v.cdp_session = Some(sid.clone());
                        self.viewer_sessions.insert(sid.clone(), viewer);
                        out.push(self.request(
                            Pending::Ignore,
                            "Page.enable",
                            json!({}),
                            Some(&sid),
                        ));
                        // The user types into a page whose window may not hold the display's focus (one window per
                        // session's tab): the page behaves as focused while watched.
                        out.push(self.request(
                            Pending::Ignore,
                            "Emulation.setFocusEmulationEnabled",
                            json!({ "enabled": true }),
                            Some(&sid),
                        ));
                        out.push(self.start_cast(viewer, &sid));
                    }
                    None => out.push(self.detach_from_discovery(&sid)),
                }
            }
            Pending::ViewerCast(viewer) => {
                if let Some(v) = self.viewers.get_mut(&viewer)
                    && result.is_none()
                {
                    v.casting = false;
                }
            }
            Pending::GuardAttach(target) => {
                let sid = result
                    .and_then(|r| str_of(r, "sessionId"))
                    .map(str::to_owned);
                match sid {
                    Some(sid) if self.guards.contains_key(&target) => {
                        out.extend(self.guard_attached(&target, &sid));
                    }
                    Some(sid) => out.push(self.detach_from_discovery(&sid)),
                    None => {
                        self.guards.remove(&target);
                    }
                }
            }
            Pending::Client {
                conn,
                id,
                session_id,
                method,
                named,
            } => {
                out.extend(self.client_reply(conn, msg, id, session_id.as_deref(), &method, named));
            }
        }
        out
    }

    /// Chrome's answer `msg` to omp connection `conn`'s command `method`: under the id and `sessionId` the connection
    /// sent, its `result` filtered for what the connection may see. None when the connection is gone.
    fn client_reply(
        &mut self,
        conn: ConnId,
        msg: Value,
        id: Value,
        session_id: Option<&str>,
        method: &str,
        named: Named,
    ) -> Option<Out> {
        let session = self.conns.get(&conn).map(|c| c.session.clone())?;
        let mut reply = msg;
        if let Some(obj) = reply.as_object_mut() {
            obj.insert("id".into(), id);
            match session_id {
                Some(sid) => {
                    obj.insert("sessionId".into(), Value::String(sid.to_owned()));
                }
                None => {
                    obj.remove("sessionId");
                }
            }
            if let Some(result) = obj.get_mut("result") {
                self.filter_result(conn, &session, method, named, result);
            }
        }
        Some(Out::Client(conn, reply))
    }

    /// A creation answered (`target`: the tab it made, none on a refusal): the tab is its creator's, and the next
    /// queued creation goes.
    fn created(&mut self, target: Option<&str>) -> Vec<Out> {
        let mut out = Vec::new();
        if let (Some(target), Some(creating)) = (target, self.creating.take()) {
            match self.targets.get_mut(target) {
                Some(t) => t.owner = Some(creating.session),
                None => {
                    self.targets.insert(
                        target.to_owned(),
                        Target {
                            kind: "page".into(),
                            title: String::new(),
                            url: String::new(),
                            owner: Some(creating.session),
                        },
                    );
                }
            }
            out.push(Out::Changed);
        }
        self.creating = None;
        while self.creating.is_none()
            && let Some((next, queued)) = self.create_queue.pop_front()
        {
            out.extend(self.client(next, queued));
        }
        out
    }

    /// A command's result as `session` may read it: only its own targets and contexts, its attaches and contexts
    /// recorded. CDP has no event for a context's end: it ends with its `disposeBrowserContext` or the connection.
    fn filter_result(
        &mut self,
        conn: ConnId,
        session: &str,
        method: &str,
        named: Named,
        result: &mut Value,
    ) {
        match method {
            "Target.getTargets" => {
                if let Some(Value::Array(infos)) = result.get_mut("targetInfos") {
                    for info in infos.iter() {
                        self.see_target(info);
                    }
                    infos.retain(|info| {
                        str_of(info, "targetId").and_then(|id| self.owner_of(id)) == Some(session)
                    });
                }
            }
            "Target.getBrowserContexts" => {
                if let Some(Value::Array(ids)) = result.get_mut("browserContextIds") {
                    ids.retain(|id| {
                        id.as_str()
                            .and_then(|ctx| self.contexts.get(ctx))
                            .map(String::as_str)
                            == Some(session)
                    });
                }
            }
            "Target.createBrowserContext" => {
                if let Some(ctx) = str_of(result, "browserContextId") {
                    self.contexts.insert(ctx.to_owned(), session.to_owned());
                }
            }
            "Target.disposeBrowserContext" => {
                if let Some(ctx) = named.context {
                    self.contexts.remove(&ctx);
                }
            }
            "Target.attachToTarget" => {
                // The target was checked to be the session's when the command passed; its `attachedToTarget` event,
                // which Chrome sends first, usually recorded the attach already.
                if let (Some(sid), Some(target)) = (str_of(result, "sessionId"), named.target) {
                    self.children
                        .entry(sid.to_owned())
                        .or_insert((conn, target));
                }
            }
            _ => {}
        }
    }

    fn detach_from_discovery(&mut self, sid: &str) -> Out {
        let discovery = self.discovery.clone();
        self.request(
            Pending::Ignore,
            "Target.detachFromTarget",
            json!({ "sessionId": sid }),
            discovery.as_deref(),
        )
    }

    fn event(&mut self, msg: Value) -> Vec<Out> {
        let Some(sid) = str_of(&msg, "sessionId").map(str::to_owned) else {
            return Vec::new();
        };
        let method = str_of(&msg, "method").unwrap_or_default().to_owned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        if self.discovery.as_deref() == Some(sid.as_str()) {
            return self.discovery_event(&method, &params);
        }
        if let Some(&viewer) = self.viewer_sessions.get(&sid) {
            return self.viewer_event(viewer, &sid, &method, &params);
        }
        if let Some(target) = self.guard_sessions.get(&sid).cloned() {
            return self.guard_event(&target, &sid, &method, &params);
        }
        if let Some(&conn) = self.browser_sessions.get(&sid) {
            return self.conn_browser_event(conn, &sid, &method, &params, msg);
        }
        if let Some((conn, tab)) = self.children.get(&sid).cloned() {
            if method == "Target.attachedToTarget"
                && let Some(child) = str_of(&params, "sessionId")
            {
                if let Some(info) = params.get("targetInfo")
                    && let Some(id) = self.see_target(info)
                    && let Some(t) = self.targets.get_mut(&id)
                    && t.owner.is_none()
                {
                    t.owner = self.conns.get(&conn).map(|c| c.session.clone());
                }
                self.children.insert(child.to_owned(), (conn, tab));
            }
            if method == "Target.detachedFromTarget"
                && let Some(child) = str_of(&params, "sessionId")
            {
                self.forget_child(child);
            }
            return vec![Out::Client(conn, msg)];
        }
        Vec::new()
    }

    fn discovery_event(&mut self, method: &str, params: &Value) -> Vec<Out> {
        match method {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                let mut out = vec![Out::Changed];
                if let Some(info) = params.get("targetInfo")
                    && let Some(id) = self.see_target(info)
                {
                    out.extend(self.guard(&id));
                }
                out
            }
            "Target.detachedFromTarget" => {
                if let Some(sid) = str_of(params, "sessionId")
                    && let Some(target) = self.guard_sessions.remove(sid)
                {
                    self.guards.remove(&target);
                    if self.dialogs.remove(&target).is_some() {
                        return vec![Out::Changed];
                    }
                }
                Vec::new()
            }
            "Target.targetDestroyed" => {
                let Some(id) = str_of(params, "targetId").map(str::to_owned) else {
                    return Vec::new();
                };
                self.forget_target(&id);
                let mut out = vec![Out::Changed];
                let reason = if self.closed_by_user.iter().any(|t| *t == id) {
                    format!("tab {id} was closed by the user")
                } else {
                    format!("tab {id} closed")
                };
                if let Some((_, queued)) = self.held.remove(&id) {
                    for command in queued {
                        if let Some(Pending::Client { id, session_id, .. }) =
                            self.pending.remove(&command.upstream_id)
                        {
                            out.push(Self::error_to(
                                command.conn,
                                &id,
                                session_id.as_deref(),
                                &reason,
                            ));
                        }
                    }
                }
                self.dialogs.remove(&id);
                if let Some(Some(sid)) = self.guards.remove(&id) {
                    self.guard_sessions.remove(&sid);
                }
                let watching: Vec<ViewerId> = self
                    .viewers
                    .iter()
                    .filter(|(_, v)| v.target == id)
                    .map(|(viewer, _)| *viewer)
                    .collect();
                for viewer in watching {
                    if let Some(v) = self.viewers.remove(&viewer)
                        && let Some(sid) = v.cdp_session
                    {
                        self.viewer_sessions.remove(&sid);
                    }
                    out.push(Out::Viewer(
                        viewer,
                        ViewerOut::Gone("the tab closed".into()),
                    ));
                }
                out
            }
            _ => Vec::new(),
        }
    }

    // ── the guard ───────────────────────────────────────────────────────────────────────────────────────────────

    /// The guard's attach to page tab `target`, unless it has one.
    fn guard(&mut self, target: &str) -> Option<Out> {
        let discovery = self.discovery.clone()?;
        if self.guards.contains_key(target)
            || self.targets.get(target).is_none_or(|t| t.kind != "page")
        {
            return None;
        }
        self.guards.insert(target.to_owned(), None);
        Some(self.request(
            Pending::GuardAttach(target.to_owned()),
            "Target.attachToTarget",
            json!({ "targetId": target, "flatten": true }),
            Some(&discovery),
        ))
    }

    /// The guard's session `sid` on `target` is open: it learns of the page's JavaScript dialogs, and its virtual
    /// security key keeps WebAuthn from opening a native dialog. Both last while the session does, so it stays attached.
    fn guard_attached(&mut self, target: &str, sid: &str) -> Vec<Out> {
        self.guards.insert(target.to_owned(), Some(sid.to_owned()));
        self.guard_sessions
            .insert(sid.to_owned(), target.to_owned());
        let mut out = vec![
            self.request(Pending::Ignore, "Page.enable", json!({}), Some(sid)),
            self.request(
                Pending::Ignore,
                "WebAuthn.enable",
                json!({ "enableUI": false }),
                Some(sid),
            ),
            self.request(
                Pending::Ignore,
                "WebAuthn.addVirtualAuthenticator",
                absent_security_key(),
                Some(sid),
            ),
        ];
        if self.held.contains_key(target) {
            out.extend(self.guard_take(sid));
        }
        out
    }

    /// What the guard does when the user takes the tab over: a page paused in the debugger (a session's breakpoint or
    /// `Debugger.pause`) handles no input, so it resumes it, and every pause while the tab is held.
    fn guard_take(&mut self, sid: &str) -> Vec<Out> {
        vec![
            self.request(Pending::Ignore, "Debugger.enable", json!({}), Some(sid)),
            self.request(Pending::Ignore, "Debugger.resume", json!({}), Some(sid)),
        ]
    }

    /// One event on `target`'s guard session `sid`.
    fn guard_event(&mut self, target: &str, sid: &str, method: &str, params: &Value) -> Vec<Out> {
        match method {
            "Page.javascriptDialogOpening" => {
                self.dialogs.insert(
                    target.to_owned(),
                    Dialog {
                        kind: str_of(params, "type").unwrap_or_default().to_owned(),
                        message: str_of(params, "message").unwrap_or_default().to_owned(),
                        default_prompt: str_of(params, "defaultPrompt")
                            .unwrap_or_default()
                            .to_owned(),
                    },
                );
                vec![Out::Changed]
            }
            "Page.javascriptDialogClosed" => {
                if self.dialogs.remove(target).is_some() {
                    vec![Out::Changed]
                } else {
                    Vec::new()
                }
            }
            "Debugger.paused" if self.held.contains_key(target) => {
                vec![self.request(Pending::Ignore, "Debugger.resume", json!({}), Some(sid))]
            }
            _ => Vec::new(),
        }
    }

    fn guard_session(&self, target: &str) -> Option<String> {
        self.guards.get(target).cloned().flatten()
    }

    /// The user closes tab `target` from the Browser page, whoever drives it. Its owner's calls on it then fail with
    /// "closed by the user" (see [`Mux::foreign_param`]) and its queued messages are answered the same way.
    pub fn close_by_user(&mut self, target: &str) -> Vec<Out> {
        let Some(discovery) = self.discovery.clone() else {
            return Vec::new();
        };
        if self.targets.get(target).is_none_or(|t| t.kind != "page") {
            return Vec::new();
        }
        self.closed_by_user.push_back(target.to_owned());
        while self.closed_by_user.len() > GONE_KEPT {
            self.closed_by_user.pop_front();
        }
        vec![self.request(
            Pending::Ignore,
            "Target.closeTarget",
            json!({ "targetId": target }),
            Some(&discovery),
        )]
    }

    fn start_cast(&mut self, viewer: ViewerId, sid: &str) -> Out {
        if let Some(v) = self.viewers.get_mut(&viewer) {
            v.casting = true;
        }
        self.request(
            Pending::ViewerCast(viewer),
            "Page.startScreencast",
            json!({ "format": "jpeg", "quality": 70, "maxWidth": 1440, "maxHeight": 900 }),
            Some(sid),
        )
    }

    fn viewer_event(
        &mut self,
        viewer: ViewerId,
        sid: &str,
        method: &str,
        params: &Value,
    ) -> Vec<Out> {
        if matches!(method, "Page.loadEventFired" | "Page.frameStoppedLoading")
            && self.viewers.get(&viewer).is_some_and(|v| !v.casting)
        {
            return vec![self.start_cast(viewer, sid)];
        }
        if method != "Page.screencastFrame" {
            return Vec::new();
        }
        let meta = params.get("metadata").cloned().unwrap_or(Value::Null);
        let num = |key: &str| meta.get(key).and_then(Value::as_f64).unwrap_or_default();
        vec![Out::Viewer(
            viewer,
            ViewerOut::Frame {
                data: str_of(params, "data").unwrap_or_default().to_owned(),
                width: num("deviceWidth"),
                height: num("deviceHeight"),
                ack: params
                    .get("sessionId")
                    .and_then(Value::as_i64)
                    .unwrap_or_default(),
            },
        )]
    }

    fn conn_browser_event(
        &mut self,
        conn: ConnId,
        browser_session: &str,
        method: &str,
        params: &Value,
        mut msg: Value,
    ) -> Vec<Out> {
        let Some(session) = self.conns.get(&conn).map(|c| c.session.clone()) else {
            return Vec::new();
        };
        let own = |mux: &Mux, id: Option<&str>| {
            id.and_then(|id| mux.owner_of(id)) == Some(session.as_str())
        };
        let forward = match method {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                let id = params
                    .get("targetInfo")
                    .and_then(|info| self.see_target(info));
                own(self, id.as_deref())
            }
            "Target.targetDestroyed" | "Target.targetCrashed" => {
                own(self, str_of(params, "targetId"))
            }
            "Target.attachedToTarget" => {
                let id = params
                    .get("targetInfo")
                    .and_then(|info| self.see_target(info));
                let child = str_of(params, "sessionId").map(str::to_owned);
                match (own(self, id.as_deref()), child) {
                    (true, Some(child)) => {
                        self.children.insert(child, (conn, id.unwrap_or_default()));
                        true
                    }
                    (false, Some(child)) => {
                        return vec![self.request(
                            Pending::Ignore,
                            "Target.detachFromTarget",
                            json!({ "sessionId": child }),
                            Some(browser_session),
                        )];
                    }
                    _ => false,
                }
            }
            "Target.detachedFromTarget" => match str_of(params, "sessionId") {
                Some(child) if self.children.get(child).is_some_and(|(c, _)| *c == conn) => {
                    self.forget_child(child);
                    true
                }
                _ => false,
            },
            "Target.receivedMessageFromTarget" => false,
            _ => true,
        };
        if !forward {
            return Vec::new();
        }
        if let Some(obj) = msg.as_object_mut() {
            obj.remove("sessionId");
        }
        vec![Out::Client(conn, msg)]
    }

    // ── the live view ───────────────────────────────────────────────────────────────────────────────────────────

    /// A live view of tab `target`: its id, and its attach; none when no such tab is open.
    pub fn watch(&mut self, target: &str) -> Option<(ViewerId, Vec<Out>)> {
        let discovery = self.discovery.clone()?;
        if self.targets.get(target).is_none_or(|t| t.kind != "page") {
            return None;
        }
        let viewer = self.allocate_handle();
        self.viewers.insert(
            viewer,
            Viewer {
                target: target.to_owned(),
                cdp_session: None,
                casting: false,
            },
        );
        let attach = self.request(
            Pending::ViewerAttach(viewer),
            "Target.attachToTarget",
            json!({ "targetId": target, "flatten": true }),
            Some(&discovery),
        );
        Some((viewer, vec![attach]))
    }

    /// The live view closed: its screencast stops, and a tab it held is handed back.
    pub fn unwatch(&mut self, viewer: ViewerId) -> Vec<Out> {
        let mut out = self.release(viewer);
        if let Some(v) = self.viewers.remove(&viewer)
            && let Some(sid) = v.cdp_session
        {
            self.viewer_sessions.remove(&sid);
            out.push(self.detach_from_discovery(&sid));
        }
        out
    }

    /// The live view sent frame `ack` on: the next one may come.
    pub fn ack(&mut self, viewer: ViewerId, ack: i64) -> Vec<Out> {
        let Some(sid) = self
            .viewers
            .get(&viewer)
            .and_then(|v| v.cdp_session.clone())
        else {
            return Vec::new();
        };
        vec![self.request(
            Pending::Ignore,
            "Page.screencastFrameAck",
            json!({ "sessionId": ack }),
            Some(&sid),
        )]
    }

    /// The user takes the viewed tab over: its owner's messages to it are held from now on, and it comes to the front.
    pub fn take(&mut self, viewer: ViewerId) -> Vec<Out> {
        let Some(target) = self.viewers.get(&viewer).map(|v| v.target.clone()) else {
            return Vec::new();
        };
        let taken = if let Some((holder, _)) = self.held.get(&target) {
            *holder == viewer
        } else {
            self.held.insert(target.clone(), (viewer, Vec::new()));
            true
        };
        let discovery = self.discovery.clone();
        let mut out = vec![
            self.request(
                Pending::Ignore,
                "Target.activateTarget",
                json!({ "targetId": target }),
                discovery.as_deref(),
            ),
            Out::Changed,
        ];
        if taken && let Some(sid) = self.guard_session(&target) {
            out.extend(self.guard_take(&sid));
        }
        out
    }

    /// The user hands the tab back: what its owner sent meanwhile goes to Chrome, in order.
    pub fn release(&mut self, viewer: ViewerId) -> Vec<Out> {
        let Some(target) = self.viewers.get(&viewer).map(|v| v.target.clone()) else {
            return Vec::new();
        };
        match self.held.get(&target) {
            Some((holder, _)) if *holder == viewer => {}
            _ => return Vec::new(),
        }
        let Some((_, queued)) = self.held.remove(&target) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(sid) = self.guard_session(&target) {
            out.push(self.request(Pending::Ignore, "Debugger.disable", json!({}), Some(&sid)));
        }
        out.extend(queued.into_iter().map(|command| Out::Upstream(command.msg)));
        out.push(Out::Changed);
        out
    }

    /// The user's input on the viewed tab, forwarded only while this view holds it.
    pub fn input(&mut self, viewer: ViewerId, input: Input) -> Vec<Out> {
        let Some(v) = self.viewers.get(&viewer) else {
            return Vec::new();
        };
        let holds = self
            .held
            .get(&v.target)
            .is_some_and(|(holder, _)| *holder == viewer);
        if !holds {
            return Vec::new();
        }
        if let Input::Stop = input {
            let Some(sid) = self.guard_session(&v.target) else {
                return Vec::new();
            };
            return vec![self.request(
                Pending::Ignore,
                "Runtime.terminateExecution",
                json!({}),
                Some(&sid),
            )];
        }
        if let Input::Dialog {
            accept,
            prompt_text,
        } = input
        {
            let Some(sid) = self.guard_session(&v.target) else {
                return Vec::new();
            };
            let mut params = json!({ "accept": accept });
            if let (Some(text), Some(obj)) = (prompt_text, params.as_object_mut()) {
                obj.insert("promptText".into(), Value::String(text));
            }
            return vec![self.request(
                Pending::Ignore,
                "Page.handleJavaScriptDialog",
                params,
                Some(&sid),
            )];
        }
        let Some(sid) = v.cdp_session.clone() else {
            return Vec::new();
        };
        let (method, params) = match input {
            Input::Mouse {
                event,
                x,
                y,
                button,
                click_count,
                modifiers,
            } => (
                "Input.dispatchMouseEvent",
                json!({ "type": event, "x": x, "y": y, "button": button, "clickCount": click_count, "modifiers": modifiers }),
            ),
            Input::Wheel {
                x,
                y,
                delta_x,
                delta_y,
                modifiers,
            } => (
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": delta_x, "deltaY": delta_y, "modifiers": modifiers }),
            ),
            Input::Key {
                event,
                key,
                code,
                text,
                key_code,
                modifiers,
            } => {
                let mut params =
                    json!({ "type": event, "key": key, "code": code, "modifiers": modifiers });
                if let Some(obj) = params.as_object_mut() {
                    if let Some(text) = text {
                        obj.insert("text".into(), Value::String(text));
                    }
                    if let Some(key_code) = key_code {
                        obj.insert("windowsVirtualKeyCode".into(), json!(key_code));
                    }
                }
                ("Input.dispatchKeyEvent", params)
            }
            Input::Text(text) => ("Input.insertText", json!({ "text": text })),
            Input::Dialog { .. } | Input::Stop => return Vec::new(),
        };
        vec![self.request(Pending::Ignore, method, params, Some(&sid))]
    }

    /// The tab a live view shows.
    pub fn watched(&self, viewer: ViewerId) -> Option<&str> {
        self.viewers.get(&viewer).map(|v| v.target.as_str())
    }

    /// Every live view, and every omp connection, as Chrome went away.
    pub fn connections(&self) -> (Vec<ConnId>, Vec<ViewerId>) {
        (
            self.conns.keys().copied().collect(),
            self.viewers.keys().copied().collect(),
        )
    }
}

#[cfg(test)]
impl Mux {
    /// Whether `conn` is open.
    pub fn has_conn(&self, conn: ConnId) -> bool {
        self.conns.contains_key(&conn)
    }
}

#[cfg(test)]
#[path = "mux_tests.rs"]
mod tests;
