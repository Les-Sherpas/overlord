/* Shared mock engine for the three composer proposals: icons, data, chrome, state switching.
   Static only: no network, no framework. Each proposal owns its own render() and CSS. */

const ICONS = {
  paperclip: '<path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48"/>',
  ellipsis: '<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>',
  up: '<path d="M12 19V5"/><path d="m5 12 7-7 7 7"/>',
  down: '<path d="M12 5v14"/><path d="m19 12-7 7-7-7"/>',
  square: '<rect x="5" y="5" width="14" height="14" rx="2"/>',
  listend: '<path d="M16 12H3"/><path d="M16 6H3"/><path d="M10 18H3"/><path d="m16 16 5 5 5-5" transform="translate(-3 -4)"/>',
  queue: '<path d="M3 6h13"/><path d="M3 12h9"/><path d="M3 18h9"/><path d="m17 12 4 3-4 3z"/>',
  steer: '<path d="M5 12h14"/><path d="m12 5 7 7-7 7"/>',
  chevron: '<path d="m6 9 6 6 6-6"/>',
  chevronRight: '<path d="m9 18 6-6-6-6"/>',
  sparkles: '<path d="m12 3-1.9 5.8a2 2 0 0 1-1.3 1.3L3 12l5.8 1.9a2 2 0 0 1 1.3 1.3L12 21l1.9-5.8a2 2 0 0 1 1.3-1.3L21 12l-5.8-1.9a2 2 0 0 1-1.3-1.3z"/>',
  task: '<rect x="3" y="5" width="6" height="6" rx="1"/><path d="m3 17 2 2 4-4"/><path d="M13 6h8"/><path d="M13 12h8"/><path d="M13 18h8"/>',
  file: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>',
  folder: '<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>',
  terminal: '<polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/>',
  image: '<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.1-3.1a2 2 0 0 0-2.8 0L6 21"/>',
  x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
  retry: '<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M3 21v-5h5"/>',
  loader: '<path d="M21 12a9 9 0 1 1-6.22-8.56"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  alert: '<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>',
  clock: '<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>',
  play: '<polygon points="6 3 20 12 6 21 6 3"/>',
  pause: '<rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/>',
  pauseSmall: '<rect x="8" y="6" width="3" height="12" rx="1"/><rect x="13" y="6" width="3" height="12" rx="1"/>',
  cornerDown: '<polyline points="9 10 4 15 9 20"/><path d="M20 4v7a4 4 0 0 1-4 4H4"/>',
  edit: '<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/>',
  trash: '<path d="M3 6h18"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>',
  plus: '<path d="M5 12h14"/><path d="M12 5v14"/>',
  gauge: '<path d="m12 14 4-4"/><path d="M3.34 19a10 10 0 1 1 17.32 0"/>',
  shrink: '<path d="m15 15 6 6"/><path d="m15 9 6-6"/><path d="M21 16v5h-5"/><path d="M21 8V3h-5"/><path d="M3 16v5h5"/><path d="m3 21 6-6"/><path d="M3 8V3h5"/><path d="m9 9-6-6"/>',
  cpu: '<rect x="4" y="4" width="16" height="16" rx="2"/><rect x="9" y="9" width="6" height="6"/><path d="M9 2v2"/><path d="M15 2v2"/><path d="M9 20v2"/><path d="M15 20v2"/><path d="M2 9h2"/><path d="M2 15h2"/><path d="M20 9h2"/><path d="M20 15h2"/>',
  zap: '<path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/>',
  slash: '<path d="M22 2 2 22"/>',
  at: '<circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8"/>',
  hash: '<path d="M4 9h16"/><path d="M4 15h16"/><path d="M10 3 8 21"/><path d="M16 3l-2 18"/>',
  shield: '<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/>',
  grip: '<circle cx="9" cy="6" r="1"/><circle cx="9" cy="12" r="1"/><circle cx="9" cy="18" r="1"/><circle cx="15" cy="6" r="1"/><circle cx="15" cy="12" r="1"/><circle cx="15" cy="18" r="1"/>',
  message: '<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>',
  history: '<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/>',
  keyboard: '<rect x="2" y="6" width="20" height="12" rx="2"/><path d="M6 10h.01"/><path d="M10 10h.01"/><path d="M14 10h.01"/><path d="M18 10h.01"/><path d="M7 14h10"/>',
  send: '<path d="m22 2-7 20-4-9-9-4z"/><path d="M22 2 11 13"/>',
  merge: '<circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M6 21V9a9 9 0 0 0 9 9"/>',
  prune: '<path d="M12 2v6"/><path d="M12 22v-6"/><path d="m8 6 4 4 4-4"/><path d="m8 18 4-4 4 4"/>',
  rewind: '<path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/>',
  search: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>',
  info: '<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>',
};

