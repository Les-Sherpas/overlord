// `bun test scripts/`: the release asset uploader's refusals, the requests it sends, and the rule the pipelines keep:
// it runs only as the copy checked against its sha256, isolated, from a temporary directory.
import { afterEach, describe, expect, test as it, spyOn } from "bun:test";
import { createHash } from "node:crypto";
import { mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";
import { type Fetch, main, parseUpload, UsageError } from "./gh-release-asset.ts";

const ROOT = join(import.meta.dir, "..");
let dir = "";

afterEach(async () => {
  if (dir !== "") {
    await rm(dir, { force: true, recursive: true });
  }
  dir = "";
});

function refusal(argv: readonly string[]): string {
  try {
    parseUpload(argv);
  } catch (error) {
    if (error instanceof UsageError) {
      return error.message;
    }
    throw error;
  }
  throw new Error(`parseUpload accepted ${argv.join(" ")}`);
}

const ARGS = ["--repo", "Les-Sherpas/overlord", "--tag", "v10.6.0"];

describe("parseUpload", () => {
  it("refuses a tag that is not vX.Y.Z, a relative file, a missing token file and an unknown flag", () => {
    expect(
      refusal(["--repo", "a/b", "--tag", "main", "--file", "/d", "--token-file", "t"]),
    ).toContain('--tag "main" is not vX.Y.Z');
    expect(refusal([...ARGS, "--file", "dist/x.deb", "--token-file", "t"])).toContain(
      '--file "dist/x.deb" is not an absolute path',
    );
    expect(refusal([...ARGS, "--file", "/d/x.deb"])).toContain("--token-file is missing");
    expect(refusal([...ARGS, "--clobber", "yes"])).toContain('unexpected "--clobber"');
    expect(refusal(["--repo", "a/b", "--repo", "c/d"])).toContain("--repo given twice");
  });
});

type Call = { url: string; method: string; auth: string; size: number };

function github(assets: object[], uploaded: object): { calls: Call[]; fetch: Fetch } {
  const calls: Call[] = [];
  const fetch: Fetch = (url, init) => {
    const body = init.body instanceof Uint8Array ? init.body.byteLength : 0;
    calls.push({
      auth: String(Reflect.get(init.headers ?? {}, "Authorization")),
      method: String(init.method),
      size: body,
      url,
    });
    if (init.method === "GET") {
      return Promise.resolve(Response.json({ assets, id: 31 }));
    }
    return Promise.resolve(Response.json(uploaded, { status: 201 }));
  };
  return { calls, fetch };
}

async function fixture(): Promise<string[]> {
  dir = await mkdtemp(join(tmpdir(), "gh-release-asset-"));
  await writeFile(join(dir, "overlord_10.6.0_amd64.deb"), "deb bytes");
  await writeFile(join(dir, "token"), "ghs_write\n");
  return [
    ...ARGS,
    "--file",
    join(dir, "overlord_10.6.0_amd64.deb"),
    "--token-file",
    join(dir, "token"),
  ];
}

describe("main", () => {
  it("uploads the file under its base name to the tag's release, then deletes the token file", async () => {
    const argv = await fixture();
    const { calls, fetch } = github([{ name: "SHA256SUMS" }], {
      browser_download_url: "https://github.com/x",
      name: "overlord_10.6.0_amd64.deb",
      size: 9,
    });
    const stdout = spyOn(process.stdout, "write").mockImplementation(() => true);
    try {
      expect(await main(argv, fetch)).toBe(0);
    } finally {
      stdout.mockRestore();
    }
    expect(calls).toEqual([
      {
        auth: "Bearer ghs_write",
        method: "GET",
        size: 0,
        url: "https://api.github.com/repos/Les-Sherpas/overlord/releases/tags/v10.6.0",
      },
      {
        auth: "Bearer ghs_write",
        method: "POST",
        size: 9,
        url: "https://uploads.github.com/repos/Les-Sherpas/overlord/releases/31/assets?name=overlord_10.6.0_amd64.deb",
      },
    ]);
    expect(await readdir(dir)).toEqual(["overlord_10.6.0_amd64.deb"]);
  });

  it("never replaces an asset the release already carries", async () => {
    const argv = await fixture();
    const { calls, fetch } = github([{ name: "overlord_10.6.0_amd64.deb" }], {});
    const stderr = spyOn(process.stderr, "write").mockImplementation(() => true);
    try {
      expect(await main(argv, fetch)).toBe(1);
      expect(String(stderr.mock.calls[0]?.[0])).toContain(
        "v10.6.0 already carries overlord_10.6.0_amd64.deb: an asset is never replaced",
      );
    } finally {
      stderr.mockRestore();
    }
    expect(calls.map(({ method }) => method)).toEqual(["GET"]);
  });

  it("fails when GitHub stores something other than the file", async () => {
    const argv = await fixture();
    const { fetch } = github([], {
      browser_download_url: "https://github.com/x",
      name: "overlord_10.6.0_amd64.deb",
      size: 4,
    });
    const stderr = spyOn(process.stderr, "write").mockImplementation(() => true);
    try {
      expect(await main(argv, fetch)).toBe(1);
      expect(String(stderr.mock.calls[0]?.[0])).toContain(
        "of 4 bytes, not overlord_10.6.0_amd64.deb of 9",
      );
    } finally {
      stderr.mockRestore();
    }
  });

  it("names GitHub's refusal, and exits 2 on a refused call without calling GitHub", async () => {
    const argv = await fixture();
    const notFound: Fetch = async () => Response.json({ message: "Not Found" }, { status: 404 });
    const stderr = spyOn(process.stderr, "write").mockImplementation(() => true);
    try {
      expect(await main(argv, notFound)).toBe(1);
      expect(String(stderr.mock.calls[0]?.[0])).toContain(
        "GET /repos/Les-Sherpas/overlord/releases/tags/v10.6.0 with 404: Not Found",
      );
      const { calls, fetch } = github([], {});
      expect(await main(["--repo", "a/b"], fetch)).toBe(2);
      expect(calls).toEqual([]);
    } finally {
      stderr.mockRestore();
    }
  });
});

type Step = { name?: string; run?: string };

describe("the workflows", () => {
  it("run this script only as the copy checked against its sha256, isolated, from a temporary directory", async () => {
    const sha256 = createHash("sha256")
      .update(await readFile(join(ROOT, "scripts/gh-release-asset.ts")))
      .digest("hex");
    const folder = join(ROOT, ".github/workflows");
    const uploads: string[] = [];
    for (const file of (await readdir(folder)).filter((name) => name.endsWith(".yml"))) {
      const workflow = Bun.YAML.parse(await readFile(join(folder, file), "utf8")) as {
        jobs?: Record<string, { steps?: Step[] }>;
      };
      for (const [job, def] of Object.entries(workflow.jobs ?? {})) {
        for (const [index, step] of (def.steps ?? []).entries()) {
          const run = step.run ?? "";
          if (!run.includes("gh-release-asset.ts")) {
            continue;
          }
          const where = `${file}: job "${job}", step "${step.name ?? index}"`;
          uploads.push(where);
          expect({
            checked: run.includes(`echo "${sha256}  $t/gh-release-asset.ts"`),
            isolated: run.includes("env -i ") && run.includes('cd "$t"'),
            where,
          }).toEqual({ checked: true, isolated: true, where });
        }
      }
    }
    expect(uploads.length).toBeGreaterThan(0);
  });
});
