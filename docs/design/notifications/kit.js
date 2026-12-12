/* Shared engine for the three notification mockups: icons, the frame, the demo bar, the scenarios, and the small
   behaviours every proposal needs (pausable auto-dismiss, swipe, live-region announcements, Escape).

   A proposal is one HTML file that calls `Kit.boot({ id, title, lede, mount })`. `mount(els, kit)` draws the
   proposal's own surface into the frame it is given and returns the notify API the scenarios drive:

     push(spec)            -> id     show or record a notification (dedupe by spec.key is the proposal's job)
     update(id, patch)               change one in place (loading -> outcome); an unknown id is ignored
     dismiss(id)                     remove it from the screen (the proposal decides what the history keeps)
     clear()                         reset to a quiet frame (between demos)

   spec = {
     kind:      "success" | "info" | "warning" | "error" | "loading" | "decision"
     title:     one line, <= 48 chars             body?:    <= 2 lines of plain words (the cap is enforced by the proposal)
     details?:  raw text, a command, a stack      mono?:    true when `body` is a command (monospace, one line)
     action?:   { label }  primary button         secondary?: { label }     undo?: { label, ms }
     progress?: 0..1 | "indeterminate"            anchor?:  an anchor id (see ANCHORS) or omitted
     source:    { session, ticket?, area }        cause:    "user" (the owner just did this) | "system" | "agent"
     needsYou?: true when the owner must act      key?:     dedupe key (same key = the same notification again)
   }
   The policy (what may interrupt, what goes quiet, how long it stays) belongs to the proposal; the scenarios only
   say what happened and why. */

const ICONS = {
  check: '<path d="M20 6 9 17l-5-5"/>',
  x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
  info: '<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>',
  alert: '<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>',
  loader: '<path d="M21 12a9 9 0 1 1-6.22-8.56"/>',
  bell: '<path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/>',
  bellOff: '<path d="M8.7 3A6 6 0 0 1 18 8a21.3 21.3 0 0 0 .6 5"/><path d="M17 17H3s3-2 3-9a4.67 4.67 0 0 1 .3-1.7"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/><path d="m2 2 20 20"/>',
  chevron: '<path d="m6 9 6 6 6-6"/>',
  chevronUp: '<path d="m18 15-6-6-6 6"/>',
  chevronRight: '<path d="m9 18 6-6-6-6"/>',
  copy: '<rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
  undo: '<path d="M3 7v6h6"/><path d="M21 17a9 9 0 0 0-9-9 9 9 0 0 0-6 2.3L3 13"/>',
  external: '<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>',
  message: '<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>',
  history: '<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/>',
  settings: '<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>',
  merge: '<circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M6 21V9a9 9 0 0 0 9 9"/>',
  file: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>',
  task: '<rect x="3" y="5" width="6" height="6" rx="1"/><path d="m3 17 2 2 4-4"/><path d="M13 6h8"/><path d="M13 12h8"/><path d="M13 18h8"/>',
  terminal: '<polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/>',
  cpu: '<rect x="4" y="4" width="16" height="16" rx="2"/><rect x="9" y="9" width="6" height="6"/><path d="M9 2v2"/><path d="M15 2v2"/><path d="M9 20v2"/><path d="M15 20v2"/><path d="M2 9h2"/><path d="M2 15h2"/><path d="M20 9h2"/><path d="M20 15h2"/>',
  paperclip: '<path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48"/>',
  ellipsis: '<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>',
  steer: '<path d="M5 12h14"/><path d="m12 5 7 7-7 7"/>',
  cornerDown: '<polyline points="9 10 4 15 9 20"/><path d="M20 4v7a4 4 0 0 1-4 4H4"/>',
  gauge: '<path d="m12 14 4-4"/><path d="M3.34 19a10 10 0 1 1 17.32 0"/>',
  user: '<path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/>',
  trash: '<path d="M3 6h18"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>',
  pause: '<rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/>',
  list: '<path d="M3 6h18"/><path d="M3 12h18"/><path d="M3 18h18"/>',
  inbox: '<polyline points="22 12 16 12 14 15 10 15 8 12 2 12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/>',
  eye: '<path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/>',
  help: '<circle cx="12" cy="12" r="10"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"/><path d="M12 17h.01"/>',
  pin: '<path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>',
};
const ic = (n, cls = "") => `<svg class="ic ${cls}" viewBox="0 0 24 24" aria-hidden="true">${ICONS[n] ?? ""}</svg>`;
const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** The mark of a kind: one distinct shape each, so the kind reads without colour (WCAG 1.4.1). 20px, `currentColor`-free. */
const MARKS = {
  success: '<circle class="ink" cx="12" cy="12" r="10"/><path class="glyph" d="m7.5 12.5 3 3 6-7"/>',
  info: '<circle class="line" cx="12" cy="12" r="9.2"/><path class="line" d="M12 11v5"/><circle class="ink" cx="12" cy="7.8" r="1.25"/>',
  warning: '<path class="ink" stroke="var(--k)" stroke-width="2.4" stroke-linejoin="round" d="M12 3.2 21.3 19.6H2.7z"/><path class="glyph" d="M12 9.5v4.2"/><circle class="cut" cx="12" cy="16.6" r="1.15"/>',
  error: '<path class="ink" d="M8.2 2.5h7.6l5.7 5.7v7.6l-5.7 5.7H8.2l-5.7-5.7V8.2z"/><path class="glyph" d="m8.8 8.8 6.4 6.4M15.2 8.8l-6.4 6.4"/>',
  decision: '<rect class="ink" x="2.5" y="2.5" width="19" height="19" rx="5.5"/><path class="glyph" d="M9.4 9.4a2.7 2.7 0 0 1 5.2.9c0 1.8-2.6 2.4-2.6 2.4"/><circle class="cut" cx="12" cy="16.6" r="1.1"/>',
  loading: '<circle class="line" cx="12" cy="12" r="9" opacity=".25"/><path class="line spin" d="M21 12a9 9 0 0 0-9-9"/>',
};
function mark(kind, extra = "") {
  return `<svg class="mark ${extra}" data-kind="${kind}" viewBox="0 0 24 24" aria-hidden="true">${MARKS[kind] ?? ""}</svg>`;
}

