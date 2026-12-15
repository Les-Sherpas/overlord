/**
 * What `@overlord/api` needs from the platform it runs on. The package itself touches no DOM, no storage and no
 * transport: the app implements this once and hands it to `configureApi` before its first request (the web app in
 * `web/src/platform.ts`, a native app in its own entry point).
 */

/** One named server-sent event: the frame's event name, its data text and the stream's last event id. */
export interface StreamEvent {
  readonly name: string;
  readonly data: string;
  readonly lastEventId: string;
}

/** The callbacks of an open event stream. `closed` on an error: the transport gave up and will not reconnect itself. */
export interface EventStreamHandlers {
  readonly onOpen: () => void;
  readonly onError: (closed: boolean) => void;
  readonly onEvent: (event: StreamEvent) => void;
}

/** An open stream; `close` is idempotent. */
export interface EventStream {
  readonly close: () => void;
}

/** Whether the app is in the foreground. A background app holds no stream: a browser caps connections per origin. */
export interface Visibility {
  readonly isHidden: () => boolean;
  /** Calls `listener` on every change; returns the unsubscribe. */
  readonly subscribe: (listener: () => void) => () => void;
}

export interface ApiPlatform {
  /** Where overlordd answers: the empty string for the same origin. */
  readonly baseUrl: string;
  /** Whether the transport sends the session cookie on every request. */
  readonly credentials: "include" | "same-origin" | "omit";
  /** The CSRF token in overlordd's readable cookie, where the platform can see it; null otherwise. */
  readonly readCsrfCookie: () => string | null;
  /** Opens `url` (absolute) as a server-sent event stream delivering the events named in `names`. */
  readonly openEventStream: (
    url: string,
    names: readonly string[],
    handlers: EventStreamHandlers,
  ) => EventStream;
  readonly visibility: Visibility;
}

let current: ApiPlatform | null = null;

export function setPlatform(platform: ApiPlatform): void {
  current = platform;
}

export function platform(): ApiPlatform {
  if (current === null) {
    throw new Error(
      "@overlord/api: configureApi(platform, queryClient) must run before any request or stream",
    );
  }
  return current;
}