const ic = (n, cls = "") =>
  `<svg class="ic ${cls}" viewBox="0 0 24 24" aria-hidden="true">${ICONS[n] ?? ""}</svg>`;

const esc = (s) =>
  String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/* ---------- Overlord's real copy and fixtures ---------- */

const D = {
  session: "FizzyMeitner",
  project: "/Users/dev/.herdr/wt/overlord/composer-redesign-proposals",
  ticket: { slug: "composer-redesign-proposals", title: "Composer redesign: research, 3 proposals" },
  model: { name: "Default", ref: "mimic/default" },
  sessionModel: { name: "Mimic Auto", ref: "mimic/auto" },
  thinking: "low",
  long: "Read the failing test in web/src/features/chat/Composer.test.tsx, find why the queue button loses its accessible name when the box is empty, and fix it without changing the keyboard model. Then run the composer's own test file and post the diff.",
  short: "Also check the hint line on a 320px phone",
  commands: [
    { name: "/new", detail: "Start a new conversation", icon: "plus" },
    { name: "/compact", detail: "Summarise to make room for more conversation…", icon: "prune" },
    { name: "/model", detail: "Change the model this session runs on", icon: "cpu" },
    { name: "/tree", detail: "Rewind to an earlier message…", icon: "rewind" },
    { name: "/skill:feature", detail: "Ship a feature from a description to merged pull requests", icon: "sparkles" },
  ],
  files: [
    { name: "@src/features/chat", detail: "Folder", folder: true },
    { name: "@Composer.tsx", detail: "src/features/chat/Composer.tsx" },
    { name: "@Queued.tsx", detail: "src/features/chat/Queued.tsx" },
    { name: "@ModelPicker.tsx", detail: "src/features/chat/ModelPicker.tsx" },
    { name: "@package.json", detail: "package.json" },
  ],
  commands_list: ["/new", "/compact", "/model", "/tree"],
  queue: [
    { text: "Also check the hint line on a 320px phone", kind: "steer" },
    { text: "And make sure the queue button is 44px on touch", kind: "queue" },
    { text: "Squash and merge once green", kind: "queue", sending: true },
  ],
  image: (() => {
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="112" height="112"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#dfe8f3"/><stop offset="1" stop-color="#b9cbe0"/></linearGradient></defs><rect width="112" height="112" fill="url(#g)"/><rect x="10" y="10" width="92" height="92" rx="8" fill="#fff" opacity=".8"/><rect x="20" y="22" width="48" height="8" rx="4" fill="#5e81ac" opacity=".65"/><rect x="20" y="38" width="66" height="5" rx="2.5" fill="#7e8c9c" opacity=".5"/><rect x="20" y="49" width="58" height="5" rx="2.5" fill="#7e8c9c" opacity=".5"/><rect x="20" y="66" width="72" height="24" rx="6" fill="#e3eaf3"/><rect x="26" y="74" width="30" height="8" rx="4" fill="#8fb4c4"/></svg>`;
    return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  })(),
};

/* ---------- shared bits of markup ---------- */

const chipIcon = { file: "file", folder: "folder", skill: "sparkles", task: "task", command: "terminal" };

/** A chip as Overlord draws it in the box: a tint by kind, an icon, the label. */
function chip(kind, label, opts = {}) {
  return `<span class="tchip tchip-${kind}${opts.missing ? " tchip-missing" : ""}">${ic(chipIcon[kind] ?? "file")}<span class="lb">${esc(label)}</span></span>`;
}

function imageThumbs(state) {
  if (!state.images?.length) return "";
  return `<ul class="thumbs" aria-label="Attached images">${state.images
    .map(
      (img, i) => `
    <li class="thumb${img.error ? " bad" : img.uploading ? " busy" : ""}">
      <img alt="${esc(`Attached image ${i + 1}`)}" src="${D.image}">
      ${img.uploading ? `<span class="veil" role="status">${ic("loader", "spin")}<span class="sr">Preparing image</span></span>` : ""}
      ${img.error ? `<button class="retry" type="button">${ic("retry")}Retry</button>` : ""}
      <button class="x" type="button" aria-label="Remove image ${i + 1}">${ic("x")}</button>
    </li>`,
    )
    .join("")}</ul>`;
}

