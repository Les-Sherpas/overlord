// `bun test` from this directory. The extension against a fake omp and a fake overlordd (a real HTTP server on a free
// port): what it posts, what it patches, and what it leaves alone. The cleaner itself is `overlord_core::clean`'s tests.
import { afterEach, describe, expect, test as it } from "bun:test";
import process from "node:process";
import register from "./overlord-clean.ts";

type Block = { type: "text"; text: string } | { type: "image"; data: string; mimeType: string };
type Event = { toolName: string; toolCallId: string; input: unknown; content: Block[] };
type Handler = (event: Event, ctx: unknown) => Promise<{ content?: Block[] } | undefined>;

const saved = { ...process.env };
const servers: { stop: (force: boolean) => void }[] = [];

afterEach(() => {
  process.env = { ...saved };
  for (const s of servers.splice(0)) {
    s.stop(true);
  }
});

// Invented bearer-shaped text and a registered value that contains it.
const BEARER = `ovl_a_${"0123abcd".repeat(4)}synthetic00`;
const WRAPPED = `vault-prefix/${BEARER}/vault-suffix`;
const FIXTURE_SECRETS = new RegExp(`${WRAPPED}|${BEARER}|hunter2hunter2`, "gu");

/** What the fake overlordd saw; its POST replaces the test fixture's secrets. */
type Fake = {
  url: string;
  posts: unknown[];
  tokens: (string | null)[];
  active: boolean;
};

function overlordd(
  initiallyActive: boolean,
  status: (active: boolean) => Response | Promise<Response> = (active) => Response.json({ active }),
  clean: (text: string) => string = (text) => text.replace(FIXTURE_SECRETS, "[secret]"),
): Fake {
  const fake: Fake = { active: initiallyActive, posts: [], tokens: [], url: "" };
  const server = Bun.serve({
    fetch: async (req) => {
      expect(new URL(req.url).pathname).toBe("/api/vault/clean");
      fake.tokens.push(req.headers.get("authorization"));
      if (req.method === "GET") {
        return status(fake.active);
      }
      const body = (await req.json()) as { texts: string[] };
      fake.posts.push(body);
      return Response.json({ texts: fake.active ? body.texts.map(clean) : body.texts });
    },
    port: 0,
  });
  servers.push(server);
  fake.url = `http://127.0.0.1:${server.port}`;
  return fake;
}

const notices = () => {
  const said: { text: string; level: string }[] = [];
  return {
    ctx: { ui: { notify: (text: string, level: string) => said.push({ level, text }) } },
    said,
  };
};

function load(url: string) {
  process.env = {
    HOME: "/nonexistent",
    OVERLORD_PROFILE: "worker",
    OVERLORD_SESSION: "Ann",
    OVERLORD_TOKEN: "ovl_a_tok",
    OVERLORD_URL: url,
  };
  const loaded: { handler: Handler | undefined; commands: string[] } = {
    commands: [],
    handler: undefined,
  };
  register({
    on: (name: string, h: Handler) => {
      if (name === "tool_result") loaded.handler = h;
    },
    registerCommand: (name: string) => {
      loaded.commands.push(name);
    },
  } as never);
  return loaded;
}

const result = (...texts: string[]): Event => ({
  content: texts.map((text) => ({ text, type: "text" as const })),
  input: {},
  toolCallId: "c1",
  toolName: "bash",
});

