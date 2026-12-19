/**
 * An in-process Overlord host for a plugin's unit tests (README section 8), with no DOM: it answers `call` from the
 * test's `ops`, keeps the screen's subscription and follows, relays the topics and session events the test emits as
 * the host would, and refuses what the plugin's grants do not allow with the host's own rules (`../grants.ts`).
 */

import { buildCiteButton, type CiteDocument } from "../citeButton.ts";
import type {
  Permission,
  PluginBridgeError,
  PluginBridgeErrorCode,
  PluginBridgeErrorReason,
  PluginContext,
  PluginGithubFailure,
  PluginHostInfo,
  PluginOperation,
  PluginSessionEvent,
  PluginSurface,
  PluginThemeTokens,
  PluginTopic,
} from "../contract.gen.ts";
import { PluginRequestError } from "../errors.ts";
import { actionDenied, callDenied, subscribeDenied, transcriptDenied } from "../grants.ts";
import { type PluginHost, pluginHost } from "../host.ts";
import {
  type CiteRow,
  CONTRACT,
  type KitInit,
  type OverlordPlugin,
  type PluginFetchAnswer,
} from "../kit.ts";

/** The answer to one operation: its value, or a thrown PluginRequestError as the host's refusal. */
export type FakeOp = (params: Readonly<Record<string, unknown>>) => unknown;

export type FakeHostOptions = {
  readonly workspace?: string;
  readonly theme?: PluginThemeTokens;
  readonly plugin?: Partial<PluginContext>;
  readonly host?: Partial<PluginHostInfo>;
  /** The permissions the user allowed, as the manifest declares them; what they do not allow is refused. Default: none. */
  readonly grants?: readonly Permission[];
  /** What the screen is drawn as: a dock tab, or a dashboard card (contract 1.5). Default: `tab`. */
  readonly surface?: PluginSurface;
  /** The workspace's main session, the one a `transcript.read` of `main` covers. Default: none. */
  readonly main?: string;
  /** The answer to each operation the screen calls; calling one not here fails the test. */
  readonly ops?: Partial<Record<PluginOperation, FakeOp>>;
};

export type FakeBadge = { readonly count: number | null; readonly label: string };
export type FakeCall = {
  readonly op: PluginOperation;
  readonly params: Readonly<Record<string, unknown>>;
};
export type FakeFollow = { readonly session: string; readonly after: string };

/** A PluginHost for unit tests, plus controls that drive it and record what the host did for the screen. */
export type FakeHost = PluginHost & {
  /** The same fake as the kit's `window.overlordPlugin`, for a script that reads the kit itself. */
  readonly kit: OverlordPlugin;
  /** Changes the theme and calls each onTheme listener, as the host does on a switch. */
  readonly emitTheme: (theme: PluginThemeTokens) => void;
  /** Relays the subscribed ones of `topics` to onChanged, once each, as the host does when they move; nothing when none is. */
  readonly emitChanged: (topics: readonly PluginTopic[]) => void;
  /** Relays `event` to onSessionEvent when the screen follows `session`, as the host does; nothing otherwise. */
  readonly emitSessionEvent: (session: string, event: PluginSessionEvent) => void;
  /** Makes the next request (call, subscribe, follow, openUrl, openArtifact, openSettings, cite, setBadge, setSubtitle) reject with this error. */
  readonly refuseNext: (
    code: PluginBridgeErrorCode,
    message: string,
    reason?: PluginBridgeErrorReason,
    github?: PluginGithubFailure,
  ) => void;
  /** Each call the host ran, in order: refused ones are left out. */
  readonly calls: readonly FakeCall[];
  /** The topics the screen is subscribed to. */
  readonly subscribed: readonly PluginTopic[];
  /** Each follow the host accepted, in order. */
  readonly follows: readonly FakeFollow[];
  /** Each page the screen opened, in order. */
  readonly openedUrls: readonly string[];
  /** Each artifact the screen opened, in order. */
  readonly openedArtifacts: readonly string[];
  /** How many times the screen opened its settings (contract 1.10). */
  readonly openedSettings: number;
  /** Each row the screen cited, in order: refused ones are left out. */
  readonly cited: readonly CiteRow[];
  /** The last badge the screen set, or null before any. */
  readonly badge: FakeBadge | null;
  /** The last subtitle the screen set, or null before any or after a removal. */
  readonly subtitle: string | null;
};

export const DEFAULT_THEME: PluginThemeTokens = {
  colours: {
    background: "#ffffff",
    border: "#e4e4e7",
    foreground: "#0a0a0a",
    muted: "#f4f4f5",
    "muted-foreground": "#71717a",
    primary: "#2563eb",
    "primary-foreground": "#ffffff",
    secondary: "#f4f4f5",
    "secondary-foreground": "#18181b",
  },
  fonts: { mono: "ui-monospace, monospace", sans: "system-ui, sans-serif" },
  scheme: "light",
  text_scale: 1,
};

function initOf(options: FakeHostOptions, grants: readonly Permission[]): KitInit {
  return {
    grants: grants.map((grant) => grant.kind),
    host: { contract: { ...CONTRACT }, overlord_version: "0.0.0-test", ...options.host },
    kind: "init",
    permissions: [...grants],
    plugin: {
      id: "my-plugin",
      screen: "hello",
      version: "1.0.0",
      workspace: { name: options.workspace ?? "Workspace" },
      ...options.plugin,
    },
    surface: options.surface ?? "tab",
    theme: options.theme ?? DEFAULT_THEME,
    v: 1,
  };
}

