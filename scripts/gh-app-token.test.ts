// `bun test scripts/`: the GitHub App token minter's refusals, the request it sends, and the rule every pipeline keeps:
// the App's key only in a mint step that runs the checked copy of this script.
import { afterEach, describe, expect, test as it, spyOn } from "bun:test";
import { createHash, createVerify, generateKeyPairSync } from "node:crypto";
import { mkdtemp, readdir, readFile, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";
import { appJwt, type Fetch, main, parseRequest, UsageError } from "./gh-app-token.ts";

const ROOT = join(import.meta.dir, "..");
const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const PEM = privateKey.export({ format: "pem", type: "pkcs8" }).toString();
const NOW = 1_800_000_000;
let dir = "";

afterEach(async () => {
  if (dir !== "") {
    await rm(dir, { force: true, recursive: true });
  }
  dir = "";
});

function refusal(argv: readonly string[], event?: string): string {
  try {
    parseRequest(argv, event);
  } catch (error) {
    if (error instanceof UsageError) {
      return error.message;
    }
    throw error;
  }
  throw new Error(`parseRequest accepted ${argv.join(" ")}`);
}

describe("parseRequest", () => {
  it("reads repositories under one owner, permissions and the out file", () => {
    expect(
      parseRequest(
        [
          "--repo",
          "Les-Sherpas/overlord",
          "--permission",
          "contents=read",
          "--repo",
          "Les-Sherpas/homebrew-tap",
        ].concat(["--permission", "issues=write", "--out", "/w/.ci-tokens/x"]),
        "tag",
      ),
    ).toEqual({
      out: "/w/.ci-tokens/x",
      owner: "Les-Sherpas",
      permissions: { contents: "read", issues: "write" },
      repositories: ["overlord", "homebrew-tap"],
    });
  });

  it("refuses to mint without a repository or a permission, which GitHub would read as all of them", () => {
    expect(refusal(["--permission", "contents=read", "--out", "f"])).toContain(
      "name at least one --repo",
    );
    expect(refusal(["--repo", "a/b", "--out", "f"])).toContain("name at least one --permission");
    expect(refusal(["--repo", "a/b", "--permission", "contents=read"])).toContain("--out");
  });

  it("refuses admin, malformed and repeated values", () => {
    expect(
      refusal(["--repo", "a/b", "--permission", "administration=admin", "--out", "f"]),
    ).toContain("is not <name>=<read|write>");
    expect(
      refusal(["--repo", "overlord", "--permission", "contents=read", "--out", "f"]),
    ).toContain("is not <owner/name>");
    expect(
      refusal(["--repo", "a/b", "--repo", "a/b", "--permission", "contents=read", "--out", "f"]),
    ).toContain("named twice");
    expect(
      refusal([
        "--repo",
        "a/b",
        "--permission",
        "contents=read",
        "--permission",
        "contents=write",
        "--out",
        "f",
      ]),
    ).toContain("--permission contents is named twice");
  });

  it("refuses two owners, an unknown flag and a flag without its value", () => {
    expect(
      refusal(["--repo", "a/b", "--repo", "c/d", "--permission", "contents=read", "--out", "f"]),
    ).toContain("c/d is not under a");
    expect(refusal(["--repos", "a/b"])).toContain("unknown argument --repos");
    expect(refusal(["--repo", "--permission", "contents=read"])).toContain("--repo needs a value");
    expect(refusal(["--repo", "a/b", "--out"])).toContain("--out needs a value");
  });

  it("gives a pull request pipeline read-only tokens", () => {
    const write = ["--repo", "a/b", "--permission", "contents=write", "--out", "f"];
    expect(refusal(write, "pull_request")).toContain("contents=write is refused");
    expect(refusal(write, "pull_request_metadata")).toContain("read-only");
    expect(
      parseRequest(["--repo", "a/b", "--permission", "contents=read", "--out", "f"], "pull_request")
        .permissions,
    ).toEqual({ contents: "read" });
    expect(parseRequest(write, "push").permissions).toEqual({ contents: "write" });
  });
});

describe("appJwt", () => {
  it("is an RS256 JWT the App's public key verifies, issued by the App, valid under ten minutes", () => {
    const [header = "", claims = "", signature = ""] = appJwt("4242", PEM, NOW).split(".");
    expect(JSON.parse(Buffer.from(header, "base64url").toString())).toEqual({
      alg: "RS256",
      typ: "JWT",
    });
    expect(JSON.parse(Buffer.from(claims, "base64url").toString())).toEqual({
      exp: NOW + 540,
      iat: NOW - 60,
      iss: "4242",
    });
    const verify = createVerify("RSA-SHA256").update(`${header}.${claims}`);
    expect(verify.verify(publicKey, signature, "base64url")).toBe(true);
  });
});

type Call = { url: string; method: string; body: unknown };

function github(granted: object): { calls: Call[]; fetch: Fetch } {
  const calls: Call[] = [];
  const fetch: Fetch = (url, init) => {
    calls.push({
      body: init.body ? JSON.parse(String(init.body)) : null,
      method: String(init.method),
      url,
    });
    if (url.endsWith("/installation")) {
      return Promise.resolve(Response.json({ account: { id: 9 }, id: 77 }));
    }
    return Promise.resolve(
      Response.json(
        { expires_at: "2027-01-15T09:00:00Z", token: "ghs_minted", ...granted },
        { status: 201 },
      ),
    );
  };
  return { calls, fetch };
}

const ENV = { CI_PIPELINE_EVENT: "tag", GH_APP_ID: "4242", GH_APP_PEM: PEM };

describe("main", () => {
  it("asks GitHub for exactly the repositories and permissions named, and writes the token 0600", async () => {
    dir = await mkdtemp(join(tmpdir(), "gh-app-token-"));
    const out = join(dir, ".ci-tokens/write-token");
    const { calls, fetch } = github({
      permissions: { contents: "write", metadata: "read" },
      repositories: [{ name: "homebrew-tap" }],
    });
    const code = await main(
      ["--repo", "Les-Sherpas/homebrew-tap", "--permission", "contents=write", "--out", out],
      ENV,
      fetch,
      NOW,
    );
    expect(code).toBe(0);
    expect(calls.map(({ method, url }) => `${method} ${url}`)).toEqual([
      "GET https://api.github.com/repos/Les-Sherpas/homebrew-tap/installation",
      "POST https://api.github.com/app/installations/77/access_tokens",
    ]);
    expect(calls[1]?.body).toEqual({
      permissions: { contents: "write" },
      repositories: ["homebrew-tap"],
    });
    expect(await readFile(out, "utf8")).toBe("ghs_minted\n");
    expect((await stat(out)).mode & 0o777).toBe(0o600);
  });

  it("writes nothing when GitHub grants more than was asked", async () => {
    dir = await mkdtemp(join(tmpdir(), "gh-app-token-"));
    const out = join(dir, "token");
    const { fetch } = github({
      permissions: { contents: "write", metadata: "read" },
      repositories: [{ name: "overlord" }],
    });
    const argv = ["--repo", "Les-Sherpas/overlord", "--permission", "contents=read", "--out", out];
    expect(await main(argv, ENV, fetch, NOW)).toBe(1);
    expect(await readdir(dir)).toEqual([]);
  });

  it("refuses an existing out file rather than write through it", async () => {
    dir = await mkdtemp(join(tmpdir(), "gh-app-token-"));
    const { fetch } = github({
      permissions: { contents: "read", metadata: "read" },
      repositories: [{ name: "o" }],
    });
    const argv = ["--repo", "a/o", "--permission", "contents=read", "--out", join(dir, "t")];
    expect(await main(argv, ENV, fetch, NOW)).toBe(0);
    await expect(main(argv, ENV, fetch, NOW)).rejects.toThrow("EEXIST");
  });

  it("exits 2 without calling GitHub when a permission is missing, 1 when the key is", async () => {
    const { calls, fetch } = github({});
    expect(await main(["--repo", "a/b", "--out", "f"], ENV, fetch, NOW)).toBe(2);
    expect(
      await main(
        ["--repo", "a/b", "--permission", "contents=read", "--out", "f"],
        { GH_APP_ID: "1" },
        fetch,
        NOW,
      ),
    ).toBe(1);
    expect(calls).toEqual([]);
  });

  it("names GitHub's refusal", async () => {
    const fetch: Fetch = async () => Response.json({ message: "Not Found" }, { status: 404 });
    const stderr = spyOn(process.stderr, "write").mockImplementation(() => true);
    const argv = ["--repo", "a/b", "--permission", "contents=read", "--out", "f"];
    try {
      expect(await main(argv, ENV, fetch, NOW)).toBe(1);
      expect(String(stderr.mock.calls[0]?.[0])).toContain(
        "GET /repos/a/b/installation with 404: Not Found",
      );
    } finally {
      stderr.mockRestore();
    }
  });
});

type Step = { name?: string; run?: string; env?: Record<string, unknown> };

describe("the workflows", () => {
  it("hold the App's key only in mint steps that run the copy of this script checked against its sha256", async () => {
    const script = await readFile(join(ROOT, "scripts/gh-app-token.ts"));
    const sha256 = createHash("sha256").update(script).digest("hex");
    const folder = join(ROOT, ".github/workflows");
    const files = (await readdir(folder)).filter((name) => name.endsWith(".yml"));
    const mints: string[] = [];
    for (const file of files) {
      const workflow = Bun.YAML.parse(await readFile(join(folder, file), "utf8")) as {
        jobs?: Record<string, { steps?: Step[] }>;
      };
      for (const [job, def] of Object.entries(workflow.jobs ?? {})) {
        for (const [index, step] of (def.steps ?? []).entries()) {
          const where = `${file}: job "${job}", step "${step.name ?? index}"`;
          const run = step.run ?? "";
          const holdsKey = JSON.stringify(step.env ?? {}).includes("gh_app_");
          const runsMinter = run.includes("gh-app-token.ts");
          expect({ where, holdsKey }).toEqual({ holdsKey: runsMinter, where });
          if (!holdsKey) {
            continue;
          }
          mints.push(where);
          expect({
            where,
            checks: run.includes(`echo "${sha256}  $t/gh-app-token.ts"`),
          }).toEqual({
            checks: true,
            where,
          });
          expect({
            where,
            isolated: run.includes("env -i ") && run.includes('cd "$t"'),
          }).toEqual({
            isolated: true,
            where,
          });
        }
      }
    }
    expect(mints.length).toBeGreaterThan(0);
  });
});
