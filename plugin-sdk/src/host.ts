import type { CiteButtonElement } from "./citeButton.ts";
import type {
  Permission,
  PluginContext,
  PluginHostInfo,
  PluginOperation,
  PluginSessionEvent,
  PluginThemeTokens,
  PluginTopic,
} from "./contract.gen.ts";
import { refusals } from "./errors.ts";
import type {
  CiteRow,
  KitInit,
  OverlordPlugin,
  PluginFetchAnswer,
  PluginFetchInit,
} from "./kit.ts";

/**
 * What a screen's script works with: the host's init frame and the calls the kit offers. Every request rejects with this
 * package's `PluginRequestError` when the host refuses it.
 */
export type PluginHost = {
  readonly host: PluginHostInfo;
  readonly plugin: PluginContext;
  readonly theme: PluginThemeTokens;
  /** The kinds of permission the user allowed the plugin, e.g. `sessions.read`. */
  readonly grants: readonly string[];
  /** The same permissions with their exact scopes (owners, paths, origins). */
  readonly permissions: readonly Permission[];
  /** Calls `callback` at each theme change; returns the function that stops it. */
  readonly onTheme: (callback: (theme: PluginThemeTokens) => void) => () => void;
  /** Runs an `/api/plugin/v1` operation with its params: resolves with its value. */
  readonly call: (
    op: PluginOperation,
    params?: Readonly<Record<string, unknown>>,
  ) => Promise<unknown>;
  /** One HTTPS request through overlordd's egress proxy, a secret injected by reference; needs no permission (contract 1.10). */
  readonly fetch: (url: string, init?: PluginFetchInit) => Promise<PluginFetchAnswer>;
  /** Asks for `topics` to reach `onChanged`, replacing any earlier set; refused whole when one is not granted (contract 1.1). */
  readonly subscribe: (topics: readonly PluginTopic[]) => Promise<void>;
  /** Calls `callback` with the subscribed topics that moved; returns the function that stops it (contract 1.1). */
  readonly onChanged: (callback: (topics: readonly PluginTopic[]) => void) => () => void;
  /** Opens a page of a granted `links` origin in a new tab. */
  readonly openUrl: (url: string) => Promise<void>;
  /** Opens the workspace's artifact `id` in the dock's Artifacts tab; needs `artifacts.read` (contract 1.4). */
  readonly openArtifact: (id: string) => Promise<void>;
  /** Opens Settings → Plugins at this plugin's own settings; needs no permission (contract 1.10). */
  readonly openSettings: () => Promise<void>;
  /** Cites `row` in the main session's composer as `%<plugin>/<screen>#<ref>`, never sending it; needs `chat.cite` (contract 1.6). */
  readonly cite: (row: CiteRow) => Promise<void>;
  /** The kit's ready-made Cite button for `row`, styled like the host's own; a click calls `cite` (contract 1.6). */
  readonly citeButton: (row: CiteRow) => CiteButtonElement;
  /** Sets the screen's tab badge; a null or zero count removes it. */
  readonly setBadge: (count: number | null, label: string) => Promise<void>;
  /** Sets the text under the screen's tab name; null removes it. */
  readonly setSubtitle: (text: string | null) => Promise<void>;
  /** Follows `session`'s conversation live from `after`, the `next` of its `sessions.transcript` read (contract 1.2). */
  readonly follow: (session: string, after: string) => Promise<void>;
  /** Calls `callback` with each event of a followed session; returns the function that stops it (contract 1.2). */
  readonly onSessionEvent: (
    callback: (session: string, event: PluginSessionEvent) => void,
  ) => () => void;
};

/** The PluginHost over `kit` once it answered `ready` with `init`: the kit's refusals become this package's PluginRequestError. */
export function pluginHost(kit: OverlordPlugin, init: KitInit): PluginHost {
  return {
    call: (op, params) => refusals(kit.call(op, params)),
    cite: (row) => refusals(kit.cite(row)),
    citeButton: kit.citeButton,
    fetch: (url, init) => refusals(kit.fetch(url, init)),
    follow: (session, after) => refusals(kit.follow(session, after)),
    grants: init.grants,
    host: init.host,
    onChanged: kit.onChanged,
    onSessionEvent: kit.onSessionEvent,
    onTheme: kit.onTheme,
    openArtifact: (id) => refusals(kit.openArtifact(id)),
    openSettings: () => refusals(kit.openSettings()),
    openUrl: (url) => refusals(kit.openUrl(url)),
    permissions: init.permissions ?? [],
    plugin: init.plugin,
    setBadge: (count, label) => refusals(kit.setBadge(count, label)),
    setSubtitle: (text) => refusals(kit.setSubtitle(text)),
    subscribe: (topics) => refusals(kit.subscribe(topics)),
    theme: init.theme,
  };
}