/** Runs `op`'s answer from `ops`; a missing one is the test's own gap, said as such. */
async function answer(
  ops: Partial<Record<PluginOperation, FakeOp>>,
  op: PluginOperation,
  params: Readonly<Record<string, unknown>>,
): Promise<unknown> {
  const run = ops[op];
  if (run === undefined) {
    throw new Error(
      `fakeHost has no answer for ${op}: pass one in fakeHost({ ops: { "${op}": … } }).`,
    );
  }
  return await run(params);
}

export function fakeHost(options: FakeHostOptions = {}): FakeHost {
  const grants = options.grants ?? [];
  const main = options.main ?? null;
  const init = initOf(options, grants);
  let theme = init.theme;
  let badge: FakeBadge | null = null;
  let subtitle: string | null = null;
  let openedSettings = 0;
  let subscribed: readonly PluginTopic[] = [];
  let refusal: PluginRequestError | null = null;
  const calls: FakeCall[] = [];
  const follows: FakeFollow[] = [];
  const openedUrls: string[] = [];
  const openedArtifacts: string[] = [];
  const cited: CiteRow[] = [];
  const themeListeners = new Set<(theme: PluginThemeTokens) => void>();
  const changedListeners = new Set<(topics: readonly PluginTopic[]) => void>();
  const sessionListeners = new Set<(session: string, event: PluginSessionEvent) => void>();

  /** Runs `run` unless refuseNext armed a refusal or the grants refuse it (`denied`), as the host would. */
  async function request<T>(
    denied: PluginBridgeError | null,
    run: () => T | Promise<T>,
  ): Promise<T> {
    const refused = refusal;
    refusal = null;
    if (refused !== null) {
      throw refused;
    }
    if (denied !== null) {
      throw new PluginRequestError(
        denied.code,
        denied.message,
        denied.reason ?? null,
        denied.github ?? null,
      );
    }
    return await run();
  }

  function listen<L>(listeners: Set<L>, callback: L): () => void {
    listeners.add(callback);
    return () => {
      listeners.delete(callback);
    };
  }

  const kit: OverlordPlugin = {
    call: (op, params = {}) => {
      const args = params as Readonly<Record<string, unknown>>;
      return request(callDenied(grants, op, args, main), () => {
        calls.push({ op, params: args });
        return answer(options.ops ?? {}, op, args);
      });
    },
    fetch: (url, init = {}) =>
      kit.call("net.fetch", { ...init, url }) as Promise<PluginFetchAnswer>,
    follow: (session, after) =>
      request(transcriptDenied(grants, session, main), () => {
        follows.push({ after, session });
      }),
    onChanged: (callback) => listen(changedListeners, callback),
    onSessionEvent: (callback) => listen(sessionListeners, callback),
    onTheme: (callback) => listen(themeListeners, callback),
    openArtifact: (id) =>
      request(actionDenied(grants, { a: "openArtifact" }), () => {
        openedArtifacts.push(id);
      }),
    openSettings: () =>
      request(actionDenied(grants, { a: "openSettings" }), () => {
        openedSettings += 1;
      }),
    cite: (row) =>
      request(actionDenied(grants, { a: "cite" }), () => {
        cited.push(row);
      }),
    citeButton: (row) => {
      const doc: unknown = Reflect.get(globalThis, "document");
      if (doc === undefined) {
        throw new Error("citeButton needs a DOM: run this test under happy-dom or jsdom.");
      }
      // A DOM document has every member CiteDocument names; the SDK's lib carries no DOM types to say so.
      return buildCiteButton(doc as CiteDocument, kit.cite, row);
    },
    openUrl: (url) =>
      request(actionDenied(grants, { a: "openUrl", url }), () => {
        openedUrls.push(url);
      }),
    ready: Promise.resolve(init),
    setBadge: (count, label) =>
      request(null, () => {
        badge = { count, label };
      }),
    setSubtitle: (text) =>
      request(null, () => {
        subtitle = text;
      }),
    subscribe: (topics) =>
      request(subscribeDenied(grants, topics), () => {
        subscribed = [...topics];
      }),
  };

  return {
    ...pluginHost(kit, init),
    get badge() {
      return badge;
    },
    calls,
    cited,
    emitChanged: (topics) => {
      const relayed = [...new Set(topics)].filter((topic) => subscribed.includes(topic));
      if (relayed.length > 0) {
        for (const listener of changedListeners) {
          listener(relayed);
        }
      }
    },
    emitSessionEvent: (session, event) => {
      if (follows.some((follow) => follow.session === session)) {
        for (const listener of sessionListeners) {
          listener(session, event);
        }
      }
    },
    emitTheme: (next) => {
      theme = next;
      for (const listener of themeListeners) {
        listener(next);
      }
    },
    follows,
    kit,
    openedArtifacts,
    get openedSettings() {
      return openedSettings;
    },
    openedUrls,
    refuseNext: (code, message, reason, github) => {
      refusal = new PluginRequestError(code, message, reason ?? null, github ?? null);
    },
    get subscribed() {
      return subscribed;
    },
    get subtitle() {
      return subtitle;
    },
    get theme() {
      return theme;
    },
  };
}
