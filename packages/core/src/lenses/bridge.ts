/**
 * The bridge a lens frame talks to its host through: `overlord.get(path)` and `overlord.call(method, path, body)` in the
 * frame, each a promise of `{status, body}` (the body as text). The frame has no network (`LENS_CSP`): it posts a
 * request to the host, which reads a GET through `GET /api/lenses/{id}/read` and asks the user before any other method.
 */

/** frame → host: `{kind, call, method, path, body}`. */
export const LENS_REQUEST = "overlord-lens-request";
/** host → frame: `{kind, call, status, body}`. */
export const LENS_RESPONSE = "overlord-lens-response";

/** The script the frame runs before the lens's own HTML: it defines `window.overlord`. */
export const LENS_BRIDGE = `(()=>{let n=0;const waiting=new Map();addEventListener("message",(e)=>{const d=e.data;if(e.source!==parent||!d||d.kind!==${JSON.stringify(LENS_RESPONSE)})return;const done=waiting.get(d.call);if(done){waiting.delete(d.call);done({status:d.status,body:d.body});}});const send=(method,path,body)=>new Promise((done)=>{const call=++n;waiting.set(call,done);parent.postMessage({kind:${JSON.stringify(LENS_REQUEST)},call,method,path,body},"*");});window.overlord={get:(path)=>send("GET",path),call:(method,path,body)=>send(String(method).toUpperCase(),path,body)};})();`;

/** A request the frame posted. */
export type LensRequest = {
  readonly call: number;
  readonly method: string;
  readonly path: string;
  readonly body: unknown;
};

/** The request a frame's message carries, or null for any other message (or one that does not fit). */
export function lensRequestOf(data: unknown): LensRequest | null {
  if (typeof data !== "object" || data === null) {
    return null;
  }
  const { kind, call, method, path, body } = data as Record<string, unknown>;
  return kind === LENS_REQUEST &&
    typeof call === "number" &&
    typeof method === "string" &&
    /^[A-Z]+$/u.test(method) &&
    typeof path === "string"
    ? { body, call, method, path }
    : null;
}

/** `path` with the lens's workspace as its `project`, unless it names one; null for anything but an `/api/` path. */
export function lensApiPath(path: string, project: string): string | null {
  if (!path.startsWith("/api/")) {
    return null;
  }
  const url = new URL(path, "http://lens.invalid");
  if (!url.searchParams.has("project")) {
    url.searchParams.set("project", project);
  }
  return `${url.pathname}${url.search}`;
}
