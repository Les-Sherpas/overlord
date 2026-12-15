/**
 * The kit's behaviour, inside a plugin's page (README sections 3 and 6): it reads the load token of its URL, says
 * `ready` once it runs, and from the host's `init` and `theme` frames sets every colour token as `--<token>` on the
 * root, the scheme as `data-overlord-scheme` and the two font stacks as `--font-sans` and `--font-mono`, so a page
 * styled with `var(--primary)` follows any theme and every scheme switch. It hands Escape and the dock's fold
 * shortcut to the host, since a key pressed in the frame never reaches the app. `window.overlordPlugin` is what the
 * plugin's own script calls. A message counts only from the parent window. No dependency: it runs in the plugin's page.
 */
import type {
  PluginBridgeAction,
  PluginBridgeError,
  PluginBridgeErrorReason,
  PluginBridgeToFrame,
  PluginSessionEvent,
  PluginThemeTokens,
  PluginTopic,
} from "@overlord/api/client/types.gen";
import { isAppShortcut, SCHEME_ATTRIBUTE } from "@overlord/core/artifacts/kit/messages";
// The kit's object is built as the SDK's own type, so the SDK plugin authors use cannot drift from what the kit offers.
import type { KitInit, OverlordPlugin } from "@overlord/plugin-sdk";

/** A request the host refused or could not do: its code, and its reason when the host knows more (contract 1.3). */
export class PluginRequestError extends Error {
  readonly code: string;
  readonly reason: PluginBridgeErrorReason | null;

  constructor(code: string, message: string, reason: PluginBridgeErrorReason | null = null) {
    super(message);
    this.name = "PluginRequestError";
    this.code = code;
    this.reason = reason;
  }
}

type Pending = {
  readonly resolve: (value: unknown) => void;
  readonly reject: (error: PluginRequestError) => void;
};

/** The host's frame, as `{v, kind, ...}`; null for anything else or from anyone else. */
function readHost(event: MessageEvent, parent: Window): Record<string, unknown> | null {
  const data: unknown = event.data;
  return event.source === parent &&
    typeof data === "object" &&
    data !== null &&
    (data as { v?: unknown }).v === 1
    ? (data as Record<string, unknown>)
    : null;
}

function applyTheme(doc: Document, theme: PluginThemeTokens): void {
  const root = doc.documentElement;
  for (const [name, value] of Object.entries(theme.colours)) {
    root.style.setProperty(`--${name}`, value);
  }
  root.style.setProperty("--font-sans", theme.fonts.sans);
  root.style.setProperty("--font-mono", theme.fonts.mono);
  root.setAttribute(SCHEME_ATTRIBUTE, theme.scheme);
}

/** Settles the request a `result` frame answers: with its value, or with its typed error. */
function settle(request: Pending | undefined, frame: Record<string, unknown>): void {
  const error = frame["error"] as PluginBridgeError | null | undefined;
  if (frame["ok"] === true) {
    request?.resolve(frame["value"]);
  } else {
    request?.reject(
      new PluginRequestError(
        error?.code ?? "unavailable",
        error?.message ?? "The host refused.",
        error?.reason ?? null,
      ),
    );
  }
}

/** Hands Escape and the dock's fold shortcut, pressed in the frame, to the host. */
function forwardKeys(doc: Document, parent: Window, token: string, signal: AbortSignal): void {
  doc.addEventListener(
    "keydown",
    (event) => {
      if (isAppShortcut(event)) {
        const { altKey, code, ctrlKey, key, metaKey, shiftKey } = event;
        parent.postMessage(
          { key: { altKey, code, ctrlKey, key, metaKey, shiftKey }, kind: "key", token, v: 1 },
          "*",
        );
      }
    },
    { capture: true, signal },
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
  const api: OverlordPlugin = {
    call: (op, params = {}) => request({ kind: "call", op, params }),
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
    openUrl: (url) => done(act({ a: "openUrl", url })),
    ready,
    subscribe: (topics) => done(request({ kind: "subscribe", topics })),
    setBadge: (count, label) => done(act({ a: "setBadge", count, label })),
    setSubtitle: (text) => done(act({ a: "setSubtitle", text })),
  };
  (win as unknown as { overlordPlugin: OverlordPlugin }).overlordPlugin = api;
  win.addEventListener(
    "message",
    (event) => {
      const frame = readHost(event, parent);
      if (frame === null) {
        return;
      }
      if (frame["kind"] === "init" || frame["kind"] === "theme") {
        const message = frame as unknown as PluginBridgeToFrame & { theme: PluginThemeTokens };
        applyTheme(doc, message.theme);
        if (message.kind === "init") {
          init(message as KitInit);
        } else if (themed) {
          for (const listener of listeners) {
            listener(message.theme);
          }
        }
        themed = true;
      } else if (frame["kind"] === "changed" && Array.isArray(frame["topics"])) {
        for (const listener of changedListeners) {
          listener(frame["topics"] as PluginTopic[]);
        }
      } else if (frame["kind"] === "result" && typeof frame["id"] === "number") {
        settle(pending.get(frame["id"]), frame);
        pending.delete(frame["id"]);
      } else if (frame["kind"] === "session-event") {
        const message = frame as unknown as Extract<PluginBridgeToFrame, { kind: "session-event" }>;
        for (const listener of sessionListeners) {
          listener(message.session, message.event);
        }
      }
    },
    { signal: stop.signal },
  );
  forwardKeys(doc, parent, token, stop.signal);
  parent.postMessage({ kind: "ready", token, v: 1 }, "*");
  return () => stop.abort();
}
