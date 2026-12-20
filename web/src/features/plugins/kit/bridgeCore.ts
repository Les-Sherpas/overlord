/**
 * The kit's behaviour, inside a plugin's page (README sections 3 and 6): it reads the load token of its URL, says
 * `ready` once it runs, and from the host's `init` and `theme` frames sets every colour token as `--<token>` on the
 * root, the scheme as `data-overlord-scheme` and `color-scheme`, and the two font stacks as `--font-sans` and
 * `--font-mono`, so a page styled with `var(--primary)` follows any theme and every scheme switch. It hands Escape and
 * the dock's fold shortcut to the host, since a key pressed in the frame never reaches the app. `window.overlordPlugin`
 * is what the plugin's own script calls. A message counts only from the parent window. No dependency: it runs in the
 * plugin's page.
 */
import type {
  PluginBridgeAction,
  PluginBridgeErrorReason,
  PluginGithubFailure,
  PluginGithubToken,
  PluginSessionEvent,
  PluginThemeTokens,
  PluginTopic,
} from "@overlord/api/client/types.gen";
// The kit's object is built as the SDK's own type, so the SDK plugin authors use cannot drift from what the kit offers.
import {
  buildCiteButton,
  type KitInit,
  type OverlordPlugin,
  type PluginFetchAnswer,
} from "@overlord/plugin-sdk";
import { forwardAppShortcuts, fromParent, setSchemeAttribute } from "../../../lib/frameKit";

/**
 * A request the host refused or could not do: its code, its reason when the host knows more (contract 1.3), and why
 * GitHub refused when a GitHub read failed (contract 1.11).
 */
export class PluginRequestError extends Error {
  readonly code: string;
  readonly reason: PluginBridgeErrorReason | null;
  readonly github: PluginGithubFailure | null;

  constructor(
    code: string,
    message: string,
    reason: PluginBridgeErrorReason | null = null,
    github: PluginGithubFailure | null = null,
  ) {
    super(message);
    this.name = "PluginRequestError";
    this.code = code;
    this.reason = reason;
    this.github = github;
  }
}

type Pending = {
  readonly resolve: (value: unknown) => void;
  readonly reject: (error: PluginRequestError) => void;
};

/** The host's frame, as `{v, kind, ...}`; null for anything else or from anyone else. */
function readHost(event: MessageEvent, parent: Window): Record<string, unknown> | null {
  const frame = fromParent(event, parent);
  return frame?.["v"] === 1 ? frame : null;
}

/** The host's theme: a colour per token, the scheme, the two font stacks, the interface text size. */
function isTheme(value: unknown): value is PluginThemeTokens {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  if (!("colours" in value && "fonts" in value && "scheme" in value)) {
    return false;
  }
  const { colours, fonts, scheme } = value;
  const text_scale = "text_scale" in value ? value.text_scale : undefined;
  return (
    (text_scale === undefined ||
      text_scale === null ||
      (typeof text_scale === "number" && text_scale > 0)) &&
    typeof colours === "object" &&
    colours !== null &&
    Object.values(colours).every((colour) => typeof colour === "string") &&
    (scheme === "light" || scheme === "dark") &&
    typeof fonts === "object" &&
    fonts !== null &&
    "sans" in fonts &&
    typeof fonts.sans === "string" &&
    "mono" in fonts &&
    typeof fonts.mono === "string"
  );
}

/** The host's `init` (its theme checked apart, by `isTheme`): its own and the plugin's context, and the grants. */
function isInit(frame: Record<string, unknown>): frame is KitInit {
  const { grants, host, plugin } = frame;
  return (
    frame["kind"] === "init" &&
    typeof host === "object" &&
    host !== null &&
    typeof plugin === "object" &&
    plugin !== null &&
    Array.isArray(grants) &&
    grants.every((grant) => typeof grant === "string") &&
    (frame["permissions"] === undefined || Array.isArray(frame["permissions"]))
  );
}

/** A list of topic names; a topic of a later contract minor is a name too, so the names are not checked further. */
function isTopics(value: unknown): value is PluginTopic[] {
  return Array.isArray(value) && value.every((topic) => typeof topic === "string");
}

/**
 * One followed session's event as the host relays it: its `type` and that type's own field are checked; an entry's
 * fields are the transcript's, relayed as the host read them, so they are not checked further.
 */
function isSessionEvent(value: unknown): value is PluginSessionEvent {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const event = value as Record<string, unknown>;
  switch (event.type) {
    case "entry":
      return typeof event.entry === "object" && event.entry !== null;
    case "live":
      return typeof event.live === "boolean";
    case "reset":
      return typeof event.reason === "string";
    default:
      return false;
  }
}