function fileChips(state) {
  if (!state.files?.length) return "";
  return `<ul class="files" aria-label="Attached files">${state.files
    .map(
      (f) => `<li class="fchip">${f.uploading ? ic("loader", "spin") : ic("file")}<span class="nm">${esc(f.name)}</span><span class="sz">${f.uploading ? "uploading 8.2 MB…" : "8.2 MB"}</span><button class="x" type="button" aria-label="Remove ${esc(f.name)}">${ic("x")}</button></li>`,
    )
    .join("")}</ul>`;
}

function completion(kind, state) {
  const rows = kind === "slash" ? D.commands : D.files;
  const label = kind === "slash" ? "Commands" : "Files";
  return `<div class="pop completion" role="listbox" aria-label="${label}">
    ${rows
      .map(
        (r, i) => `<div class="opt${i === (state.opt ?? 0) ? " hl" : ""}" role="option" aria-selected="${i === (state.opt ?? 0)}">
        ${ic(r.icon ?? (r.folder ? "folder" : "file"))}
        <span class="lb mono">${esc(r.name)}</span>
        ${r.detail ? `<span class="dt">${esc(r.detail)}</span>` : ""}
      </div>`,
      )
      .join("")}
  </div>`;
}

function attachMenu() {
  const items = [
    ["image", "Image", "PNG, JPEG, GIF or WebP"],
    ["file", "File or video", "Any file up to 100 MB"],
    ["folder", "Folder", "Send a path the agent can read"],
    ["history", "Conversation excerpt", "Cite part of this chat"],
  ];
  return `<div class="pop menu" role="menu" aria-label="Attach">
    <div class="menu-head">Attach</div>
    ${items.map(([i, t, d]) => `<button class="mi" role="menuitem" type="button">${ic(i)}<span class="mi-t">${t}</span><span class="mi-d">${d}</span></button>`).join("")}
  </div>`;
}

function moreMenu() {
  const items = [
    ["history", "Rewind to an earlier message…", ""],
    ["prune", "Summarise to make room…", ""],
    ["message", "Start a new conversation", ""],
  ];
  return `<div class="pop menu" role="menu" aria-label="More conversation actions">
    <div class="menu-head">Conversation</div>
    ${items.map(([i, t, d]) => `<button class="mi" role="menuitem" type="button">${ic(i)}<span class="mi-t">${t}</span><span class="mi-d">${d}</span></button>`).join("")}
    <div class="menu-sep"></div>
    <div class="menu-head">This session</div>
    <button class="mi" role="menuitem" type="button">${ic("keyboard")}<span class="mi-t">Keyboard shortcuts</span><span class="mi-d">?</span></button>
  </div>`;
}

function modelMenu(state) {
  const rows = [
    { name: "Default", ref: "mimic/default", note: "the workspace's", cur: true },
    { name: "Mimic Auto", ref: "mimic/auto", note: "routes by task" },
    { name: "Mimic High", ref: "mimic/high", note: "slow, careful" },
    { name: "Claude Opus 4.5", ref: "anthropic/claude-opus-4-5", note: "" },
    { name: "GPT-6 Sol", ref: "openai/gpt-6-sol", note: "" },
  ];
  return `<div class="pop model" role="menu" aria-label="Model and thinking">
    <div class="menu-head"><span>Model and thinking</span><span class="keys"><kbd>⌥</kbd><kbd>P</kbd></span></div>
    <div class="search">${ic("search")}<span>Search models</span></div>
    ${rows
      .map(
        (r, i) => `<button class="mrow${i === (state.modelAt ?? 0) ? " hl" : ""}" role="menuitemradio" aria-checked="${!!r.cur}" type="button">
        <span class="nm">${esc(r.name)}</span>
        <span class="rf mono">${esc(r.ref)}</span>
        ${r.note ? `<span class="nt">${esc(r.note)}</span>` : ""}
        ${r.cur ? `<span class="cur">${ic("check")}current</span>` : ""}
      </button>`,
      )
      .join("")}
    <div class="menu-sep"></div>
    <div class="mrow static"><span class="nm">Thinking</span><span class="segsm">${["Off", "Low", "High"].map((l) => `<span class="${l.toLowerCase() === (state.thinking ?? "low") ? "on" : ""}">${l}</span>`).join("")}</span></div>
  </div>`;
}