describe("overlord-clean", () => {
  it("registers nothing outside a session that has a token", () => {
    process.env = { HOME: "/nonexistent" };
    const none = { commands: [] as string[] };
    register({
      on: () => none.commands.push("on"),
      registerCommand: () => none.commands.push("cmd"),
    } as never);
    expect(none.commands).toEqual([]);
    process.env = { HOME: "/nonexistent", OVERLORD_PROFILE: "worker", OVERLORD_SESSION: "Ann" };
    register({
      on: () => none.commands.push("on"),
      registerCommand: () => none.commands.push("cmd"),
    } as never);
    expect(none.commands).toEqual([]);
  });

  it("patches the text blocks with what overlordd cleaned, the others as they were", async () => {
    const fake = overlordd(true);
    const loaded = load(fake.url);
    const { ctx, said } = notices();
    const image: Block = { data: "AAAA", mimeType: "image/png", type: "image" };
    const event = result("token=hunter2hunter2 ok", "nothing here");
    event.content.splice(1, 0, image);
    const patch = await loaded.handler?.(event, ctx);
    expect(patch).toEqual({
      content: [
        { text: "token=[secret] ok", type: "text" },
        image,
        { text: "nothing here", type: "text" },
      ],
    });
    expect(fake.posts).toEqual([{ texts: ["token=hunter2hunter2 ok", "nothing here"] }]);
    expect(fake.tokens.every((t) => t === "Bearer ovl_a_tok")).toBe(true);
    expect(said).toEqual([]);
  });

  it("masks invented session bearers in JSON diagnostics without posting while inactive", async () => {
    const fake = overlordd(false);
    const loaded = load(fake.url);
    const diagnostic = (value: string) =>
      JSON.stringify({
        sessions: { "synthetic-session": { pid: 42, spec: { env: { OVERLORD_TOKEN: value } } } },
      });
    const patch = await loaded.handler?.(
      result(diagnostic(BEARER), `authorization: Bearer ${BEARER}ready`),
      notices().ctx,
    );
    expect(patch).toEqual({
      content: [
        { text: diagnostic("[secret]"), type: "text" },
        { text: "authorization: Bearer [secret]ready", type: "text" },
      ],
    });
    expect(fake.posts).toEqual([]);
    expect(fake.tokens).toEqual(["Bearer ovl_a_tok"]);
  });

  it("posts the original text so the active cleaner can mask the whole registered value", async () => {
    const fake = overlordd(true);
    const loaded = load(fake.url);
    const metadata = "métadata ".repeat(50);
    const text = `${metadata}"${WRAPPED}" bearer="${BEARER}"`;
    const patch = await loaded.handler?.(result(text, "ready"), notices().ctx);
    expect(patch).toEqual({
      content: [
        { text: `${metadata}"[secret]" bearer="[secret]"`, type: "text" },
        { text: "ready", type: "text" },
      ],
    });
    expect(fake.posts).toEqual([{ texts: [text, "ready"] }]);
    expect(fake.tokens).toEqual(["Bearer ovl_a_tok", "Bearer ovl_a_tok"]);
  });

  it("masks session bearers still present in an older cleaner's answer", async () => {
    const fake = overlordd(true, undefined, (text) => text.replaceAll(WRAPPED, "[secret]"));
    const loaded = load(fake.url);
    const text = `vault="${WRAPPED}" bearer="${BEARER}"`;
    const patch = await loaded.handler?.(result(text), notices().ctx);
    expect(fake.posts).toEqual([{ texts: [text] }]);
    expect(patch).toEqual({
      content: [{ text: 'vault="[secret]" bearer="[secret]"', type: "text" }],
    });
  });

  it("posts nothing for a result without text", async () => {
    const fake = overlordd(true);
    const loaded = load(fake.url);
    const imageOnly: Event = {
      content: [{ data: "AAAA", mimeType: "image/png", type: "image" }],
      input: {},
      toolCallId: "c2",
      toolName: "read",
    };
    expect(await loaded.handler?.(imageOnly, notices().ctx)).toBeUndefined();
    expect(fake.posts).toEqual([]);
  });

  it("cleans the first text result after a grant, even immediately after an inactive answer", async () => {
    const fake = overlordd(false);
    const loaded = load(fake.url);
    const { ctx } = notices();
    expect(await loaded.handler?.(result("ordinary output"), ctx)).toBeUndefined();
    expect(fake.posts).toEqual([]);
    fake.active = true;
    expect(await loaded.handler?.(result("hunter2hunter2"), ctx)).toEqual({
      content: [{ text: "[secret]", type: "text" }],
    });
  });

  it("does not share an in-flight inactive answer with a later tool result", async () => {
    const entered = Promise.withResolvers<void>();
    const release = Promise.withResolvers<void>();
    const fake = overlordd(false, async (active) => {
      if (!active) {
        entered.resolve();
        await release.promise;
      }
      return Response.json({ active });
    });
    const loaded = load(fake.url);
    const { ctx } = notices();
    const earlier = loaded.handler?.(result("ordinary output"), ctx);
    await entered.promise;
    fake.active = true;
    const later = loaded.handler?.(result("hunter2hunter2"), ctx);
    release.resolve();
    const [unchanged, patch] = await Promise.all([earlier, later]);
    expect(unchanged).toBeUndefined();
    expect(patch).toEqual({ content: [{ text: "[secret]", type: "text" }] });
  });

  it.each([[{}], [null], [false], [{ active: "false" }], [{ active: 0 }]])(
    "withholds text when the status envelope is %j",
    async (status) => {
      const fake = overlordd(false, () => Response.json(status));
      const loaded = load(fake.url);
      const { ctx, said } = notices();
      for (const _ of [0, 1]) {
        const patch = await loaded.handler?.(result("synthetic tool output"), ctx);
        expect(patch?.content).toEqual([
          { text: expect.stringContaining("it was withheld"), type: "text" },
        ]);
      }
      expect(fake.posts).toEqual([]);
      expect(said).toHaveLength(1);
      expect(said[0]?.level).toBe("warning");
    },
  );

  it("withholds every text block with one warning when overlordd cannot be reached", async () => {
    const fake = overlordd(true);
    const url = fake.url;
    servers.pop()?.stop(true);
    const loaded = load(url);
    const { ctx, said } = notices();
    const image: Block = { data: "AAAA", mimeType: "image/png", type: "image" };
    const event = result("token=hunter2hunter2", "more");
    event.content.push(image);
    const patch = await loaded.handler?.(event, ctx);
    expect(patch?.content).toHaveLength(3);
    for (const block of [patch?.content?.[0], patch?.content?.[1]]) {
      expect(block?.type === "text" && block.text).toContain(
        "overlordd could not clean this result",
      );
      expect(block?.type === "text" && block.text).not.toContain("hunter2");
    }
    expect(patch?.content?.[2]).toEqual(image);
    expect(await loaded.handler?.(result("token=hunter2hunter2"), ctx)).toBeDefined();
    expect(said).toHaveLength(1);
    expect(said[0]?.level).toBe("warning");
    expect(said[0]?.text).toContain("results are withheld");
  });

  it("withholds the text blocks when the cleaner fails or answers unreadable texts while active", async () => {
    let failing = false;
    const server = Bun.serve({
      fetch: (req) =>
        req.method === "GET"
          ? Response.json({ active: true })
          : failing
            ? new Response("boom", { status: 500 })
            : Response.json({ texts: ["not the same count", "x"] }),
      port: 0,
    });
    servers.push(server);
    const loaded = load(`http://127.0.0.1:${server.port}`);
    const { ctx, said } = notices();
    for (const _ of [0, 1]) {
      const patch = await loaded.handler?.(result("a"), ctx);
      expect(patch?.content).toEqual([
        { text: expect.stringContaining("it was withheld"), type: "text" },
      ]);
      expect(said).toHaveLength(1);
      failing = true;
    }
  });

  it("warns again after overlordd was back in between", async () => {
    let up = false;
    const server = Bun.serve({
      fetch: async (req) => {
        if (!up) return new Response("down", { status: 503 });
        if (req.method === "GET") return Response.json({ active: true });
        const body = (await req.json()) as { texts: string[] };
        return Response.json({ texts: body.texts });
      },
      port: 0,
    });
    servers.push(server);
    const loaded = load(`http://127.0.0.1:${server.port}`);
    const { ctx, said } = notices();
    expect(await loaded.handler?.(result("a"), ctx)).toBeDefined();
    expect(said).toHaveLength(1);
    up = true;
    expect(await loaded.handler?.(result("a"), ctx)).toBeUndefined();
    expect(said).toHaveLength(1);
    up = false;
    expect(await loaded.handler?.(result("a"), ctx)).toBeDefined();
    expect(said).toHaveLength(2);
  });

  it("registers its status command", () => {
    const loaded = load("http://127.0.0.1:1");
    expect(loaded.commands).toEqual(["overlord-clean"]);
  });
});