/** The reason beside a refusal's code (contract 1.3); null when the host gave none it could read. */
function reasonOf(value: unknown): PluginBridgeErrorReason | null {
  if (
    typeof value === "object" &&
    value !== null &&
    "kind" in value &&
    value.kind === "missing_scope" &&
    "granted" in value &&
    Array.isArray(value.granted) &&
    value.granted.every((scope) => typeof scope === "string")
  ) {
    return { granted: value.granted, kind: "missing_scope" };
  }
  return null;
}

function isStrings(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

/** Whose token a GitHub failure names, as contract 1.11 types it; null when it is not one. */
function tokenOf(value: unknown): PluginGithubToken | null {
  if (typeof value !== "object" || value === null || !("kind" in value)) {
    return null;
  }
  const name = "name" in value ? value.name : undefined;
  switch (value.kind) {
    case "app":
      return typeof name === "string" ? { kind: "app", name } : null;
    case "account":
      return name == null || typeof name === "string"
        ? { kind: "account", name: name ?? null }
        : null;
    case "plugin":
      return { kind: "plugin" };
    default:
      return null;
  }
}

/** Why GitHub refused, beside a refusal's code (contract 1.11); null when the host gave none it could read. */
function githubOf(value: unknown): PluginGithubFailure | null {
  if (typeof value !== "object" || value === null || !("kind" in value)) {
    return null;
  }
  const field = (name: string): unknown =>
    name in value ? (value as Record<string, unknown>)[name] : undefined;
  switch (value.kind) {
    case "missing_scope": {
      const granted = field("granted");
      const needed = field("needed");
      const token = tokenOf(field("token"));
      return isStrings(granted) && isStrings(needed) && token !== null
        ? { granted, kind: "missing_scope", needed, token }
        : null;
    }
    case "bad_credentials": {
      const token = tokenOf(field("token"));
      return token === null ? null : { kind: "bad_credentials", token };
    }
    case "no_token":
      return { kind: "no_token" };
    case "rate_limit": {
      const reset = field("reset_ts");
      return typeof reset === "number" || reset == null
        ? { kind: "rate_limit", reset_ts: reset ?? null }
        : null;
    }
    case "app_permissions": {
      const app = field("app");
      const owner = field("owner");
      const missing = field("missing");
      return typeof app === "string" && typeof owner === "string" && isStrings(missing)
        ? { app, kind: "app_permissions", missing, owner }
        : null;
    }
    default:
      return null;
  }
}

/**
 * Writes the theme on the page's root with its transitions held off, as the app's own switch does (next-themes'
 * `disableTransitionOnChange`): a colour that eased over 150 ms would show the old theme mid-switch, and the app snaps.
 * The hold is released on the next task, after a forced style read has drawn the new colours.
 */
function applyTheme(doc: Document, theme: PluginThemeTokens): void {
  const hold = doc.createElement("style");
  hold.textContent = "*,*::before,*::after{transition:none!important}";
  doc.head.appendChild(hold);
  const root = doc.documentElement;
  for (const [name, value] of Object.entries(theme.colours)) {
    root.style.setProperty(`--${name}`, value);
  }
  root.style.setProperty("--font-sans", theme.fonts.sans);
  root.style.setProperty("--font-mono", theme.fonts.mono);
  root.style.setProperty("--ui-text-scale", String(theme.text_scale ?? 1));
  // The browser's own parts (a select's list, a date picker, scrollbars, autofill) draw in this scheme too.
  root.style.colorScheme = theme.scheme;
  setSchemeAttribute(doc, theme.scheme);
  doc.defaultView?.getComputedStyle(doc.body ?? root).color;
  setTimeout(() => hold.remove(), 1);
}

/** Settles the request a `result` frame answers: with its value, or with its typed error. */
function settle(request: Pending | undefined, frame: Record<string, unknown>): void {
  if (frame["ok"] === true) {
    request?.resolve(frame["value"]);
    return;
  }
  const raw = frame["error"];
  const error = typeof raw === "object" && raw !== null ? raw : {};
  request?.reject(
    new PluginRequestError(
      "code" in error && typeof error.code === "string" ? error.code : "unavailable",
      "message" in error && typeof error.message === "string" ? error.message : "The host refused.",
      "reason" in error ? reasonOf(error.reason) : null,
      "github" in error ? githubOf(error.github) : null,
    ),
  );
}

/** Posts `message` with a fresh id, and a promise `settle` will end once the host's result for that id arrives. */
function requester(parent: Window, token: string, pending: Map<number, Pending>) {
  let next = 1;
  return (message: Record<string, unknown>): Promise<unknown> =>
    new Promise((resolve, reject) => {
      const id = next++;
      pending.set(id, { reject, resolve });
      parent.postMessage({ ...message, id, token, v: 1 }, "*");
    });
}

/** Installs the kit on `win`, reporting to `parent`; the returned function removes it (tests). */
export function install(win: Window, parent: Window = win.parent): () => void {
  const doc = win.document;
  const token = new URLSearchParams(win.location.search).get("plugin_load_token") ?? "";
  const stop = new AbortController();
  const pending = new Map<number, Pending>();
  const listeners = new Set<(theme: PluginThemeTokens) => void>();
  const changedListeners = new Set<(topics: readonly PluginTopic[]) => void>();
  const sessionListeners = new Set<(session: string, event: PluginSessionEvent) => void>();
  let themed = false;
  let init: (frame: KitInit) => void = () => undefined;
  const ready = new Promise<KitInit>((resolve) => {
    init = resolve;
  });
  const request = requester(parent, token, pending);
  const act = (action: PluginBridgeAction): Promise<unknown> => request({ action, kind: "action" });
  const done = (outcome: Promise<unknown>): Promise<void> => outcome.then(() => undefined);
  const cite: OverlordPlugin["cite"] = ({ facts = [], ref, title }) =>
    done(act({ a: "cite", facts: [...facts], ref, title }));
  const api: OverlordPlugin = {
    call: (op, params = {}) => request({ kind: "call", op, params }),
    fetch: (url, init = {}) =>
      // The host's `call` result is the operation's value: for net.fetch, the egress answer.
      request({
        kind: "call",
        op: "net.fetch",
        params: { ...init, url },
      }) as Promise<PluginFetchAnswer>,
    cite,
    citeButton: (row) => buildCiteButton(doc, cite, row),
    onChanged: (callback) => {
      changedListeners.add(callback);
      return () => changedListeners.delete(callback);
    },
    follow: (session, after) => done(request({ after, kind: "follow", session })),
    onTheme: (callback) => {
      listeners.add(callback);
      return () => listeners.delete(callback);
    },
    onSessionEvent: (callback) => {
      sessionListeners.add(callback);
      return () => sessionListeners.delete(callback);
    },
    openArtifact: (id) => done(act({ a: "openArtifact", id })),
    openSettings: () => done(act({ a: "openSettings" })),
    openUrl: (url) => done(act({ a: "openUrl", url })),
    ready,
    subscribe: (topics) => done(request({ kind: "subscribe", topics })),
    setBadge: (count, label) => done(act({ a: "setBadge", count, label })),
    setSubtitle: (text) => done(act({ a: "setSubtitle", text })),
  };
  Object.assign(win, { overlordPlugin: api });
  /** What each of the host's frames does, by its `kind`: a frame whose fields do not check out does nothing. */
  const onFrame = new Map<unknown, (frame: Record<string, unknown>) => void>([
    [
      "init",
      (frame) => {
        const theme = frame["theme"];
        if (isTheme(theme) && isInit(frame)) {
          applyTheme(doc, theme);
          init(frame);
          themed = true;
        }
      },
    ],
    [
      "theme",
      (frame) => {
        const theme = frame["theme"];
        if (isTheme(theme)) {
          applyTheme(doc, theme);
          if (themed) {
            for (const listener of listeners) {
              listener(theme);
            }
          }
          themed = true;
        }
      },
    ],
    [
      "changed",
      (frame) => {
        const topics = frame["topics"];
        if (isTopics(topics)) {
          for (const listener of changedListeners) {
            listener(topics);
          }
        }
      },
    ],
    [
      "result",
      (frame) => {
        const id = frame["id"];
        if (typeof id === "number") {
          settle(pending.get(id), frame);
          pending.delete(id);
        }
      },
    ],
    [
      "session-event",
      (frame) => {
        const { event, session } = frame;
        if (typeof session === "string" && isSessionEvent(event)) {
          for (const listener of sessionListeners) {
            listener(session, event);
          }
        }
      },
    ],
  ]);
  win.addEventListener(
    "message",
    (event) => {
      const frame = readHost(event, parent);
      if (frame !== null) {
        onFrame.get(frame["kind"])?.(frame);
      }
    },
    { signal: stop.signal },
  );
  forwardAppShortcuts(doc, stop.signal, (key) =>
    parent.postMessage({ key, kind: "key", token, v: 1 }, "*"),
  );
  parent.postMessage({ kind: "ready", token, v: 1 }, "*");
  return () => stop.abort();
}