/** The model chip both proposals place at the edge of the bar. */
function modelChip(state, label = null) {
  const m = state.model === "session" ? D.sessionModel : D.model;
  return `<button class="modelchip" type="button" aria-haspopup="menu" aria-expanded="${state.menu === "model"}">
    ${ic("cpu")}<span class="nm">${esc(label ?? m.name)}</span>${ic("chevron", "ch")}
  </button>`;
}

const KEY = { ctrl: "⌃", shift: "⇧", alt: "⌥", enter: "⏎", esc: "Esc", tab: "⇥" };
const kbd = (k) => `<kbd>${k}</kbd>`;

/* ---------- the app frame around the composer ---------- */

function frame(areaHtml, opts = {}) {
  const state = opts.state ?? {};
  const busy = !!state.busy;
  return `<div class="stagewrap">
  <div class="app" data-w="${opts.width ?? 1440}">
    <nav class="rail" aria-label="Rail">
      <span class="brand">o</span>
      <span class="item" aria-current="page">${ic("message")}</span>
      <span class="item">${ic("task")}</span>
      <span class="item">${ic("merge")}</span>
      <span class="item">${ic("file")}</span>
      <span class="spacer"></span>
      <span class="item">${ic("gauge")}</span>
    </nav>
    <section class="pane" aria-label="Chat with ${D.session}">
      <header class="pane-head">
        <span>${D.session}</span>
        <span class="state"><span class="dot${busy ? "" : " quiet"}"></span> ${busy ? "working" : state.stopped ? "stopped" : "between turns"}</span>
        <span class="right">${queuedText(state)}<span>${esc(opts.profile ?? "mimic/auto · low")}</span></span>
      </header>
      <div class="log"><div class="log-inner">
        ${opts.log ?? logStub(state)}
      </div></div>
      <div class="dock-area">${areaHtml}</div>
      ${opts.strip === false ? "" : strip(state)}
    </section>
  </div>
</div>`;
}

/** The chat header's queue count, from the state the proposal shows. */
function queuedText(state) {
  const n = (state.queue?.length ?? 0) + (state.steering?.length ?? 0);
  return n === 0 ? "" : `<span class="qcount">${n} queued</span>`;
}

function logStub(state) {
  const words = state.busy
    ? "Reading <code>web/src/features/chat/Composer.tsx</code> and its tests. The queue button loses its accessible name when the box is empty; I'm checking every branch that disables it."
    : "The composer is yours: tell me what to rework and I'll start with the box you type into.";
  return `<div class="eventline">${ic("history")}<span>Worked for 2m 14s</span><span class="t">14:02</span></div>
  <div class="turn"><p class="clamp">${words}</p></div>
  ${state.busy ? `<div class="eventline">${ic("loader", "spin")}<span>Reading Composer.test.tsx</span><span class="t">now</span></div>` : ""}`;
}

function strip() {
  return `<footer class="strip" aria-label="Status">
    <div class="cell"><span class="dot"></span>overlord <span class="mono">1.12.3</span></div>
    <span class="grow"></span>
    <div class="cell"><span class="pct">42%</span> Usage · 5h</div>
    <div class="cell"><span class="pct ok">18%</span> context · ${D.session} <button class="sum" type="button">${ic("shrink")}Summarise</button></div>
    <div class="cell">2 processes</div>
  </footer>`;
}

/* ---------- state catalogue ---------- */

const STATES = {
  idle: { label: "Idle", mode: "idle" },
  typing: { label: "Typing", mode: "idle", text: D.short },
  long: { label: "Long text", mode: "idle", text: D.long + " " + D.long },
  running: { label: "Running", mode: "busy", busy: true },
  queued: { label: "Running + 2 queued", mode: "busy", busy: true, queue: [D.queue[0], D.queue[1]], steering: [D.queue[2]] },
  selecting: { label: "Queue selected", mode: "busy", busy: true, text: D.short, selection: "queue", queue: [D.queue[2]] },
  sending: { label: "Sending", mode: "sending", busy: true, sending: true },
  failed: { label: "Failed send", mode: "failed", failed: "overlordd refused the prompt: the session's model is restarting.", text: D.short },
  image: { label: "Images + file", mode: "idle", text: "This is the shot with the clipped hint", images: [{}, { uploading: true }, { error: true }], files: [{ name: "demo.mov", uploading: true }] },
  toobig: { label: "Over the body cap", mode: "idle", text: "attach the recording and the two screenshots", images: [{}, {}], error: "The prompt is over 960 KiB: take an image out or shorten the text." },
  model: { label: "Model picker", mode: "idle", menu: "model", text: "Review the plan" },
  slash: { label: "Slash menu", mode: "idle", text: "/", menu: "slash" },
  attach: { label: "Attach menu", mode: "idle", menu: "attach" },
  disabled: { label: "Not ready", mode: "disabled", disabled: "FizzyMeitner is starting; it takes messages once it is ready." },
  stopped: { label: "Stopped (draft)", mode: "stopped", stopped: true, text: "Hold this until you're back" },
  chips: { label: "Chips in the text", mode: "idle", text: "please ", chips: true },
};

