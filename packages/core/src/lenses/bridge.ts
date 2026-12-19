/**
 * The bridge a lens frame talks to its host through: `overlord.get(path)` and `overlord.call(method, path, body)` in the
 * frame, each a promise of `{status, body}` (the body as text), and `overlord.fetch(url, init)` for an external HTTPS
 * API, a promise of `{status, ok, headers, body, json()}`. The frame has no network (`LENS_CSP`): it posts a request to
 * the host, which reads a GET through `GET /api/lenses/{id}/read`, asks the user before any other method, and sends a
 * fetch (method `FETCH`, `path` the URL, `body` the init `{method, headers, body, secret}`) to overlordd's egress proxy,
 * which asks the user before a secret is first used and injects it itself: the value never reaches the frame.
 */

/** frame → host: `{kind, call, method, path, body}`. */
export const LENS_REQUEST = "overlord-lens-request";
/** host → frame: `{kind, call, status, body, headers}` (`headers` only for a fetch). */
export const LENS_RESPONSE = "overlord-lens-response";

/** The script the frame runs before the lens's own HTML: it defines `window.overlord`. */
export const LENS_BRIDGE = `(()=>{let n=0;const waiting=new Map();addEventListener("message",(e)=>{const d=e.data;if(e.source!==parent||!d||d.kind!==${JSON.stringify(LENS_RESPONSE)})return;const done=waiting.get(d.call);if(done){waiting.delete(d.call);done({status:d.status,body:d.body,headers:d.headers});}});const send=(method,path,body)=>new Promise((done)=>{const call=++n;waiting.set(call,done);parent.postMessage({kind:${JSON.stringify(LENS_REQUEST)},call,method,path,body},"*");});window.overlord={get:(path)=>send("GET",path),call:(method,path,body)=>send(String(method).toUpperCase(),path,body),fetch:(url,init)=>send("FETCH",String(url),init===undefined?{}:init).then((r)=>({status:r.status,ok:r.status>=200&&r.status<300,headers:r.headers||{},body:r.body,json:()=>JSON.parse(r.body)}))};})();`;

/** The `method` of a request that is an external fetch: `path` is its URL and `body` its init. */
export const LENS_FETCH = "FETCH";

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