/** Word for a kind, said aloud to screen readers and shown by the proposals that spell it. */
const KIND_WORD = { success: "Done", info: "Info", warning: "Warning", error: "Failed", loading: "Working", decision: "Needs you" };

/* ---------- fixtures: Overlord's real copy and sessions ---------- */

const SRC = {
  files: { session: "FizzyMeitner", area: "Files" },
  update: { session: "overlord", area: "App" },
  followup: { session: "FizzyMeitner", area: "Follow-ups" },
  account: { session: "overlord", area: "Account" },
  guard: { session: "FizzyMeitner", area: "Settings · merge-guard" },
  todo: { session: "FizzyMeitner", ticket: "insurance-claim", area: "Todos" },
  process: { session: "PuzzledCarson", ticket: "notifications-redesign-proposals", area: "Processes" },
  decision: { session: "PuzzledCarson", ticket: "notifications-redesign-proposals", area: "Ask" },
  fyi: { session: "FlimsyFranklin", ticket: "composer-redesign-proposals", area: "Pull requests" },
};
const LONG_CMD = "sh -c 'cargo test -p overlord-db --test schema 2>&1 | grep \"test result\"; cargo test -p overlord --test config_settings the_dropped_rows 2>&1 | tail -30'";
const LONG_RAW = "overlordd refused the request: 409 Conflict\n  slot #452 is called (expires 14:32:10Z)\n  revoke the call first with:\n  overlord merge revoke 452 --repo spare-cycles/overlord\n  or wait for it to lapse";
const LONG_TODO = "Ask Clément whether the insurance claim for the flooded cellar went through, and if not, resend the photos and the plumber's invoice before Friday so the deadline is not missed again";

/** The anchors the chat and settings pages offer, by id. A proposal that anchors looks them up with `els.anchor(id)`. */
const ANCHORS = ["composer", "files:path", "todo:row", "footer:account", "footer:processes", "settings:merge-guard", "settings:model"];

/* Each scenario is what happened and why; the proposal answers how it looks, whether it interrupts and how long it stays.
   `late` steps (an outcome arriving later) do not run in a frozen frame, so a screenshot can hold the pending state. */
