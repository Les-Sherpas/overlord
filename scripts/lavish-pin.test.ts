// `bun test scripts/`: the lavish pin bump's pure parts and the refusals it makes before it would run npm, in a scratch
// repository.
import { afterEach, describe, expect, test as it } from "bun:test";
import { chmod, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { findNpm, lockProblem, main, PinError, pin, repinRow } from "./lavish-pin.ts";

const ROW_TAIL =
  "lavish-axi need=design bin=node_modules/lavish-axi/dist/cli.mjs probe=lavish-axi check=node {path} --version";
const PINS = `# header\nbinary bun 1.4.4 aa https://x/bun need=hard\nnpm lavish-axi 0.1.100 0000 ${ROW_TAIL}\n`;
const PACKAGE = `{\n  "name": "overlord-lavish",\n  "version": "0.0.0",\n  "private": true,\n  "dependencies": {\n    "lavish-axi": "0.1.100"\n  }\n}\n`;
const OLD_LOCK = `{"lockfileVersion":3,"packages":{"":{},"node_modules/lavish-axi":{"version":"0.1.100","integrity":"sha512-old"}}}`;
let dir = "";

afterEach(async () => {
  await rm(dir, { force: true, recursive: true });
});

type Scratch = { repo: string; root: string; env: Record<string, string | undefined> };

async function scratch(): Promise<Scratch> {
  dir = await mkdtemp(join(tmpdir(), "lavish-pin-"));
  const repo = join(dir, "repo");
  const root = join(dir, "root");
  await mkdir(join(repo, "packaging/lavish"), { recursive: true });
  await mkdir(join(root, "bin"), { recursive: true });
  await writeFile(join(repo, "packaging/lavish/package.json"), PACKAGE);
  await writeFile(join(repo, "packaging/lavish/package-lock.json"), OLD_LOCK);
  await writeFile(join(repo, "packaging/pins.lock"), PINS);
  await writeFile(join(root, "bin/npm"), "#!/bin/sh\n");
  await chmod(join(root, "bin/npm"), 0o755);
  return { env: { OVERLORD_ROOT: root }, repo, root };
}

async function files(s: Scratch): Promise<string[]> {
  return await Promise.all(
    [
      "packaging/lavish/package.json",
      "packaging/lavish/package-lock.json",
      "packaging/pins.lock",
    ].map((f) => readFile(join(s.repo, f), "utf8")),
  );
}

describe("repinRow", () => {
  it("rewrites the version and checksum of the lavish row and nothing else", () => {
    expect(repinRow(PINS, "0.2.0", "abc")).toBe(PINS.replace("0.1.100 0000", "0.2.0 abc"));
  });
  it("refuses a pins.lock without the row", () => {
    expect(() => repinRow("npm other 1.0.0 x y\n", "0.2.0", "abc")).toThrow(PinError);
  });
});

describe("lockProblem", () => {
  const lock = (packages: Record<string, object>, lockfileVersion = 3) => ({
    lockfileVersion,
    packages,
  });
  const lavish = (version: string) => ({
    "node_modules/lavish-axi": { version, integrity: "sha512-x" },
  });
  it("accepts a v3 lockfile that pins lavish with an integrity on every package, links excepted", () => {
    expect(
      lockProblem(
        lock({ "": {}, ...lavish("0.2.0"), "node_modules/self": { link: true } }),
        "0.2.0",
      ),
    ).toBeUndefined();
  });
  it("names a v2 lockfile, another lavish version and a package without integrity", () => {
    for (const bad of [
      lock({ "": {}, ...lavish("0.2.0") }, 2),
      lock({ "": {}, ...lavish("0.1.100") }),
      lock({ "": {}, ...lavish("0.2.0"), "node_modules/x": { version: "1.0.0" } }),
    ]) {
      expect(lockProblem(bad, "0.2.0")).toContain("does not pin lavish-axi 0.2.0");
    }
  });
});

describe("findNpm", () => {
  it("takes the runtime's bin first, then PATH, else nothing", async () => {
    const s = await scratch();
    expect(findNpm(s.root, "/nonexistent")).toBe(join(s.root, "bin/npm"));
    const other = join(dir, "other");
    await mkdir(other);
    await writeFile(join(other, "npm"), "#!/bin/sh\n");
    await chmod(join(other, "npm"), 0o755);
    expect(findNpm(join(dir, "empty"), `/nonexistent:${other}`)).toBe(join(other, "npm"));
    expect(findNpm(join(dir, "empty"), "/nonexistent")).toBeUndefined();
  });
});

describe("pin", () => {
  it("changes nothing for a refused version or a pins.lock without the lavish row", async () => {
    const s = await scratch();
    const before = await files(s);
    await expect(
      pin({ env: s.env, repo: s.repo, root: s.root, version: "latest" }),
    ).rejects.toThrow("'latest' is no x.y.z");
    expect(await files(s)).toEqual(before);
    await writeFile(join(s.repo, "packaging/pins.lock"), "npm other 1.0.0 x y\n");
    await expect(pin({ env: s.env, repo: s.repo, root: s.root, version: "0.2.0" })).rejects.toThrow(
      "no npm lavish-axi row",
    );
  });
});

describe("main", () => {
  it("answers 1 for a PinError", async () => {
    const s = await scratch();
    expect(await main(["latest"], s.env, s.repo)).toBe(1);
  });
});
