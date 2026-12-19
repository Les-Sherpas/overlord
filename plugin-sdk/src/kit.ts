import type { CiteButtonElement } from "./citeButton.ts";
import type {
  PluginBridgeToFrame,
  PluginOperation,
  PluginSessionEvent,
  PluginThemeTokens,
  PluginTopic,
} from "./contract.gen.ts";

/** The contract version this SDK describes, and the one `fakeHost` serves by default. */
export const CONTRACT: { readonly major: 1; readonly minor: 11 } = { major: 1, minor: 11 };

/** Where `fetch` puts a secret the host holds by reference; exactly one of `header` and `query` (contract 1.10). */
export type PluginFetchSecret = {
  /** `op://Vault/Item/field`, `bw://<item id>/<field>`, or `secret:perso/NAME` / `secret:work/NAME`. */
  readonly ref: string;
  /** Puts the value in this request header ... */
  readonly header?: string;
  /** ... or in this query parameter. */
  readonly query?: string;
  /** Prepended to the value, e.g. `"Bearer "`. */
  readonly prefix?: string;
};

/** What `fetch` takes beside the url (contract 1.10). */
export type PluginFetchInit = {
  /** GET (default), HEAD, POST, PUT, PATCH or DELETE. */
  readonly method?: string;
  /** Request headers; Host, Cookie and hop-by-hop headers are refused. */
  readonly headers?: Readonly<Record<string, string>>;
  /** A text body: send JSON as a string with a content-type header. */
  readonly body?: string;
  /** At most one secret, injected by overlordd; its value never reaches the screen. */
  readonly secret?: PluginFetchSecret;
};

/** The external API's answer to `fetch` (contract 1.10). */
export type PluginFetchAnswer = {
  readonly status: number;
  /** Lower-cased names; `set-cookie` is dropped. */
  readonly headers: Readonly<Record<string, string>>;
  /** UTF-8 text, the secret's value masked as `[secret]`. */
  readonly body: string;
};

/** A row of a screen, as `cite` and `citeButton` take it (contract 1.6). */
export type CiteRow = {
  /** The row's handle within the screen: letters, digits, `.`, `_`, `:` and `-`, at most 64. */
  readonly ref: string;
  /** One line naming the row, as the user sees it. */
  readonly title: string;
  /** The row's facts as the user sees them, one per line; at most 20. */
  readonly facts?: readonly string[];
};

/** The host's answer to `ready`. */
export type KitInit = Extract<PluginBridgeToFrame, { kind: "init" }>;

/**
 * What the kit defines as `window.overlordPlugin` inside a plugin's page, at the contract version the host serves. The
 * kit (`web/src/features/plugins/kit/bridgeCore.ts`) builds its object as this type, so the two cannot drift. A minor
 * of the contract only adds members (README section 8); each says the minor that brought it.
 */
export type OverlordPlugin = {
  /** Resolves with the host's `init` once it arrives: `grants` holds the allowed kinds, `permissions` each with its scope. */
  readonly ready: Promise<KitInit>;
  /** Calls `callback` at each theme change after the first; returns the function that stops it. */
  readonly onTheme: (callback: (theme: PluginThemeTokens) => void) => () => void;
  /** Runs an `/api/plugin/v1` operation: resolves with its value, rejects with the host's typed error. */
  readonly call: (op: PluginOperation, params?: unknown) => Promise<unknown>;
  /**
   * One HTTPS request to any public host through overlordd's egress proxy (`call("net.fetch", { url, ...init })`): no
   * permission, logged per plugin, 60 calls a minute, answers up to 2 MiB. A secret is named by reference and injected
   * by overlordd; the first use of one for a host asks the user once. Rejects with the host's typed error, its message
   * saying why (a revoked host, a secret waiting for approval). The page's own global `fetch` stays refused by the
   * frame's CSP (contract 1.10).
   */
  readonly fetch: (url: string, init?: PluginFetchInit) => Promise<PluginFetchAnswer>;
  /**
   * Asks for `topics` to be relayed to `onChanged`, replacing any earlier set. Rejects with `permission_denied`, and
   * subscribes to nothing, when a topic needs a permission the plugin was not allowed (contract 1.1).
   */
  readonly subscribe: (topics: readonly PluginTopic[]) => Promise<void>;
  /** Calls `callback` with the subscribed topics that moved: read again what depends on them. Returns the stop function (contract 1.1). */
  readonly onChanged: (callback: (topics: readonly PluginTopic[]) => void) => () => void;
  /** Opens a page of a granted `links` origin in a new tab; the host's own loopback over http from contract 1.4. */
  readonly openUrl: (url: string) => Promise<void>;
  /** Opens the workspace's artifact `id` in the dock's Artifacts tab; needs `artifacts.read` (contract 1.4). */
  readonly openArtifact: (id: string) => Promise<void>;
  /**
   * Opens Settings → Plugins at this plugin's own settings, where the user sets its values and its GitHub token. Needs
   * no permission (contract 1.11).
   */
  readonly openSettings: () => Promise<void>;
  /**
   * Puts a citation of `row` in the main session's composer, as the dashboard's Cite does, never sending it; its handle
   * is `%<plugin>/<screen>#<ref>`. Needs `chat.cite` (contract 1.6).
   */
  readonly cite: (row: CiteRow) => Promise<void>;
  /**
   * A ready-made Cite button for `row`, drawn like the host's own (the kit's `plugin.css` styles `.overlord-cite` with
   * the theme's tokens): a click calls `cite`, the button reads "Cited" a moment once the host took it, and its title
   * says the host's refusal. Put it on the row; needs `chat.cite` (contract 1.6).
   */
  readonly citeButton: (row: CiteRow) => CiteButtonElement;
  /** Sets this screen's tab badge; a null or zero count removes it. `label` is what the count counts. */
  readonly setBadge: (count: number | null, label: string) => Promise<void>;
  /** Sets the text under this screen's tab name; null removes it. */
  readonly setSubtitle: (text: string | null) => Promise<void>;
  /**
   * Follows `session`'s conversation live from `after`, the `next` of its `sessions.transcript` read: resolves once the
   * host joined the stream, rejects with its typed error when no `transcript.read` covers the session. Its events reach
   * `onSessionEvent` (contract 1.2).
   */
  readonly follow: (session: string, after: string) => Promise<void>;
  /** Calls `callback` with each event of a followed session; returns the function that stops it. */
  readonly onSessionEvent: (
    callback: (session: string, event: PluginSessionEvent) => void,
  ) => () => void;
};

/** The part of a window the SDK reads; a page outside Overlord has no `overlordPlugin`. */
export type KitWindow = { readonly overlordPlugin?: OverlordPlugin };
