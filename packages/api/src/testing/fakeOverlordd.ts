import { vi } from "vitest";
import { client } from "../client/client.gen";

type Method = "DELETE" | "GET" | "PATCH" | "POST" | "PUT";

/** A request as overlordd received it: its JSON body (`undefined` when empty), path still percent-encoded. */
export interface Call {
  readonly body: unknown;
  readonly method: string;
  readonly path: string;
  readonly query: Readonly<Record<string, string>>;
}

export interface Received extends Call {
  /** The route's `:name` segments, decoded. */
  readonly params: Readonly<Record<string, string>>;
  readonly request: Request;
}

/** A `Response` goes back as is, anything else as its JSON body; a throw is the browser's failed fetch. */
export type Handler = (received: Received) => unknown;

/** Keyed `"<METHOD> <path>"`, where a `:name` segment matches any one segment. */
export type Routes = Readonly<Partial<Record<`${Method} /${string}`, Handler>>>;

/** overlordd without the route: for a request the page makes that the test has no stake in. */
export const notFound: Handler = () => Response.json({ error: "no such route" }, { status: 404 });

/** Every request no route answered since the last `takeUnmatched`, the setup file failing the test on any. */
const unmatched: string[] = [];

export function takeUnmatched(): string[] {
  return unmatched.splice(0);
}

function parseBody(text: string): unknown {
  if (text === "") {
    return undefined;
  }
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

/**
 * overlordd behind the generated client's fetch and the page's own `fetch` (a file read, an image download): each
 * request goes to the route its method and path name, and one no route names rejects as a failed fetch and fails the
 * test. `GET /api/sources/icons`, which every source mark reads, answers no uploaded icon when the test does not route
 * it, and stays out of the log. Returns the log of every routed request, in order.
 */
export function serve(routes: Routes): Call[] {
  const table = Object.entries(routes).flatMap(([key, handler]) => {
    const [method = "", pattern = ""] = key.split(" ");
    return handler === undefined ? [] : [{ handler, method, segments: pattern.split("/") }];
  });
  const calls: Call[] = [];
  const answer = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    // The page fetches a path relative to itself; the page here is the workspace.
    const request = new Request(
      input instanceof Request ? input : new URL(input, "http://workspace.test"),
      init,
    );
    const url = new URL(request.url);
    const call: Call = {
      body: parseBody(await request.clone().text()),
      method: request.method,
      path: url.pathname,
      query: Object.fromEntries(url.searchParams),
    };
    const segments = call.path.split("/");
    for (const route of table) {
      const params = route.method === call.method ? match(route.segments, segments) : null;
      if (params !== null) {
        calls.push(call);
        const answered = await route.handler({ ...call, params, request });
        return answered instanceof Response ? answered : Response.json(answered);
      }
    }
    return unrouted(call);
  };
  client.setConfig({ baseUrl: "http://workspace.test", fetch: answer });
  vi.stubGlobal("fetch", answer);
  return calls;
}

/** What answers a request no route of the test names: the icons every source mark reads (none), the dashboard's layout (no card placed), lenses and pinned messages (none), the plugins the dock lists
 * and the marketplaces Settings → Plugins lists (none), the nodes' machine-change requests every chat reads (none), a
 * ticket's history (empty, so a panel opens without one), else a failed fetch. */
function unrouted(call: Call): Response {
  if (call.method === "GET" && call.path === "/api/sources/icons") {
    return Response.json({ icons: [] });
  }
  if (call.method === "GET" && call.path === "/api/dashboard/layout") {
    return Response.json({ cards: [] });
  }
  if (call.method === "GET" && call.path === "/api/lenses") {
    return Response.json({ lenses: [] });
  }
  if (call.method === "GET" && call.path === "/api/message-pins") {
    return Response.json([]);
  }
  if (call.method === "GET" && call.path === "/api/plugins") {
    return Response.json({
      overlord_version: "10.1.0",
      plugins_enabled: true,
      plugins: [],
    });
  }
  if (call.method === "GET" && call.path === "/api/plugins/marketplaces") {
    return Response.json({ marketplaces: [], offered: null });
  }
  if (call.method === "GET" && call.path === "/api/node-approvals") {
    return Response.json({ approvals: [] });
  }
  if (call.method === "GET" && call.path === "/api/chantiers") {
    return Response.json({
      chantiers: [],
      configured: false,
      default_section: "To do",
      done: [],
      titles: [],
      week_start: "wednesday",
    });
  }
  if (call.method === "GET" && call.path === "/api/approvals") {
    return Response.json({ approvals: [] });
  }
  if (call.method === "GET" && /^\/api\/tickets\/[^/]+\/history$/u.test(call.path)) {
    return Response.json({ entries: [], head: null, next_before: null });
  }
  unmatched.push(`${call.method} ${call.path}`);
  throw new TypeError(`fakeOverlordd: no route for ${call.method} ${call.path}`);
}

function match(pattern: readonly string[], path: readonly string[]): Record<string, string> | null {
  if (pattern.length !== path.length) {
    return null;
  }
  const params: Record<string, string> = {};
  for (const [i, part] of pattern.entries()) {
    const actual = path[i] ?? "";
    if (part.startsWith(":")) {
      params[part.slice(1)] = decodeURIComponent(actual);
    } else if (part !== actual) {
      return null;
    }
  }
  return params;
}
