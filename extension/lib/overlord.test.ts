// `bun test` from the extension directory. `overlordProgram` and `overlordJson` against an in-memory child process,
// `apiVerb` against an injected fetch.
import { afterEach, describe, expect, test as it } from "bun:test";
import process from "node:process";
import { type FakeChild, fakeChild, launching } from "../fake-child.ts";
import { apiVerb, endpointOf, overlordJson, overlordProgram } from "./overlord.ts";

const saved = { ...process.env };

afterEach(() => {
  process.env = { ...saved };
});

describe("overlordProgram", () => {
  it("is $OVERLORD_EXE when set, `overlord` from PATH otherwise", () => {
    process.env["OVERLORD_EXE"] = "/opt/overlord";
    expect(overlordProgram()).toBe("/opt/overlord");
    process.env["OVERLORD_EXE"] = "";
    expect(overlordProgram()).toBe("overlord");
    delete process.env["OVERLORD_EXE"];
    expect(overlordProgram()).toBe("overlord");
  });
});

describe("endpointOf", () => {
  it("needs both the url and the token", () => {
    expect(endpointOf({ OVERLORD_URL: "http://h" })).toBeNull();
    expect(endpointOf({ OVERLORD_TOKEN: "t" })).toBeNull();
    expect(endpointOf({})).toBeNull();
    expect(endpointOf({ OVERLORD_TOKEN: "t", OVERLORD_URL: "http://h" })).toEqual({
      token: "t",
      url: "http://h",
    });
  });
});

describe("overlordJson", () => {
  /** `overlordJson` on a fresh in-memory child; `play` is the program's side, `settled` the call's outcome. */
  function call(
    play: (program: FakeChild) => void,
    timeoutMs?: number,
  ): { program: FakeChild; settled: Promise<Record<string, unknown>>; argv: readonly string[] } {
    const program = fakeChild();
    const { start, started } = launching(program);
    process.env["OVERLORD_EXE"] = "/opt/overlord";
    const settled = overlordJson(["guard", "check"], { tool: "bash" }, timeoutMs, start);
    play(program);
    expect(started).toHaveLength(1);
    expect(started[0]?.program).toBe("/opt/overlord");
    return { argv: started[0]?.args ?? [], program, settled };
  }

  it("runs `overlord <verb>` with the request on stdin and returns the JSON object it prints", async () => {
    const { argv, program, settled } = call((p) => {
      p.say('{"ok": ');
      p.say("true}\n");
      p.close(0);
    });
    expect(await settled).toEqual({ ok: true });
    expect(argv).toEqual(["guard", "check"]);
    expect(program.stdin()).toBe('{"tool":"bash"}');
  });

  it("a verb that does not answer in time is killed and rejected", async () => {
    const { program, settled } = call(() => undefined, 20);
    await expect(settled).rejects.toThrow("overlord guard check timed out after 20 ms");
    expect(program.kills).toEqual(["SIGKILL"]);
  });

  it.each(["[]", "null", "7", '"text"'])("a reply of %s is no JSON object", async (reply) => {
    const { settled } = call((p) => {
      p.say(`${reply}\n`);
      p.close(0);
    });
    await expect(settled).rejects.toThrow(`overlord guard check answered no JSON object: ${reply}`);
  });

  it("a reply that is not JSON says so, quoting its start", async () => {
    const { settled } = call((p) => {
      p.say("  nope \n");
      p.close(0);
    });
    await expect(settled).rejects.toThrow("overlord guard check answered no JSON: nope");
  });

  it("a failing exit names the stderr's first 200 characters, else the exit status", async () => {
    const bare = call((p) => p.close(3));
    await expect(bare.settled).rejects.toThrow("overlord guard check failed (exit 3)");
    const killed = call((p) => p.close(null, "SIGSEGV"));
    await expect(killed.settled).rejects.toThrow("overlord guard check failed (exit SIGSEGV)");
    const said = call((p) => {
      p.complain("  boom ");
      p.close(3);
    });
    await expect(said.settled).rejects.toThrow("overlord guard check failed (boom)");
    const long = call((p) => {
      p.complain("x".repeat(300));
      p.close(3);
    });
    await expect(long.settled).rejects.toThrow(`overlord guard check failed (${"x".repeat(200)})`);
  });

  it("a binary that cannot run is rejected naming the verb", async () => {
    const { settled } = call((p) => p.fail(new Error("spawn ENOENT")));
    await expect(settled).rejects.toThrow("overlord guard check could not run: spawn ENOENT");
  });
});