const SCENARIOS = [
  { id: "success", group: "Kinds", label: "Success", run: (n) => n.push({ kind: "success", title: "Path copied", anchor: "files:path", source: SRC.files, cause: "user", key: "path-copied" }) },
  { id: "info", group: "Kinds", label: "Info", run: (n) => n.push({ kind: "info", title: "Update available", body: "A new version of Overlord is ready.", action: { label: "Reload" }, source: SRC.update, cause: "system", key: "update" }) },
  { id: "warning", group: "Kinds", label: "Warning", run: (n) => n.push({ kind: "warning", title: "Answer copied, not sent", body: "Slack didn't take it, so the text is on your clipboard.", anchor: "composer", source: SRC.followup, cause: "user", key: "answer-copied" }) },
  { id: "error", group: "Kinds", label: "Error", run: (n) => n.push({ kind: "error", title: "Couldn't sign out", body: "The network dropped the request. You're still signed in.", action: { label: "Try again" }, anchor: "footer:account", source: SRC.account, cause: "user", key: "signout" }) },
  {
    id: "loading", group: "Kinds", label: "Loading → done",
    run: (n, kit) => {
      const id = n.push({ kind: "loading", title: "Pausing merge-guard…", progress: "indeterminate", anchor: "settings:merge-guard", source: SRC.guard, cause: "user", key: "pause-guard" });
      kit.after(2600, () => n.update(id, { kind: "success", title: "Paused merge-guard", progress: undefined, undo: { label: "Undo", ms: 10000 } }), { late: true });
    },
  },
  { id: "loading-done", group: "Kinds", label: "Loading, resolved", galleryOnly: true, run: (n) => { const id = n.push({ kind: "loading", title: "Pausing merge-guard…", progress: "indeterminate", anchor: "settings:merge-guard", source: SRC.guard, cause: "user", key: "pause-guard" }); n.update(id, { kind: "success", title: "Paused merge-guard", progress: undefined, undo: { label: "Undo", ms: 10000 } }); } },
  {
    id: "progress", group: "Kinds", label: "Progress",
    run: (n, kit) => {
      const id = n.push({ kind: "loading", title: "Uploading demo.mov", body: "8.2 MB of 24 MB", progress: 0.34, anchor: "composer", source: SRC.followup, cause: "user", key: "upload" });
      [0.52, 0.71, 0.9].forEach((p, i) => kit.after(900 * (i + 1), () => n.update(id, { body: `${Math.round(24 * p * 10) / 10} MB of 24 MB`, progress: p }), { late: true }));
      kit.after(3700, () => n.update(id, { kind: "success", title: "Uploaded demo.mov", body: undefined, progress: undefined }), { late: true });
    },
  },
  { id: "action", group: "Shapes", label: "With a button", run: (n) => n.push({ kind: "info", title: "Update available", body: "A new version of Overlord is ready.", action: { label: "Reload" }, secondary: { label: "Later" }, source: SRC.update, cause: "system", key: "update" }) },
  { id: "command", group: "Shapes", label: "A command", run: (n) => n.push({ kind: "success", title: "Running", body: LONG_CMD, mono: true, details: LONG_CMD, anchor: "footer:processes", source: SRC.process, cause: "user", key: "process" }) },
  { id: "long", group: "Shapes", label: "Long message", run: (n) => n.push({ kind: "error", title: "Couldn't pause merge-guard", body: "A merge slot is called on it. Revoke the call first, or wait for it to lapse.", details: LONG_RAW, action: { label: "Copy details" }, anchor: "settings:merge-guard", source: SRC.guard, cause: "user", key: "pause-guard-failed" }) },
  {
    id: "burst", group: "Shapes", label: "Burst of 5",
    run: (n, kit) => {
      const five = [
        { kind: "success", title: "Path copied", anchor: "files:path", source: SRC.files, cause: "user", key: "path-copied" },
        { kind: "info", title: "FlimsyFranklin opened PR #1204", body: "docs(design): composer proposals", source: SRC.fyi, cause: "agent", key: "pr-1204" },
        { kind: "warning", title: "Answer copied, not sent", body: "Slack didn't take it, so the text is on your clipboard.", anchor: "composer", source: SRC.followup, cause: "user", key: "answer-copied" },
        { kind: "success", title: "FizzyMeitner's conversation is summarised", source: { session: "FizzyMeitner", area: "Chat" }, cause: "user", key: "summarised" },
        { kind: "error", title: "Couldn't sign out", body: "The network dropped the request. You're still signed in.", anchor: "footer:account", source: SRC.account, cause: "user", key: "signout" },
      ];
      five.forEach((spec, i) => kit.after(i * 220, () => n.push(spec)));
    },
  },
  { id: "repeat", group: "Shapes", label: "Same one ×3", run: (n, kit) => { [0, 350, 700].forEach((ms) => kit.after(ms, () => n.push({ kind: "success", title: "Path copied", anchor: "files:path", source: SRC.files, cause: "user", key: "path-copied" }))); } },
  { id: "undo", group: "Shapes", label: "Destructive undo", run: (n) => n.push({ kind: "success", title: "Marked done", body: LONG_TODO, undo: { label: "Undo", ms: 10000 }, anchor: "todo:row", source: SRC.todo, cause: "user", key: "todo-done" }) },
  { id: "decision", group: "Priority", label: "Needs your decision", run: (n) => n.push({ kind: "decision", title: "PuzzledCarson asks: delete 14 stale worktrees?", body: "They're merged and untouched for 9 days. Frees 3.1 GB.", action: { label: "Delete" }, secondary: { label: "Keep" }, needsYou: true, source: SRC.decision, cause: "agent", key: "ask-worktrees" }) },
  { id: "fyi", group: "Priority", label: "FYI", run: (n) => n.push({ kind: "info", title: "FlimsyFranklin opened PR #1204", body: "docs(design): composer proposals", action: { label: "Open" }, source: SRC.fyi, cause: "agent", key: "pr-1204" }) },
];

