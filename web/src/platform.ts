import type { ApiPlatform, EventStream, EventStreamHandlers } from "@overlord/api/platform";
import { env } from "./env";
import { createCredential, getCredential } from "./lib/webauthn";

const COOKIE = "overlord_csrf";

/** The value of `overlord_csrf` in `document.cookie`; null when absent, empty, or unreadable from this origin. */
function csrfCookie(): string | null {
  for (const pair of document.cookie.split(";")) {
    const at = pair.indexOf("=");
    if (at !== -1 && pair.slice(0, at).trim() === COOKIE) {
      const value = decodeURIComponent(pair.slice(at + 1).trim());
      return value === "" ? null : value;
    }
  }
  return null;
}

/** A browser `EventSource` with credentials, delivering each named event to `handlers`. */
function openEventSource(
  url: string,
  names: readonly string[],
  handlers: EventStreamHandlers,
): EventStream {
  const source = new EventSource(url, { withCredentials: true });
  source.onopen = () => handlers.onOpen();
  source.onerror = () => handlers.onError(source.readyState === EventSource.CLOSED);
  for (const name of names) {
    source.addEventListener(name, (event) => {
      const message = event as MessageEvent<string>;
      handlers.onEvent({ data: message.data, lastEventId: message.lastEventId, name });
    });
  }
  return { close: () => source.close() };
}

/** The web app as `@overlord/api`'s platform: same origin unless `VITE_OVERLORD_API` says otherwise. */
export const webPlatform: ApiPlatform = {
  baseUrl: env.VITE_OVERLORD_API ?? "",
  credentials: "include",
  openEventStream: openEventSource,
  passkeys: { create: createCredential, get: getCredential },
  readCsrfCookie: csrfCookie,
  visibility: {
    isHidden: () => document.visibilityState === "hidden",
    subscribe: (listener) => {
      document.addEventListener("visibilitychange", listener);
      return () => document.removeEventListener("visibilitychange", listener);
    },
  },
};
