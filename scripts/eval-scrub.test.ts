// `bun test scripts/`: the scrub gate `just evals-test` runs over skills/, through its exported functions on temporary
// files.
import { afterAll, beforeAll, describe, expect, test as it } from "bun:test";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  check,
  checkFiles,
  loadMap,
  parseArgs,
  parseScrubMap,
  Scrubber,
  type ScrubMap,
  scrubFile,
  scrubFiles,
} from "./eval-scrub.ts";

const MAP: ScrubMap = {
  replace: [
    ["alice-dev", "owner"],
    ["alice-dev/agent-skills", "owner/skills"],
  ],
};
const DEFAULT_MAP = /\.local\/state\/overlord\/eval-scrub-map\.json$/u;
const TOKEN = `ghp_${"a".repeat(24)}`;

let dir: string;

beforeAll(async () => {
  dir = await mkdtemp(join(tmpdir(), "eval-scrub-"));
});

afterAll(async () => {
  await rm(dir, { force: true, recursive: true });
});

describe("Scrubber", () => {
  it("applies the longest original first, whole-word only", () => {
    const s = new Scrubber(MAP);
    expect(s.text("see alice-dev/agent-skills and alice-dev, not alice-devry")).toBe(
      "see owner/skills and owner, not alice-devry",
    );
  });

  it("writes a placeholder verbatim, `$` patterns included", () => {
    const s = new Scrubber({ replace: [["Acme", "X$&Y$1$$"]] });
    expect(s.text("hello Acme")).toBe("hello X$&Y$1$$");
  });

  it("deletes tokens, keeps each address's placeholder, spares safe addresses, rewrites homes", () => {
    const s = new Scrubber({ replace: [] });
    expect(s.text(`key ${TOKEN} end`)).toBe("key  end");
    expect(s.text(`OVERLORD_TOKEN=ovl_a_${"B".repeat(30)} end`)).toBe("OVERLORD_TOKEN= end");
    expect(s.text("a@b.org c@d.org a@b.org")).toBe(
      "person-1@example.test person-2@example.test person-1@example.test",
    );
    expect(s.text("git@github.com x@example.test")).toBe("git@github.com x@example.test");
    expect(s.text("/Users/jane.doe/code")).toBe("/home/user/code");
  });

  it("scrubs every string leaf of nested arrays and objects, keys and non-strings kept", () => {
    const s = new Scrubber(MAP);
    const out = s.value({ "alice-dev": [1, null, { deep: ["alice-dev", true] }], n: "a@b.org" });
    expect(out).toEqual({
      "alice-dev": [1, null, { deep: ["owner", true] }],
      n: "person-1@example.test",
    });
    expect(Object.keys(out as object)).toEqual(["alice-dev", "n"]);
  });
});

describe("scrubFile", () => {
  it("rewrites JSONL line by line, blank lines kept", () => {
    const text = '{"who":"alice-dev"}\n\n{"n":1}\n';
    expect(scrubFile("x.jsonl", text, new Scrubber(MAP))).toBe('{"who":"owner"}\n\n{"n":1}\n');
  });

  it("keeps a JSONL file with nothing to scrub byte-identical", () => {
    const text = '{ "n": 1 }\n{"m": [2]}\n';
    expect(scrubFile("x.jsonl", text, new Scrubber(MAP))).toBe(text);
  });

  it("rewrites JSON with the file's own indent and trailing newline", () => {
    const text = '{\n    "who": "alice-dev",\n    "list": [1]\n}\n';
    expect(scrubFile("x.json", text, new Scrubber(MAP))).toBe(
      '{\n    "who": "owner",\n    "list": [\n        1\n    ]\n}\n',
    );
  });

  it("rewrites a compact single-line JSON file compact", () => {
    expect(scrubFile("x.json", '{"who":"alice-dev"}', new Scrubber(MAP))).toBe('{"who":"owner"}');
  });

  it("names the file and line of a JSONL line that is not JSON", () => {
    expect(() => scrubFile("x.jsonl", '{"a":1}\n{bad\n', new Scrubber(MAP))).toThrow(
      "x.jsonl:2: not JSON",
    );
  });

  it("names a JSON file that is not JSON", () => {
    expect(() => scrubFile("x.json", "{bad", new Scrubber(MAP))).toThrow("x.json: not JSON");
  });

  it("keeps a JSON file with nothing to scrub byte-identical", () => {
    const text = '{"n": 1, "list": [1]}';
    expect(scrubFile("x.json", text, new Scrubber(MAP))).toBe(text);
  });

  it("scrubs any other file as plain text", () => {
    expect(scrubFile("x.md", "by alice-dev\n", new Scrubber(MAP))).toBe("by owner\n");
  });
});

describe("parseScrubMap", () => {
  it("accepts a map of [original, placeholder] pairs", () => {
    expect(parseScrubMap(MAP, "m")).toEqual(MAP);
    expect(parseScrubMap({ replace: [] }, "m")).toEqual({ replace: [] });
  });

  it.each([
    [null, 'm: must be {"replace": [[original, placeholder], …]}'],
    [{}, 'm: must be {"replace": [[original, placeholder], …]}'],
    [{ replace: [["a", "b"], ["alice"]] }, "m: replace[1] must be [original, placeholder]"],
    [{ replace: [["", "X"]] }, "m: replace[0] must be [original, placeholder]"],
    [{ replace: [["a", 1]] }, "m: replace[0] must be [original, placeholder]"],
    [{ replace: [[1, "x"]] }, "m: replace[0] must be [original, placeholder]"],
    [{ replace: [["a", "b", "c"]] }, "m: replace[0] must be [original, placeholder]"],
  ])("refuses %j", (raw, message) => {
    expect(() => parseScrubMap(raw, "m")).toThrow(message);
  });
});