describe("apiVerb", () => {
  type Seen = { url: string; init: RequestInit | undefined };
  /** A fetcher answering `status` and `body`, recording the request it got. */
  function answering(status: number, body: unknown): { fetcher: typeof fetch; seen: Seen[] } {
    const seen: Seen[] = [];
    const fetcher = ((url: string | URL | Request, init?: RequestInit) => {
      seen.push({ init, url: String(url) });
      return Promise.resolve(
        new Response(typeof body === "string" ? body : JSON.stringify(body), { status }),
      );
    }) as typeof fetch;
    return { fetcher, seen };
  }
  const endpoint = { token: "tok", url: "http://daemon.test:9//" };
  function run(
    code: number,
    stdout: string,
    stderr = "",
  ): { code: number; stderr: string; stdout: string } {
    return { code, stderr, stdout };
  }

  it("posts the verb with the token and the stdin in base64, and returns the verb's JSON", async () => {
    const { fetcher, seen } = answering(200, run(0, '{"id": 7}\n'));
    expect(await apiVerb(endpoint, fetcher)(["ask", "raise"], "héllo")).toEqual({ id: 7 });
    expect(seen).toHaveLength(1);
    expect(seen[0]?.url).toBe("http://daemon.test:9/api/verb");
    expect(seen[0]?.init?.method).toBe("POST");
    expect(seen[0]?.init?.headers).toEqual({
      authorization: "Bearer tok",
      "content-type": "application/json",
      "x-overlord-cli": "1",
    });
    expect(JSON.parse(String(seen[0]?.init?.body))).toEqual({
      argv: ["ask", "raise"],
      stdin: Buffer.from("héllo").toString("base64"),
    });
  });

  it("sends no stdin when there is none", async () => {
    const { fetcher, seen } = answering(200, run(0, "{}"));
    await apiVerb(endpoint, fetcher)(["ask", "list"]);
    expect(JSON.parse(String(seen[0]?.init?.body))).toEqual({ argv: ["ask", "list"] });
  });

  it("a refusal names the verb and its JSON error, else the verb's own words", async () => {
    const refused = answering(200, run(1, '{"error": "no"}'));
    await expect(apiVerb(endpoint, refused.fetcher)(["ask", "raise"])).rejects.toThrow(
      "overlord ask raise failed: no",
    );
    const said = answering(200, run(1, "", "  plain words "));
    await expect(apiVerb(endpoint, said.fetcher)(["ask", "raise"])).rejects.toThrow(
      "overlord ask raise failed: plain words",
    );
    const out = answering(200, run(1, "stdout words", "stderr words"));
    await expect(apiVerb(endpoint, out.fetcher)(["ask", "raise"])).rejects.toThrow(
      "overlord ask raise failed: stdout words",
    );
  });

  it("an HTTP error names the status and the start of the body", async () => {
    const { fetcher } = answering(500, "internal");
    await expect(apiVerb(endpoint, fetcher)(["ask", "raise"])).rejects.toThrow(
      "overlord ask raise: overlordd answered 500: internal",
    );
  });

  it("a 200 that is not a verb's run is named, not left to a TypeError", async () => {
    const html = answering(200, "<html>login</html>");
    await expect(apiVerb(endpoint, html.fetcher)(["ask", "raise"])).rejects.toThrow(
      "overlord ask raise: overlordd answered no JSON: <html>login</html>",
    );
    for (const body of [
      { ok: true },
      { code: 1 },
      { code: "0", stderr: "", stdout: "{}" },
      [],
      null,
    ]) {
      const odd = answering(200, body);
      await expect(apiVerb(endpoint, odd.fetcher)(["ask", "raise"])).rejects.toThrow(
        `overlord ask raise: overlordd answered an unreadable reply: ${JSON.stringify(body)}`,
      );
    }
  });
});
