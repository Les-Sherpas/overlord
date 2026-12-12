/**
 * A terminal tab's side of its WebSocket (`crates/overlord/src/terminal`): the socket's URL, what a close means, the
 * resize frame, and how long to wait before attaching again. The shell outlives a dropped socket for two minutes, so a
 * close that is not an end is retried; the shell's end and another tab taking it are final.
 */

/** overlordd's close codes (`terminal::CLOSE_*`). */
export const CLOSE_ENDED = 4000;
export const CLOSE_TAKEN = 4001;
export const CLOSE_BEHIND = 4002;

/** How a tab reads a closed socket: its shell is gone, another tab holds it, or attach again. */
export type CloseVerdict = "ended" | "taken" | "retry";

/** A close's verdict: the shell ended (4000) or another tab took it (4001); anything else attaches again. */
export function verdictOf(code: number): CloseVerdict {
  if (code === CLOSE_ENDED) {
    return "ended";
  }
  return code === CLOSE_TAKEN ? "taken" : "retry";
}

/**
 * The socket's absolute `ws:`/`wss:` URL: `path` under the API's `base` (empty for the page's own origin), resolved
 * against the page's `href`.
 */
export function socketUrl(base: string, href: string, path: string): string {
  const url = new URL(`${base}${path}`, href);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  return url.toString();
}

/** The text frame that sets the shell's window. */
export function resizeFrame(cols: number, rows: number): string {
  return JSON.stringify({ cols, rows, type: "resize" });
}

/** Retries back off to this: the shell is kept two minutes, so a few tries over a minute reach it. */
export const RETRY_MAX_MS = 8000;

/** The wait before attempt `n` (0-based) to attach again: 0.5 s doubling to `RETRY_MAX_MS`. */
export function retryDelay(n: number): number {
  return Math.min(RETRY_MAX_MS, 500 * 2 ** n);
}

/** Tries after which a tab stops attaching and says the shell is unreachable: past the shell's two minutes. */
export const RETRY_LIMIT = 20;
