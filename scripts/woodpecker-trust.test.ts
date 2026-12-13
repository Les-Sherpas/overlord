// `bun test scripts/`: the trust boundary of .woodpecker/ (woodpecker-trust.ts), on made-up pipelines and on the
// repository's own.
import { describe, expect, test as it } from "bun:test";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import { trustViolations } from "./woodpecker-trust.ts";

const CACHE = "overlord-ci-cache:/cache";
const SECRET = { SESAME_HANDLE: { from_secret: "sesame_client" } };

function check(pipelines: Record<string, unknown>): string[] {
  return trustViolations(new Map(Object.entries(pipelines)));
}

describe("trustViolations", () => {
  it("refuses a secret in a step a pull request runs, the workflow's or by default", () => {
    expect(
      check({
        "gate.yaml": {
          steps: [{ environment: SECRET, name: "test" }],
          when: [{ event: "pull_request" }, { branch: "main", event: "push" }],
        },
        "no-when.yaml": { steps: [{ name: "lint", settings: { token: { from_secret: "npm" } } }] },
      }),
    ).toEqual([
      expect.stringContaining('gate.yaml: step "test" can run on pull_request and holds a secret'),
      expect.stringContaining(
        'no-when.yaml: step "lint" can run on pull_request, pull_request_closed, pull_request_metadata and holds a secret',
      ),
    ]);
  });

  it("lets a pull request workflow hold a secret in a step its own when keeps off pull requests", () => {
    expect(
      check({
        "build.yaml": {
          steps: [
            { commands: ["make"], name: "build" },
            { environment: SECRET, name: "mint", when: [{ event: ["tag", "manual"] }] },
          ],
          when: [{ event: "tag" }, { event: "pull_request" }],
        },
      }),
    ).toEqual([]);
  });

  it("refuses a pull request step that reads a minted token", () => {
    expect(
      check({
        "gate.yaml": {
          steps: [{ commands: [". .woodpecker/scripts/ci-token.sh && gh pr view"], name: "look" }],
          when: { event: "pull_request" },
        },
      }),
    ).toEqual([
      expect.stringContaining(
        'step "look" can run on pull_request and holds a GitHub App token (ci-token.sh)',
      ),
    ]);
  });

  it("refuses any volume in a release workflow, by its events or by a secret it holds", () => {
    expect(
      check({
        "deploy.yaml": {
          steps: [
            { name: "build", volumes: [CACHE] },
            { environment: SECRET, name: "ship" },
          ],
          when: { branch: "main", event: "push" },
        },
        "release.yaml": { steps: [{ name: "build", volumes: [CACHE] }], when: { event: "tag" } },
      }),
    ).toEqual([
      `deploy.yaml: step "build" mounts ${CACHE} in a release workflow (step "ship" holds a secret): a pull request's own YAML can write any volume, so a release builds from nothing. Drop the mount.`,
      `release.yaml: step "build" mounts ${CACHE} in a release workflow (it runs on tag): a pull request's own YAML can write any volume, so a release builds from nothing. Drop the mount.`,
    ]);
  });

  it("lets a gate without secrets share a named cache, never a host path", () => {
    expect(
      check({
        "gate.yaml": {
          steps: [
            { name: "test", volumes: [CACHE] },
            { name: "docker", volumes: ["/var/run/docker.sock:/var/run/docker.sock"] },
          ],
          when: [{ event: "pull_request" }, { branch: "main", event: "push" }],
        },
      }),
    ).toEqual([
      expect.stringContaining(
        'step "docker" can run on pull_request and mounts /var/run/docker.sock:/var/run/docker.sock, which is no named volume',
      ),
    ]);
  });
});

describe("the repository's pipelines", () => {
  it("keep pull requests away from secrets and tokens, and releases away from every cache", async () => {
    const folder = join(import.meta.dir, "..", ".woodpecker");
    const files = (await readdir(folder)).filter((name) => name.endsWith(".yaml"));
    const pipelines = new Map<string, unknown>();
    for (const file of files) {
      pipelines.set(file, Bun.YAML.parse(await readFile(join(folder, file), "utf8")));
    }
    expect(pipelines.size).toBeGreaterThan(0);
    expect(trustViolations(pipelines)).toEqual([]);
  });
});
