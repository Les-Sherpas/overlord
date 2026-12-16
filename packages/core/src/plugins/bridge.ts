/**
 * The host half of the plugin bridge (README section 3 and 6): which message of a frame counts, the frames the host
 * posts back, the theme the frame is given, and what a frame's `setBadge` and `setSubtitle` mean for its tab. The wire
 * types and their zod schemas are the generated client's (`PluginBridgeToHost`, `PluginBridgeToFrame`), from the Rust
 * types. Pure: the frame's window, the token of its URL and the resolved CSS variables arrive as arguments.
 */

import type {
  Permission,
  PluginBridgeError,
  PluginBridgeToFrame,
  PluginContext,
  PluginHostInfo,
  PluginSurface,
  PluginThemeTokens,
} from "@overlord/api/client/types.gen";
import { zPluginBridgeToHost } from "@overlord/api/client/zod.gen";
import { THEME_TOKENS } from "@overlord/core/theme/themeTokens";
import type { z } from "zod";
import type { ScreenBadge } from "../dock/state";

/** A frame the screen posts, as the schema reads it. */
export type HostMessage = z.infer<typeof zPluginBridgeToHost>;

/** The contract this host serves. */
export const CONTRACT = { major: 1, minor: 5 } as const;

/** The longest sub-title a tab keeps. */
export const SUBTITLE_MAX = 40;

/** The two fields of a window's `message` event the host reads: who posted it and what. */
export type IncomingMessage = { readonly data: unknown; readonly source: unknown };

/** What a window message is to the frame it claims to come from. */
export type Read =
  | { readonly kind: "ignored" }
  | { readonly kind: "malformed" }
  | { readonly kind: "message"; readonly message: HostMessage };

const IGNORED: Read = { kind: "ignored" };
const MALFORMED: Read = { kind: "malformed" };

/** The load token a frame's `src` carries; empty when it carries none. */
export function frameToken(src: string): string {
  return new URL(src, "http://frame.invalid").searchParams.get("plugin_load_token") ?? "";
}

/**
 * `event` as a message of `frame`, whose URL carries `token`. A message not from that window, or not carrying that
 * token, is ignored (anyone can post to the app's window); one that passes both and does not fit the schema is
 * malformed, and the tab says the screen failed.
 */
export function readFrameMessage(event: IncomingMessage, frame: unknown, token: string): Read {
  if (frame === null || event.source !== frame) {
    return IGNORED;
  }
  const data = event.data;
  if (typeof data !== "object" || data === null || !("token" in data) || data.token !== token) {
    return IGNORED;
  }
  const read = zPluginBridgeToHost.safeParse(data);
  return read.success ? { kind: "message", message: read.data } : MALFORMED;
}

/** The first frame a screen gets, once its kit said `ready`: the kinds it was granted, and those permissions in full. */
export function initFrame(init: {
  readonly grants: readonly Permission[];
  readonly host: PluginHostInfo;
  readonly plugin: PluginContext;
  readonly surface: PluginSurface;
  readonly theme: PluginThemeTokens;
}): PluginBridgeToFrame {
  return {
    grants: init.grants.map((grant) => grant.kind),
    host: init.host,
    kind: "init",
    permissions: [...init.grants],
    plugin: init.plugin,
    surface: init.surface,
    theme: init.theme,
    v: 1,
  };
}

/** The answer to action `id`: its value, or the typed error. */
export function resultFrame(
  id: number,
  outcome:
    | { readonly ok: true; readonly value: unknown }
    | { readonly ok: false; readonly error: PluginBridgeError },
): PluginBridgeToFrame {
  return outcome.ok
    ? { id, kind: "result", ok: true, v: 1, value: outcome.value }
    : { error: outcome.error, id, kind: "result", ok: false, v: 1 };
}

/**
 * The theme a frame is given: every colour token of the app by name with the value the page resolves now (`read` is
 * the page's computed value of the custom property `--<name>`), the scheme, and the font stacks.
 */
export function themeTokensOf(
  scheme: PluginThemeTokens["scheme"],
  read: (property: string) => string,
  fonts: PluginThemeTokens["fonts"],
): PluginThemeTokens {
  return {
    colours: Object.fromEntries(THEME_TOKENS.map((token) => [token, read(`--${token}`).trim()])),
    fonts,
    scheme,
  };
}

/** The badge a `setBadge` makes: none for no count or a count of nothing, as the Brief's. */
export function badgeOf(count: number | null, label: string): ScreenBadge | null {
  return count === null || count <= 0 ? null : { count, label };
}

/** The sub-title a `setSubtitle` makes: trimmed, cut to `SUBTITLE_MAX`, none when empty. */
export function subtitleOf(text: string | null): string | null {
  const trimmed = text?.trim().slice(0, SUBTITLE_MAX) ?? "";
  return trimmed === "" ? null : trimmed;
}

/** Why a screen's tab shows as failed. */
export type FrameFailure =
  | { readonly kind: "mint"; readonly message: string }
  | { readonly kind: "not-ready" }
  | { readonly kind: "malformed" };

/** What Details says of a failure. */
export function failureDetails(failure: FrameFailure): string {
  switch (failure.kind) {
    case "mint":
      return `The host could not open the screen: ${failure.message}`;
    case "not-ready":
      return "The screen's page loaded but did not say it was ready within 8 seconds: it is missing, or its script did not run.";
    case "malformed":
      return "The screen sent a message that is not part of contract 1.";
  }
}