describe("check", () => {
  it("names a map hit by its index, never the original", () => {
    expect(check("f", "ok\nby alice-dev", MAP)).toEqual([{ file: "f", kind: "map#0", line: 2 }]);
  });

  it("finds the built-in classes", () => {
    const text = `${TOKEN}\n/Users/jane\na@b.org git@github.com x@example.test`;
    expect(check("f", text, { replace: [] })).toEqual([
      { file: "f", kind: "token#0", line: 1 },
      { file: "f", kind: "home", line: 2 },
      { file: "f", kind: "email", line: 3 },
    ]);
  });

  it("reports nothing on a clean file", () => {
    expect(check("f", "nothing here\nperson-1@example.test", MAP)).toEqual([]);
  });
});

describe("parseArgs", () => {
  it("takes the files as they come and defaults to the unnamed state-dir map", () => {
    const o = parseArgs(["a.json", "b.txt"], undefined);
    expect(o).toMatchObject({ checkOnly: false, explicit: false, files: ["a.json", "b.txt"] });
    expect("error" in o ? "" : o.mapPath).toMatch(DEFAULT_MAP);
  });

  it("--map names the map and makes it explicit, wherever it stands among the files", () => {
    expect(parseArgs(["a", "--map", "m.json", "b"], undefined)).toEqual({
      checkOnly: false,
      explicit: true,
      files: ["a", "b"],
      mapPath: "m.json",
    });
  });

  it("the map variable names the map explicitly, and --map overrides it", () => {
    expect(parseArgs(["a"], "/v.json")).toMatchObject({ explicit: true, mapPath: "/v.json" });
    expect(parseArgs(["--map", "/m.json", "a"], "/v.json")).toMatchObject({ mapPath: "/m.json" });
  });

  it("an empty map variable names nothing", () => {
    const o = parseArgs(["a"], "");
    expect(o).toMatchObject({ explicit: false });
    expect("error" in o ? "" : o.mapPath).toMatch(DEFAULT_MAP);
  });

  it("--check is a flag, not a file", () => {
    expect(parseArgs(["--check", "a"], undefined)).toMatchObject({
      checkOnly: true,
      files: ["a"],
    });
  });

  it("--map without a file is an error, also as the last argument after a file", () => {
    expect(parseArgs(["a", "--map"], undefined)).toEqual({ error: "--map needs a file" });
  });
});

describe("loadMap", () => {
  it("reads the map it names", async () => {
    const path = join(dir, "load-ok.json");
    await writeFile(path, JSON.stringify(MAP));
    expect(await loadMap(path, true)).toEqual(MAP);
  });

  it("a missing map is empty when the run was not told to use it", async () => {
    expect(await loadMap(join(dir, "absent.json"), false)).toEqual({ replace: [] });
  });

  it("a missing map the run was told to use is an error naming it", async () => {
    const path = join(dir, "absent.json");
    await expect(loadMap(path, true)).rejects.toThrow(`${path}: no such map`);
  });

  it("a map that is not JSON is an error naming it, even by default", async () => {
    const path = join(dir, "load-bad.json");
    await writeFile(path, "{oops");
    await expect(loadMap(path, false)).rejects.toThrow(`${path}: not JSON`);
  });

  it("a map of the wrong shape is an error naming the entry", async () => {
    const path = join(dir, "load-shape.json");
    await writeFile(path, JSON.stringify({ replace: [["only-one"]] }));
    await expect(loadMap(path, true)).rejects.toThrow(
      `${path}: replace[0] must be [original, placeholder]`,
    );
  });
});

describe("checkFiles and scrubFiles", () => {
  it("checkFiles gathers the hits of each file in order", async () => {
    const a = join(dir, "hits-a.txt");
    const b = join(dir, "hits-b.txt");
    await writeFile(a, "fine\nby alice-dev\n");
    await writeFile(b, "/Users/jane\n");
    expect(await checkFiles([a, b], MAP)).toEqual([
      { file: a, kind: "map#0", line: 2 },
      { file: b, kind: "home", line: 1 },
    ]);
  });

  it("scrubFiles returns only the files that change, with their new text, and writes nothing", async () => {
    const changed = join(dir, "sf-changed.txt");
    const same = join(dir, "sf-same.txt");
    await writeFile(changed, "by alice-dev\n");
    await writeFile(same, "nobody\n");
    expect(await scrubFiles([changed, same], MAP)).toEqual([{ file: changed, text: "by owner\n" }]);
    expect(await readFile(changed, "utf8")).toBe("by alice-dev\n");
  });

  it("scrubFiles throws for a file that is not JSON", async () => {
    const bad = join(dir, "sf-bad.json");
    await writeFile(bad, "{oops");
    await expect(scrubFiles([bad], MAP)).rejects.toThrow(`${bad}: not JSON`);
  });
});
