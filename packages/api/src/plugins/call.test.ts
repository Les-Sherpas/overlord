import { describe, expect, it } from "vitest";
import { serve } from "../testing/fakeOverlordd";
import { callPluginOperation } from "./call";

const WORKSPACE = { key: "/w/overlord", main_session: "overlord-main", name: "overlord" };
const PIN = {
  created: null,
  done: "2026-12-11",
  expires: null,
  id: "pin 1",
  kind: "note",
  level: "info",
  links: [],
  path: null,
  source: null,
  text: "",
  title: "A pin",
  until: null,
};

const call = (op: Parameters<typeof callPluginOperation>[0]["op"], params: unknown = {}) =>
  callPluginOperation({ op, params, plugin: "probe@overlord", project: "/w/overlord" });

describe("callPluginOperation", () => {
  it("runs an operation under the plugin's header and the workspace key, and returns the value", async () => {
    let header: string | null = null;
    const calls = serve({
      "GET /api/plugin/v1/workspace": ({ request }) => {
        header = request.headers.get("x-overlord-plugin");
        return WORKSPACE;
      },
    });
    await expect(call("workspace.get")).resolves.toEqual({ ok: true, value: WORKSPACE });
    expect(header).toBe("probe@overlord");
    expect(calls).toMatchObject([
      { method: "GET", path: "/api/plugin/v1/workspace", query: { project: "/w/overlord" } },
    ]);
  });

  it("sends a path parameter in the path and the other params in the query", async () => {
    const calls = serve({
      "GET /api/plugin/v1/todos": () => ({ items: [], total: 0 }),
      "POST /api/plugin/v1/pins/:id/done": () => PIN,
    });
    await expect(call("pins.done", { id: "pin 1" })).resolves.toEqual({ ok: true, value: PIN });
    await call("todos.list", { band: "needs", limit: 5 });
    expect(calls).toMatchObject([
      { path: "/api/plugin/v1/pins/pin%201/done", query: { project: "/w/overlord" } },
      {
        path: "/api/plugin/v1/todos",
        query: { band: "needs", limit: "5", project: "/w/overlord" },
      },
    ]);
  });

  it("sends a storage write's key and value as the body and a read's key in the query", async () => {
    const calls = serve({
      "DELETE /api/plugin/v1/storage/value": () => ({ deleted: true }),
      "GET /api/plugin/v1/settings": () => ({ values: { board: "a/1" } }),
      "GET /api/plugin/v1/storage/value": () => ({ value: [1] }),
      "PUT /api/plugin/v1/storage/value": () => ({ used_bytes: 9 }),
    });
    await expect(call("storage.set", { key: "k", value: { a: [1] } })).resolves.toEqual({
      ok: true,
      value: { used_bytes: 9 },
    });
    await expect(call("storage.get", { key: "k" })).resolves.toEqual({
      ok: true,
      value: { value: [1] },
    });
    await call("storage.delete", { key: "k" });
    await expect(call("settings.get")).resolves.toEqual({
      ok: true,
      value: { values: { board: "a/1" } },
    });
    expect(calls).toMatchObject([
      { body: { key: "k", value: { a: [1] } }, method: "PUT", query: { project: "/w/overlord" } },
      { method: "GET", query: { key: "k", project: "/w/overlord" } },
      { method: "DELETE", query: { key: "k", project: "/w/overlord" } },
      { path: "/api/plugin/v1/settings" },
    ]);
    await expect(call("storage.get", {})).resolves.toMatchObject({
      error: { code: "invalid_params" },
    });
  });

  it("refuses params that do not fit the operation's schema without any request", async () => {
    const calls = serve({});
    for (const [op, params] of [
      ["pins.done", {}],
      ["todos.list", { limit: 999 }],
      ["tickets.get", { slug: "" }],
    ] as const) {
      const outcome = await call(op, params);
      expect(outcome).toMatchObject({ error: { code: "invalid_params" }, ok: false });
    }
    await expect(call("pins.done", null)).resolves.toMatchObject({
      error: { code: "invalid_params" },
    });
    expect(calls).toEqual([]);
  });

  it("returns the server's typed error as is", async () => {
    serve({
      "GET /api/plugin/v1/sessions": () =>
        Response.json({ code: "permission_denied", error: "not allowed" }, { status: 403 }),
      "GET /api/plugin/v1/tickets": () =>
        Response.json({ code: "rate_limited", error: "slow down" }, { status: 429 }),
    });
    await expect(call("sessions.list")).resolves.toEqual({
      error: { code: "permission_denied", message: "not allowed" },
      ok: false,
    });
    await expect(call("tickets.list")).resolves.toMatchObject({
      error: { code: "rate_limited", message: "slow down" },
    });
  });

  it("sends a GitHub query as the body and keeps the typed reason and GitHub failure of a refusal", async () => {
    const calls = serve({
      "POST /api/plugin/v1/github/graphql": ({ body }) =>
        (body as { owner: string }).owner === "acme"
          ? { data: { viewer: { login: "octocat" } }, token: { kind: "plugin" } }
          : Response.json(
              {
                code: "upstream",
                error: "the account's token lacks a scope",
                github: {
                  granted: ["repo"],
                  kind: "missing_scope",
                  needed: ["read:project"],
                  token: { kind: "account", name: null },
                },
                reason: { granted: ["repo"], kind: "missing_scope" },
              },
              { status: 502 },
            ),
    });
    const query = "{ viewer { login } }";
    await expect(
      call("github.graphql", { owner: "acme", query, variables: { n: 1 } }),
    ).resolves.toEqual({
      ok: true,
      value: { data: { viewer: { login: "octocat" } }, token: { kind: "plugin" } },
    });
    await expect(call("github.graphql", { owner: "Les-Sherpas", query })).resolves.toEqual({
      error: {
        code: "upstream",
        github: {
          granted: ["repo"],
          kind: "missing_scope",
          needed: ["read:project"],
          token: { kind: "account", name: null },
        },
        message: "the account's token lacks a scope",
        reason: { granted: ["repo"], kind: "missing_scope" },
      },
      ok: false,
    });
    expect(calls[0]).toMatchObject({
      body: { owner: "acme", query, variables: { n: 1 } },
      method: "POST",
      query: { project: "/w/overlord" },
    });
    await expect(call("github.graphql", { query })).resolves.toMatchObject({
      error: { code: "invalid_params" },
    });
  });

  it("sends an egress fetch as the body and keeps the words of a refusal waiting on the user", async () => {
    const answer = {
      body: '{"temp":3}',
      headers: { "content-type": "application/json" },
      status: 200,
    };
    const calls = serve({
      "POST /api/plugin/v1/net/fetch": ({ body }) =>
        typeof body === "object" &&
        body !== null &&
        "url" in body &&
        String(body.url).startsWith("https://api.example.com/")
          ? answer
          : Response.json(
              { error: "the secret op://Private/Weather/key waits for the user's approval #7" },
              { status: 403 },
            ),
    });
    const secret = { header: "Authorization", prefix: "Bearer ", ref: "op://Private/Weather/key" };
    await expect(
      call("net.fetch", { method: "GET", secret, url: "https://api.example.com/now" }),
    ).resolves.toEqual({ ok: true, value: answer });
    expect(calls[0]).toMatchObject({
      body: { method: "GET", secret, url: "https://api.example.com/now" },
      method: "POST",
      query: { project: "/w/overlord" },
    });
    await expect(call("net.fetch", { secret, url: "https://other.example.com/" })).resolves.toEqual(
      {
        error: {
          code: "upstream",
          message: "the secret op://Private/Weather/key waits for the user's approval #7",
        },
        ok: false,
      },
    );
    await expect(call("net.fetch", { method: "GET" })).resolves.toMatchObject({
      error: { code: "invalid_params" },
    });
  });

  it("calls an untyped failure upstream, and a request that never arrived unavailable", async () => {
    serve({
      "GET /api/plugin/v1/asks": () => Response.json({ error: "boom" }, { status: 500 }),
      "GET /api/plugin/v1/pins": () => {
        throw new TypeError("failed to fetch");
      },
    });
    await expect(call("asks.list")).resolves.toEqual({
      error: { code: "upstream", message: "boom" },
      ok: false,
    });
    await expect(call("pins.list")).resolves.toMatchObject({
      error: { code: "unavailable" },
      ok: false,
    });
  });

  it("calls an answer that breaks the schema upstream", async () => {
    serve({ "GET /api/plugin/v1/artifacts": () => ({ not: "a list" }) });
    await expect(call("artifacts.list")).resolves.toMatchObject({
      error: { code: "upstream" },
      ok: false,
    });
  });
});