/* ---------- the frame ---------- */

const frameHtml = () => `
<div class="nk-app">
  <nav class="nk-rail" aria-label="Rail" data-slot="rail">
    <span class="brand">o</span>
    <span class="item" aria-current="page">${ic("message")}</span>
    <span class="item">${ic("task")}</span>
    <span class="item">${ic("merge")}</span>
    <span class="item">${ic("file")}</span>
    <span class="spacer"></span>
    <span data-slot="rail-end"></span>
    <span class="item" data-anchor="settings-link">${ic("settings")}</span>
  </nav>
  <section class="nk-pane" aria-label="Pane">
    <header class="nk-head">
      <span>FizzyMeitner</span>
      <span class="state"><span class="dot"></span>working</span>
      <span class="right"><span data-slot="head-right" style="display:contents"></span><span class="prof">mimic/auto · low</span></span>
    </header>
    <div class="nk-view" data-view="chat" data-slot="chat">
      <div class="nk-log"><div class="nk-log-inner">
        <div class="eventline">${ic("history")}<span>Worked for 3m 02s</span><span class="t">09:38</span></div>
        <p class="turn"><span class="clamp">Reading <code>web/src/lib/toast.tsx</code> and its 18 call sites, then drafting three notification proposals for you to choose from.</span></p>
        <div class="fileref" data-anchor="files:path">${ic("file")}<span class="nm">web/src/lib/toast.tsx</span><button class="rowbtn" type="button" aria-label="Copy path" data-act="copy-path">${ic("copy")}</button></div>
        <div class="todorow" data-anchor="todo:row"><span class="box"></span><span class="tx">Ask Clément whether the insurance claim went through</span><button class="rowbtn words" type="button" data-act="todo-done">${ic("check")}Done</button></div>
      </div></div>
      <div class="nk-dock"><div class="room">
        <p class="target"><span>To <span class="nm">FizzyMeitner</span></span><span class="now"><span class="tick"></span>working · Reading toast.tsx · 3m 02s</span></p>
        <div class="bar" data-anchor="composer">
          <div class="line">${ic("cornerDown")}<span>Steer FizzyMeitner's running turn…</span></div>
          <div class="belt"><span class="tb">${ic("paperclip")}</span><span class="tb">${ic("ellipsis")}</span><span class="mchip">${ic("cpu")}Default</span><span class="spring"></span><span class="go">${ic("steer")}Steer</span></div>
        </div>
        <p class="under">${ic("steer")}<span>Enter <b>steers</b> the running turn at its next step</span></p>
      </div></div>
    </div>
    <div class="nk-view" data-view="settings" data-slot="settings">
      <div class="nk-settings">
        <h2>Settings</h2>
        <div><h3>Merge</h3><div class="srows" data-slot="settings-rows">
          <div class="srow" data-anchor="settings:merge-guard"><span class="lb">merge-guard</span><span class="ds">Refuses <code>gh pr merge</code> outside a called slot</span><span class="ctl"><button class="switch" type="button" role="switch" aria-checked="true" aria-label="merge-guard" data-act="toggle-guard"></button></span><div class="slot" data-slot="row-slot"></div></div>
          <div class="srow" data-anchor="settings:model"><span class="lb">Default model</span><span class="ds">What a new session runs on</span><span class="ctl"><span class="select">mimic/auto ${ic("chevron")}</span></span><div class="slot" data-slot="row-slot"></div></div>
        </div></div>
      </div>
    </div>
    <footer class="nk-strip" data-slot="strip" aria-label="Status">
      <div class="cell"><span class="dot"></span>overlord <span class="mono">1.12.3</span></div>
      <span class="grow"></span>
      <div class="cell"><span class="pct">42%</span> Usage · 5h</div>
      <div class="cell" data-anchor="footer:processes">2 processes</div>
      <button class="acct" type="button" data-anchor="footer:account" data-act="signout">${ic("user")}Sam</button>
    </footer>
  </section>
</div>
<div class="nk-layer" data-slot="layer"></div>
<div class="sr" data-slot="live-polite" role="status" aria-live="polite" aria-atomic="true"></div>
<div class="sr" data-slot="live-assertive" role="alert" aria-live="assertive" aria-atomic="true"></div>`;