const GALLERY = ["idle", "typing", "running", "queued", "selecting", "sending", "failed", "image", "toobig", "chips", "disabled", "stopped", "long"];

/* ---------- boot ---------- */

function boot(proposal, render) {
  const params = new URLSearchParams(location.search);
  const body = document.body;
  const controls = document.getElementById("controls");
  const root = document.getElementById("root");
  let theme = params.get("theme") ?? "light";
  let width = params.get("width") ?? "768";
  let stateKey = params.get("state") ?? "idle";
  let gallery = params.has("gallery") ? params.get("gallery") !== "0" : false;
  let bare = params.has("bare");

  const applyTheme = () => {
    document.documentElement.classList.toggle("dark", theme === "dark");
    for (const b of controls?.querySelectorAll("[data-theme]") ?? []) b.setAttribute("aria-pressed", String(b.dataset.theme === theme));
  };
  const applyWidth = () => {
    for (const b of controls?.querySelectorAll("[data-width]") ?? []) b.setAttribute("aria-pressed", String(b.dataset.width === width));
    for (const b of controls?.querySelectorAll("[data-state]") ?? []) b.setAttribute("aria-pressed", String(b.dataset.state === stateKey));
    for (const b of controls?.querySelectorAll("[data-gallery]") ?? []) b.setAttribute("aria-pressed", String(gallery));
  };

  const draw = () => {
    applyTheme();
    applyWidth();
    if (gallery) {
      root.innerHTML = `<main class="gallery">
        <div class="gal-intro"><h1>${proposal.title}</h1><p>${proposal.lede}</p></div>
        ${GALLERY.map((k) => {
          const s = { ...STATES[k] };
          const content = render(s, { gallery: true, width: Number(width) });
          return `<div class="gal-cell" data-theme-block="${k}">
            <h3>${STATES[k].label}</h3>
            <div class="gal-frame" style="--w:${width}px">${content}</div>
          </div>`;
        }).join("")}
      </main>`;
    } else {
      const s = { ...STATES[stateKey] };
      root.innerHTML = frame(render(s, { width: Number(width) }), { state: s, width: Number(width), bare });
      body.classList.toggle("bare", bare);
    }
    document.title = `${proposal.short} — ${gallery ? "all states" : STATES[stateKey].label} — composer redesign`;
  };

  if (controls) {
    controls.innerHTML = `<b>${proposal.short}</b>
      <span class="grp" role="group" aria-label="Width">${["320", "768", "1440"].map((w) => `<button type="button" data-width="${w}">${w}px</button>`).join("")}</span>
      <span class="grp" role="group" aria-label="Theme"><button type="button" data-theme="light">Light</button><button type="button" data-theme="dark">Dark</button></span>
      <span class="grp" role="group" aria-label="State">${Object.entries(STATES).map(([k, v]) => `<button type="button" data-state="${k}">${v.label}</button>`).join("")}<button type="button" data-gallery="1">All states</button></span>
      <span class="note">static mockup · nothing sends</span>`;
    controls.addEventListener("click", (e) => {
      const b = e.target.closest("button");
      if (!b) return;
      if (b.dataset.theme) theme = b.dataset.theme;
      if (b.dataset.width) width = b.dataset.width;
      if (b.dataset.state) {
        stateKey = b.dataset.state;
        gallery = false;
      }
      if (b.dataset.gallery) gallery = !gallery;
      history.replaceState(null, "", `?theme=${theme}&width=${width}&state=${stateKey}${gallery ? "&gallery=1" : ""}${bare ? "&bare=1" : ""}`);
      draw();
    });
  }
  draw();
  return { draw };
}
