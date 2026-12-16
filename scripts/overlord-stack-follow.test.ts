// `bun test scripts/overlord-stack-follow.test.ts`: docker/server/overlord-stack's `follow`, the host job that runs the
// release overlordd queued (Upgrade now), with the upgrade itself replaced by OVERLORD_STACK_UPGRADE. `id` is stubbed to
// say root; the queue lives in a temporary directory.
import { afterEach, beforeEach, expect, test as it } from "bun:test";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const STACK = join(import.meta.dir, "../docker/server/overlord-stack");

let home = "";

beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), "overlord-stack-follow-test-"));
  mkdirSync(join(home, "bin"));
  mkdirSync(join(home, "upgrade/queue"), { recursive: true });
  writeFileSync(join(home, "bin/id"), "#!/bin/sh\necho 0\n");
  chmodSync(join(home, "bin/id"), 0o755);
});

afterEach(() => {
  rmSync(home, { force: true, recursive: true });
});

/** A request X in the queue, then `overlord-stack follow` with the upgrade replaced by `upgrade` (a script body). */
function follow(request: string | null, upgrade = "exit 0", ageMinutes = 0) {
  if (request !== null) {
    const file = join(home, "upgrade/queue/request");
    writeFileSync(file, request);
    const when = new Date(Date.now() - ageMinutes * 60_000);
    utimesSync(file, when, when);
  }
  writeFileSync(join(home, "bin/fake-upgrade"), `#!/bin/sh\necho "upgrade $*"\n${upgrade}\n`);
  chmodSync(join(home, "bin/fake-upgrade"), 0o755);
  const run = Bun.spawnSync(["bash", STACK, "follow"], {
    env: {
      OVERLORD_STACK_DIR: join(home, "stack"),
      OVERLORD_STACK_UPGRADE: join(home, "bin/fake-upgrade"),
      OVERLORD_STACK_UPGRADE_DIR: join(home, "upgrade"),
      PATH: `${join(home, "bin")}:/usr/bin:/bin`,
    },
  });
  return { code: run.exitCode };
}

/** `last` without its timestamp: "<request> <exit code>". */
function last(): string {
  return readFileSync(join(home, "upgrade/last"), "utf8").trim().split(" ").slice(1).join(" ");
}

function log(): string {
  return readFileSync(join(home, "upgrade/upgrade.log"), "utf8");
}

it("follow takes the request out of the queue, upgrades to its tag and records the exit code", () => {
  const run = follow("12.0.0\n");
  expect(run.code).toBe(0);
  expect(last()).toBe("12.0.0 0");
  expect(log()).toContain("upgrade v12.0.0\n");
  expect(existsSync(join(home, "upgrade/queue/request"))).toBe(false);
});

it("follow records a failed upgrade's exit code and exits with it", () => {
  const run = follow("12.0.0\n", "exit 7");
  expect(run.code).toBe(7);
  expect(last()).toBe("12.0.0 7");
});

it("follow refuses what is not a release version, a request that is not a file, and a stale request", () => {
  expect(follow("12.0.0; rm -rf /\n").code).toBe(2);
  expect(log()).toContain("not a release version");
  expect(log()).not.toContain("upgrade v");
  mkdirSync(join(home, "upgrade/queue/request/x"), { recursive: true });
  expect(follow(null).code).toBe(2);
  expect(log()).toContain("not a regular file");
  expect(existsSync(join(home, "upgrade/queue/request"))).toBe(false);
  expect(follow("12.0.0\n", "exit 0", 11).code).toBe(3);
  expect(last()).toBe("12.0.0 3");
  expect(log()).not.toContain("upgrade v");
});

it("follow with nothing queued does nothing", () => {
  expect(follow(null).code).toBe(0);
  expect(existsSync(join(home, "upgrade/last"))).toBe(false);
});