/* ---------- boot ---------- */

const Kit = (() => {
  const params = new URLSearchParams(location.search);
  const frozen = params.get("frozen") === "1";
  const kitGlobal = { ic, esc, mark, MARKS, KIND_WORD, SRC, ANCHORS, SCENARIOS, ICONS, frozen, params };

  /** A timer that obeys the frame: a frozen frame (screenshots) skips `late` steps and runs the rest at once. */
  kitGlobal.after = (ms, fn, opts = {}) => {
    if (frozen) {
      if (!opts.late) fn();
      return { cancel() {} };
    }
    const t = setTimeout(fn, ms);
    return { cancel: () => clearTimeout(t) };
  };

  /**
   * Auto-dismiss that a reader can hold: the countdown pauses while the pointer is over `el`, while focus is inside it,
   * and while the tab is hidden (WCAG 2.2.1). `el` gets `.timed` and `--ms`, plus `.paused` while held, so the proposal's
   * CSS can draw the remaining time with `animation: nk-drain var(--ms) linear forwards`. Returns { cancel, restart(ms) }.
   */
  kitGlobal.autoDismiss = (el, ms, onDone) => {
    el.classList.remove("timed", "paused");
    if (frozen || !Number.isFinite(ms)) {
      el.style.setProperty("--ms", `${Number.isFinite(ms) ? ms : 0}ms`);
      return { cancel() {} };
    }
    const ac = new AbortController();
    const on = { signal: ac.signal };
    let left = ms;
    let started = Date.now();
    let timer = null;
    let holds = 0;
    const run = () => { started = Date.now(); timer = setTimeout(() => { cancel(); onDone(); }, left); };
    const hold = () => { if (holds++ === 0) { clearTimeout(timer); timer = null; left -= Date.now() - started; el.classList.add("paused"); } };
    const release = () => { holds = Math.max(0, holds - 1); if (holds === 0) { el.classList.remove("paused"); run(); } };
    function cancel() { clearTimeout(timer); ac.abort(); el.classList.remove("timed", "paused"); }
    el.addEventListener("pointerenter", hold, on);
    el.addEventListener("pointerleave", release, on);
    el.addEventListener("focusin", (e) => { if (!el.contains(e.relatedTarget)) hold(); }, on);
    el.addEventListener("focusout", (e) => { if (!el.contains(e.relatedTarget)) release(); }, on);
    document.addEventListener("visibilitychange", () => (document.hidden ? hold() : release()), on);
    el.style.setProperty("--ms", `${ms}ms`);
    void el.offsetWidth;
    el.classList.add("timed");
    run();
    return { cancel };
  };

  /**
   * Swipe to dismiss: drag `el` along `axis` ("x" with dir 1 = right, -1 = left; "y" with dir -1 = up, 1 = down); past 70px
   * or a flick it calls `onDismiss`, otherwise it springs back. Pointer events: mouse, pen and touch. Keyboard users
   * dismiss with the close button or Escape, so this is an extra, never the only way.
   */
  kitGlobal.swipe = (el, { axis = "x", dir = 1, onDismiss }) => {
    let start = null;
    let draggedAt = 0;
    el.addEventListener("click", (c) => { if (Date.now() - draggedAt < 300) { c.stopPropagation(); c.preventDefault(); } }, { capture: true });
    el.style.touchAction = axis === "x" ? "pan-y" : "pan-x";
    el.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || e.target.closest("input, textarea, summary, pre")) return;
      start = { x: e.clientX, y: e.clientY, t: Date.now(), moved: false, id: e.pointerId };
    });
    el.addEventListener("pointermove", (e) => {
      if (!start) return;
      const d = axis === "x" ? e.clientX - start.x : e.clientY - start.y;
      const along = d * dir;
      if (!start.moved && Math.abs(d) > 6) { start.moved = true; el.setPointerCapture?.(start.id); }
      if (!start.moved) return;
      const shown = along > 0 ? d : d / 4;
      el.style.transition = "none";
      el.style.transform = axis === "x" ? `translateX(${shown}px)` : `translateY(${shown}px)`;
      el.style.opacity = String(Math.max(0.3, 1 - Math.max(0, along) / 220));
    });
    const end = (e) => {
      if (!start) return;
      const d = axis === "x" ? e.clientX - start.x : e.clientY - start.y;
      const v = (d * dir) / Math.max(1, Date.now() - start.t);
      const done = d * dir > 70 || (d * dir > 24 && v > 0.5);
      const moved = start.moved;
      start = null;
      el.style.transition = "";
      el.style.transform = "";
      el.style.opacity = "";
      // A drag that started on a button must not also press it.
      if (moved) draggedAt = Date.now();
      if (done) onDismiss();
    };
    el.addEventListener("pointerup", end);
    el.addEventListener("pointercancel", end);
  };


  /**
   * The state every proposal shares: items with dedupe-by-key (the same notification within 60 s bumps `count` and
   * `t` instead of adding a row, loading excepted), in-place update (loading -> outcome), and a history that outlives
   * the screen (`gone`). `onChange(kind, item)` lets the proposal draw; the store knows nothing about pixels.
   */
  kitGlobal.createStore = (onChange = () => {}) => {
    const items = [];
    let n = 0;
    const find = (id) => items.find((i) => i.id === id);
    return {
      items,
      find,
      push(spec) {
        const now = Date.now();
        const dup = spec.key && spec.kind !== "loading" ? items.find((i) => i.key === spec.key && !i.gone && i.kind !== "loading" && now - i.t < 60000) : undefined;
        if (dup) {
          Object.assign(dup, spec, { id: dup.id, count: dup.count + 1, t: now, seen: false });
          onChange("repeat", dup);
          return dup.id;
        }
        const it = { count: 1, seen: false, gone: false, ...spec, id: ++n, t: now };
        items.unshift(it);
        onChange("push", it);
        return it.id;
      },
      update(id, patch) {
        const it = find(id);
        if (!it) return;
        for (const [k, v] of Object.entries(patch)) { if (v === undefined) delete it[k]; else it[k] = v; }
        it.t = Date.now();
        it.seen = false;
        onChange("update", it);
      },
      /** Take it off the screen; the history keeps it. */
      archive(id) { const it = find(id); if (it && !it.gone) { it.gone = true; onChange("archive", it); } },
      /** Take it out of the history too (the owner cleared it). */
      remove(id) { const i = items.findIndex((x) => x.id === id); if (i >= 0) { const [it] = items.splice(i, 1); onChange("remove", it); } },
      clear() { items.length = 0; onChange("clear"); },
      /** Older entries the owner has already seen, so the history reads like a day of use. */
      seed(list) { for (const e of list) items.push({ count: 1, gone: true, seen: e.seen ?? true, ...e, id: ++n, t: Date.now() - e.ago * 60000 }); },
    };
  };

  /** Seeded history shared by B and C, in the app's own copy. */
  kitGlobal.HISTORY = [
    { ago: 14, kind: "success", title: "FlimsyFranklin's conversation is summarised", source: { session: "FlimsyFranklin", area: "Chat" }, cause: "user", key: "h1" },
    { ago: 41, kind: "info", title: "PR #1198 merged", body: "feat(composer): one model and thinking chip", source: { session: "FlimsyFranklin", ticket: "composer-redesign-proposals", area: "Pull requests" }, cause: "agent", key: "h2" },
    { ago: 95, kind: "warning", title: "Usage is at 82% for the 5h window", body: "Sessions slow down at 90%.", source: { session: "overlord", area: "Usage" }, cause: "system", key: "h3" },
    { ago: 180, kind: "error", title: "Couldn't end the review", body: "The review was already closed.", source: { session: "PuzzledCarson", ticket: "notifications-redesign-proposals", area: "Artifacts" }, cause: "user", key: "h4" },
  ];

  /** The order a screen shows things in when it can show one: what needs the owner first, a finished chore last. */
  kitGlobal.priority = (it) => ({ decision: 6, error: 5, warning: 4, loading: 3, info: 2, success: 1 }[it.kind] + (it.undo ? 3 : 0) + (it.needsYou ? 1 : 0));
  kitGlobal.ago = (t) => { const m = Math.round((Date.now() - t) / 60000); return m < 1 ? "now" : m < 60 ? `${m} min` : `${Math.round(m / 60)} h`; };

  /** Escape from anywhere in the page, unless a dialog already took it: the proposal says what it dismisses. */
  const escapes = new Set();
  kitGlobal.onEscape = (fn) => { escapes.add(fn); return () => escapes.delete(fn); };
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.defaultPrevented) return;
    if (document.querySelector('[role="dialog"][open], [role="alertdialog"]')) return;
    for (const fn of escapes) fn(e);
  });

  function buildFrame(root, { gallery = false } = {}) {
    const el = document.createElement("div");
    el.className = `nk-frame${gallery ? " in-gallery" : ""}`;
    el.dataset.page = params.get("page") === "settings" ? "settings" : "chat";
    el.innerHTML = frameHtml();
    root.append(el);
    const q = (s) => el.querySelector(`[data-slot="${s}"]`);
    const els = {
      frame: el, layer: q("layer"), headRight: q("head-right"), railEnd: q("rail-end"), strip: q("strip"),
      chat: q("chat"), settings: q("settings"), settingsRows: q("settings-rows"),
      livePolite: q("live-polite"), liveAssertive: q("live-assertive"),
      /** The anchor element if it is on screen in this frame (right page, not hidden by the width), else null. */
      anchor: (id) => { const a = [...el.querySelectorAll(`[data-anchor="${id}"]`)].find((x) => x.offsetParent !== null); return a ?? null; },
      /** Say it to a screen reader: polite for status, assertive for what failed or needs the owner. */
      announce: (text, assertive = false) => { const live = assertive ? els.liveAssertive : els.livePolite; live.textContent = ""; setTimeout(() => { live.textContent = text; }, 30); },
      page: () => el.dataset.page,
      onPage: (fn) => { let last = el.dataset.page; new MutationObserver(() => { if (el.dataset.page !== last) { last = el.dataset.page; fn(); } }).observe(el, { attributes: true, attributeFilter: ["data-page"] }); },
    };
    return els;
  }

  function boot(proposal) {
    const controls = document.getElementById("controls");
    const stage = document.getElementById("stage");
    let theme = params.get("theme") === "dark" ? "dark" : "light";
    let width = ["320", "768", "1440"].includes(params.get("width")) ? params.get("width") : "1440";
    let page = params.get("page") === "settings" ? "settings" : "chat";
    let gallery = params.get("gallery") === "1";
    let motion = params.get("motion") === "reduce" ? "reduce" : "normal";
    const bare = params.has("bare");
    document.body.classList.toggle("bare", bare);
    let live = null;
    const runScenario = (id) => SCENARIOS.find((s) => s.id === id)?.run(live.notify, kitGlobal);

    const mountOne = (root, gal) => {
      const els = buildFrame(root, { gallery: gal });
      const notify = proposal.mount(els, kitGlobal);
      return { els, notify };
    };

    const apply = () => {
      document.documentElement.classList.toggle("dark", theme === "dark");
      document.documentElement.classList.toggle("rm", motion === "reduce");
      document.documentElement.style.setProperty("--w", `${width}px`);
      for (const b of controls?.querySelectorAll("button[data-width]") ?? []) b.setAttribute("aria-pressed", String(b.dataset.width === width));
      for (const b of controls?.querySelectorAll("button[data-theme]") ?? []) b.setAttribute("aria-pressed", String(b.dataset.theme === theme));
      for (const b of controls?.querySelectorAll("button[data-page]") ?? []) b.setAttribute("aria-pressed", String(b.dataset.page === page));
      for (const b of controls?.querySelectorAll("button[data-motion]") ?? []) b.setAttribute("aria-pressed", String(b.dataset.motion === motion));
      for (const b of controls?.querySelectorAll("button[data-gallery]") ?? []) b.setAttribute("aria-pressed", String(gallery));
      for (const f of document.querySelectorAll(".nk-frame")) f.dataset.page = page;
      document.title = `${proposal.short ?? proposal.title} · notifications redesign`;
    };

    const draw = () => {
      stage.innerHTML = "";
      live = null;
      if (gallery) {
        const wrap = document.createElement("main");
        wrap.className = "gallery";
        wrap.innerHTML = `<div class="gal-intro"><h1>${esc(proposal.title)}</h1><p>${esc(proposal.lede)}</p></div><div class="gal-grid"></div>`;
        stage.append(wrap);
        const grid = wrap.querySelector(".gal-grid");
        for (const s of SCENARIOS) {
          const cell = document.createElement("div");
          cell.className = "gal-cell";
          cell.innerHTML = `<h3>${esc(s.label)}</h3>`;
          grid.append(cell);
          const one = mountOne(cell, true);
          s.run(one.notify, { ...kitGlobal, frozen: true, after: (_ms, fn, o = {}) => { if (!o.late) fn(); return { cancel() {} }; } });
        }
      } else {
        live = mountOne(stage, false);
        const first = params.get("s");
        if (first) for (const id of first.split(",")) runScenario(id);
      }
      document.body.classList.toggle("gal", gallery);
      apply();
    };

    const bump = () => { const u = new URL(location.href); for (const [k, v] of [["theme", theme], ["width", width], ["page", page], ["motion", motion]]) u.searchParams.set(k, v); gallery ? u.searchParams.set("gallery", "1") : u.searchParams.delete("gallery"); history.replaceState(null, "", u); };

    if (controls) {
      const groups = [...new Set(SCENARIOS.filter((s) => !s.galleryOnly).map((s) => s.group))];
      controls.innerHTML = `<b>${esc(proposal.short ?? proposal.title)}</b>
        <span class="grp" role="group" aria-label="Width">${["320", "768", "1440"].map((w) => `<button type="button" data-width="${w}">${w}</button>`).join("")}</span>
        <span class="grp" role="group" aria-label="Theme"><button type="button" data-theme="light">Light</button><button type="button" data-theme="dark">Dark</button></span>
        <span class="grp" role="group" aria-label="Page"><button type="button" data-page="chat">Chat</button><button type="button" data-page="settings">Settings</button></span>
        <span class="grp" role="group" aria-label="Motion"><button type="button" data-motion="normal">Motion</button><button type="button" data-motion="reduce">Reduced</button></span>
        ${groups.map((g) => `<span class="grp fire" role="group" aria-label="${esc(g)}"><span>${esc(g)}</span>${SCENARIOS.filter((s) => s.group === g && !s.galleryOnly).map((s) => `<button type="button" data-fire="${s.id}">${esc(s.label)}</button>`).join("")}</span>`).join("")}
        <span class="grp" role="group" aria-label="View"><button type="button" data-clear="1">Clear</button><button type="button" data-gallery="1">All states</button></span>`;
      controls.addEventListener("click", (e) => {
        const b = e.target.closest("button");
        if (!b) return;
        if (b.dataset.theme) theme = b.dataset.theme;
        if (b.dataset.width) width = b.dataset.width;
        if (b.dataset.page) page = b.dataset.page;
        if (b.dataset.motion) motion = b.dataset.motion;
        if (b.dataset.gallery) { gallery = !gallery; draw(); }
        if (b.dataset.clear) { live?.notify.clear(); }
        if (b.dataset.fire) { if (gallery) { gallery = false; draw(); } runScenario(b.dataset.fire); }
        apply(); bump();
      });
    }

    /* The page's own controls drive the same notify API, so each proposal answers the button where it lives. */
    stage.addEventListener("click", (e) => {
      const b = e.target.closest("[data-act]");
      if (!b || !live) return;
      const act = b.dataset.act;
      if (act === "copy-path") runScenario("success");
      if (act === "signout") runScenario("error");
      if (act === "todo-done") runScenario("undo");
      if (act === "toggle-guard") runScenario("loading");
    });

    draw();
    apply();
    return { draw };
  }

  return { ...kitGlobal, boot };
})();
