# A Chrome on the server, driven by sessions, watched and taken over by the user

One Chrome runs on the Overlord server with a persistent profile. Sessions drive it through omp's own `browser`
(CDP); the web app streams its tabs and lets the user take one over (a login, a 2FA prompt, a captcha) and hand it
back. Linux central only: a node (a Mac) keeps the user's own Chrome through omp's relay.

## Pieces

| Piece | Runs as | Does |
| --- | --- | --- |
| `overlord __browser-host` | `overlord-chrome` (primary group `overlord-cdp`) | starts Xvfb and Chrome, serves Chrome's CDP pipe on a Unix socket |
| Chrome | `overlord-chrome` | the browser; profile `/var/lib/overlord-chrome/profile` |
| the gateway (`crate::browser`) | `overlord` (overlordd), member of `overlord-cdp` | the socket's one client; a loopback CDP endpoint per session; the live view |
| omp | the session's user | `browser.cdpUrl` points at its gateway endpoint (a `--config` overlay) |

Chrome opens no TCP port. Any local uid reaches a loopback port, so `--remote-debugging-port`, even on 127.0.0.1,
would hand every session user the profile's cookies (`Storage.getCookies`). The socket is the boundary: only
`overlord-cdp` (overlordd's uid alone, never a session user) connects to it.

## The browser host (runtime contract)

The packaging (the compose stack's `chrome` service, or a systemd unit) runs exactly:

```
overlord __browser-host --chrome /opt/google/chrome/chrome --profile /var/lib/overlord-chrome/profile \
  --socket /run/overlord-chrome/cdp.sock --xvfb /usr/bin/Xvfb
```

- `--xvfb`: Chrome runs headful on its own Xvfb (`-screen 0 1440x900x24 -nolisten tcp`, the display number chosen by
  Xvfb through `-displayfd`). Headful, because sign-in pages and captchas refuse `HeadlessChrome`. Without `--xvfb`,
  Chrome runs `--headless=new` (development, CI).
- Chrome's flags, fixed in code (`browser::host::chrome_args`): `--user-data-dir=<profile> --remote-debugging-pipe
  --no-first-run --no-default-browser-check --password-store=basic --window-size=1440,900
  --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling
  --disable-blink-features=AutomationControlled`, `about:blank`. The sandbox stays on. `--remote-debugging-pipe` turns
  on Blink's `AutomationControlled` (`navigator.webdriver = true`), and Google's sign-in refuses such a browser ("This
  browser or app may not be secure"); disabling the feature keeps the pipe and hides only that marker. Never
  `--enable-automation`.
- The socket is created `0660` in a directory the packaging makes `0750 overlord-chrome:overlord-cdp`; the process runs
  with `UMask=0077`, so the profile is `0700`. One client at a time: a second connection waits for the first to end.
  When the client goes, the host detaches every CDP session it opened, so a new client starts from a clean Chrome
  (tabs stay open).
- It exits when Chrome exits; the packaging restarts it (`restart: unless-stopped`, `Restart=always`). Packages:
  `google-chrome-stable` (pinned `.deb` and sha256), `xvfb`, `fonts-liberation`, `fonts-noto-color-emoji`; `/dev/shm`
  of 2 GiB.

Host settings (`overlordd.json`): `browser.socket` (`OVERLORD_BROWSER_SOCKET`; unset: no server browser, nothing below
runs) and `browser.port` (`OVERLORD_BROWSER_PORT`, default 7385): the gateway's loopback port.

## One browser, one profile, tabs owned by sessions

All sessions share Chrome's default browser context. A context per session would isolate them natively, but a
non-default context is in memory only: its cookies die with it, and the point is that sites stay signed in. So the
gateway confines each session instead:

- Each session's connection is its own browser-target session on the pipe (`Target.attachToBrowserTarget`); the
  gateway renumbers ids and routes every reply and event to the connection whose CDP session it belongs to.
- A tab belongs to the session that created it (`Target.createTarget`, serialized across sessions so the new target
  is known to be the creator's), and a popup to its opener's owner. Tabs the user opens, and tabs from before an
  overlordd restart, belong to no session.
- A session sees and touches only its own tabs: `Target.getTargets`, `/json`, and the `Target.*` events list only
  them; `attachToTarget`, `activateTarget`, `closeTarget` and `getTargetInfo` on another's tab are refused, naming
  it; an auto-attach to another's target is detached at once and never reported.
- Refused outright: `Target.attachToBrowserTarget` and `Target.exposeDevToolsProtocol` (a second, unconfined browser
  session), `Browser.close`, `Browser.crash`, `Browser.crashGpuProcess`, and the cookie jar's reads and writes
  (`Storage.getCookies`, `Storage.setCookies`, `Storage.clearCookies`, `Network.getAllCookies`, `Network.getCookies`,
  `Network.setCookie(s)`, `Network.deleteCookies`, `Network.clearBrowserCookies`): a session uses the signed-in
  profile, it never reads it out. A page's own script still reads its non-`HttpOnly` cookies, as any page does.

The gateway logs methods and target ids, never a page's content, URL query, cookie or frame.

## Sessions get it by config

omp already attaches to a CDP endpoint by config (`browser.cdpUrl`), and its puppeteer keeps the URL's path. A
session whose role allows the browser starts with one more `--config` overlay,
`<state>/browser/config-browser-<session>.yml` (`0600`, published into the session's area like any overlay):

```yaml
browser:
  cdpUrl: "http://127.0.0.1:7385/s/<session>/<proof>"
```

`<proof>` is HMAC-SHA256 of `<workspace>\n<session>` under `<state>/browser-key` (32 random bytes, `0600`, in
`SECRET_FILES`). The gateway accepts `/s/<session>/<proof>/{json/version,json,json/list,ws}` only when the proof
matches and the session exists and is not retired. A resumed session's overlay is rebuilt the same way. A session
placed on a node gets none (its overlays are dropped already).

`browser.cdpUrl` yields to omp's relay when the user turned `browser.relay` on; overlay and relay settings are omp's.

Role allowance, per workspace: `sessions.browser.<role>`, `on` or `off`; on by default for the main session, workers
and documentalists, off for reviewers and the orchestrator. Under `sessions.*`, only the user changes it.

## The live view

- `GET /api/browser`: whether the browser is up, and its tabs: id, title, URL, the owning session, whether the user
  holds it.
- `GET /api/browser/tabs/{id}/live`: a WebSocket. Out: `{"type":"frame","data":<base64 JPEG>,"width","height"}` from
  `Page.startScreencast` on the gateway's own CDP session on that tab (acknowledged once sent, so a slow viewer gets
  fewer frames, never a queue), and `{"type":"state",…}` when the tab's title, URL, owner or holder changes. In:
  `{"type":"take"}`, `{"type":"release"}`, and while taken, `mouse`, `wheel`, `key` and `text` events forwarded as
  `Input.dispatch*`.
- Both are the user's web session's alone (`Call::user_only`), the socket from the web app's own Origin, as the
  terminals' socket.
- Take over: the gateway holds every message the owning session sends to that tab (its page session's commands, and
  `activateTarget`/`closeTarget` on it) and forwards the user's input. Hand back (or the viewer's socket closing)
  sends the held messages in order. omp's calls wait meanwhile, up to puppeteer's protocol timeout.
- The web app: a Browser page lists the tabs by session; each opens as a right-zone dock tab (`browser:<id>`) with the
  stream, the owner, and Take over / Hand back. A session's page links to its tabs.

The user's input must always land. Every page tab has a **guard**, the gateway's own CDP session on it for the tab's whole
life (not only while watched), and the gateway refuses the methods that would let a session swallow input:

- WebAuthn: the guard enables the `WebAuthn` domain and adds a virtual authenticator that never answers a presence check. A
  page's `navigator.credentials.get` then waits unanswered, as on a machine with no key, and Chrome opens no native
  "use your security key" dialog (which the screencast does not show and which swallows every click). Sessions cannot call
  `WebAuthn.*`, and `Input.setIgnoreInputEvents` and `Overlay.setInspectMode` are refused.
- JavaScript dialogs (alert, confirm, prompt, leave-page): the guard reports the open dialog on the tab (`dialog` in the tab
  list and the `state` message) and the user answers it with `{"type":"dialog","accept":bool,"promptText":…}`.
- A page paused in the debugger is resumed when the user takes the tab, and on every pause while held; a script that never
  yields ends on the user's `{"type":"stop"}` (`Runtime.terminateExecution`).
- The user closes any tab, whoever drives it, with `POST /api/browser/tabs/{id}/close` (`Target.closeTarget`). The owner's
  calls waiting on the held tab, and its later calls on the tab or its page session, fail with "tab … was closed by the user".

The gateway's own CDP session on a watched tab turns on focus emulation (the page acts focused while watched) and
restarts `Page.startScreencast` when the page finishes loading, as Chrome refuses it on a page still loading.

## Verification

An ignored test (`OVERLORD_TEST_CHROME=<chrome> cargo test -p overlord --lib -- --ignored a_real_chrome`) runs the
whole path against a real Chrome: host, gateway, two sessions, confinement, a streamed frame, take over, held commands.
Unit tests: the gateway's confinement (session A cannot list, attach to, activate or close B's tab; an auto-attach to
B's tab is detached; createTarget ownership; held messages flow in order on hand back), the proof and the overlay, the
host's session tracking. The panel: a component test of the dock tab and a Storybook story. Live, after release:
`browser.socket` set, a worker opens a page through `browser.open`, the Browser page shows it under that worker,
Take over types into it, Hand back and the worker reads what was typed.

## Known limits

- Ownership lives in overlordd's memory: after its restart the open tabs belong to no session until closed.
- One Chrome for every session: a site's rate limits and a stuck renderer are shared.
- Without session isolation every session runs as `overlord`, which can read the others' overlays (and the state
  dir): the proof then guards against mistakes, not against a hostile session.
