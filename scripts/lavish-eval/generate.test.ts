import { afterEach, describe, expect, test as it } from "bun:test";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  complete,
  extractHtml,
  type Fetch,
  GenerateError,
  generate,
  PLAYBOOKS,
  parsePrompts,
  stripBlock,
  systemText,
} from "./generate.ts";

const BLOCK = "# Overlord's look\n\nrules\n\n---\n\n";
const PAGE = `<!doctype html>\n<html data-theme="overlord"><body>x</body></html>`;

let dir = "";

afterEach(async () => {
  await rm(dir, { force: true, recursive: true });
});

function reply(content: string, status = 200): Fetch {
  return () =>
    Promise.resolve(
      new Response(JSON.stringify({ choices: [{ message: { content } }] }), { status }),
    );
}

describe("prompts.json", () => {
  it("holds 20 prompts, each naming known playbooks, and every playbook is used", async () => {
    const raw: unknown = JSON.parse(
      await readFile(new URL("prompts.json", import.meta.url), "utf8"),
    );
    const prompts = parsePrompts(raw);
    expect(prompts).toHaveLength(20);
    const used = new Set(prompts.flatMap((p) => p.playbooks));
    expect([...PLAYBOOKS].filter((p) => !used.has(p))).toEqual([]);
  });
  it("refuses a duplicate id, an unknown playbook and an empty prompt", () => {
    const ok = { id: "a", playbooks: ["table"], prompt: "x" };
    expect(() => parsePrompts([ok, ok])).toThrow(GenerateError);
    expect(() => parsePrompts([{ ...ok, playbooks: ["poster"] }])).toThrow(GenerateError);
    expect(() => parsePrompts([{ ...ok, prompt: " " }])).toThrow(GenerateError);
    expect(() => parsePrompts({})).toThrow(GenerateError);
  });
});

describe("the system text", () => {
  it("drops the design block from a playbook's output, keeping lavish's own text", () => {
    expect(stripBlock(`${BLOCK}playbook:\n  id: input\n`)).toBe("playbook:\n  id: input\n");
    expect(stripBlock("no block here\n")).toBe("no block here\n");
  });
  it("is the design output, then each playbook without the block again", () => {
    const text = systemText(`${BLOCK}design:\n  x\n`, [
      `${BLOCK}playbook: a\n`,
      `${BLOCK}playbook: b\n`,
    ]);
    expect(text).toBe(`${BLOCK}design:\n  x\n\nplaybook: a\n\nplaybook: b`);
    expect(text.match(/Overlord's look/gu)).toHaveLength(1);
  });
});

describe("extractHtml", () => {
  it("takes a bare document or the one inside a fence, and nothing else", () => {
    expect(extractHtml(PAGE)).toBe(`${PAGE}\n`);
    expect(extractHtml(`Here you go:\n\`\`\`html\n${PAGE}\n\`\`\`\nDone.`)).toBe(`${PAGE}\n`);
    expect(() => extractHtml("I cannot help with that.")).toThrow(GenerateError);
  });
});

describe("complete", () => {
  it("sends the key, the model and both messages, and answers the first choice", async () => {
    let seen:
      | { headers: unknown; body: { model: string; messages: { role: string; content: string }[] } }
      | undefined;
    const fetcher: Fetch = (_url, init) => {
      seen = { body: JSON.parse(String(init.body)), headers: init.headers };
      return reply("hello")("", init);
    };
    expect(
      await complete({ key: "k", model: "vendor/model", system: "SYS", user: "ask" }, fetcher),
    ).toBe("hello");
    expect(seen?.headers).toEqual({
      authorization: "Bearer k",
      "content-type": "application/json",
    });
    expect(seen?.body.model).toBe("vendor/model");
    expect(seen?.body.messages.map((m) => m.role)).toEqual(["system", "user"]);
    expect(seen?.body.messages[0]?.content).toBe("SYS");
    expect(seen?.body.messages[1]?.content).toStartWith("ask\n\n");
  });
  it("throws with the provider's answer on a refusal", async () => {
    const refused: Fetch = () =>
      Promise.resolve(new Response('{"error":{"message":"no credit"}}', { status: 402 }));
    await expect(
      complete({ key: "k", model: "m", system: "s", user: "u" }, refused),
    ).rejects.toThrow("402");
  });
});

function lavish(args: readonly string[]): string {
  return `${BLOCK}${args.join(" ")}\n`;
}

describe("generate", () => {
  const prompts = parsePrompts([
    { id: "one", playbooks: ["table"], prompt: "a" },
    { id: "two", playbooks: ["input", "table"], prompt: "b" },
  ]);

  it("writes a page per prompt, keeps existing ones unless forced, and records the model", async () => {
    dir = await mkdtemp(join(tmpdir(), "lavish-eval-"));
    const base = { corpus: dir, force: false, jobs: 2, key: "k", model: "m/x", only: [], prompts };
    expect(await generate(base, { fetcher: reply(PAGE), lavish })).toEqual(["one", "two"]);
    expect(await readFile(join(dir, "one.html"), "utf8")).toBe(`${PAGE}\n`);
    expect(JSON.parse(await readFile(join(dir, "manifest.json"), "utf8"))).toEqual({
      model: "m/x",
    });
    expect(await generate(base, { fetcher: reply(PAGE), lavish })).toEqual([]);
    expect(
      await generate({ ...base, force: true, only: ["two"] }, { fetcher: reply(PAGE), lavish }),
    ).toEqual(["two"]);
  });
  it("names the prompt whose reply is no document", async () => {
    dir = await mkdtemp(join(tmpdir(), "lavish-eval-"));
    const base = { corpus: dir, force: false, jobs: 1, key: "k", model: "m", only: [], prompts };
    await expect(generate(base, { fetcher: reply("sorry"), lavish })).rejects.toThrow("one:");
  });
});
