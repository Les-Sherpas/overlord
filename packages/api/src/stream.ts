import { type EventStream, type EventStreamHandlers, platform } from "./platform";

/**
 * Opens overlordd's event stream at `path` (`/api/stream?project=…`) through the platform's transport, the platform's
 * base URL put in front.
 */
export function openEventStream(
  path: string,
  names: readonly string[],
  handlers: EventStreamHandlers,
): EventStream {
  return platform().openEventStream(`${platform().baseUrl}${path}`, names, handlers);
}
