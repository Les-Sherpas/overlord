// `bun test scripts/mac-node.test.ts`: the Mac container node's host scripts (docker/server/mac-node/), on Linux. The
// helper wrapper's wire (docs/specs/2026-12-15-mac-node-compose.md §2) end to end, through its stdin and stdout as
// launchd's inetd mode hands it the connection, with fake `swiftc` and `codesign`; and `overlord-mac-node follow`'s
// side of the upgrade queue (packaging/linux/overlord-upgrade.sh's contract), `upgrade` stubbed by
// OVERLORD_MAC_NODE_UPGRADE.
import { afterEach, beforeEach, describe, expect, test as it } from "bun:test";
import { spawnSync } from "node:child_process";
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

const DIR = join(import.meta.dir, "../docker/server/mac-node");
const WRAPPER = join(DIR, "overlord-mac-helper");
const NODE = join(DIR, "overlord-mac-node");

let home = "";
let bin = "";

beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), "mac-node-test-"));
  bin = join(home, "bin");
  mkdirSync(bin);
  // The compiled "helper": its arguments and stdin as JSON on stdout, "helper-err" on stderr, exit FAKE_EXIT.
  script(
    "swiftc",
    `out=; while [ $# -gt 0 ]; do [ "$1" = -o ] && out=$2; shift; done
echo compiled >>"$HOME/compiles"
if [ -n "\${FAKE_SWIFTC_FAIL:-}" ]; then echo "error: no SDK" >&2; exit 1; fi
cat >"$out" <<'EOF'
#!/bin/bash
python3 -c 'import json, sys; print(json.dumps({"args": sys.argv[1:], "stdin": sys.stdin.read()}))' "$@"
echo helper-err >&2
exit "\${FAKE_EXIT:-0}"
EOF`,
  );
  script("codesign", `echo "$@" >>"$HOME/codesigns"`);
});

afterEach(() => {
  rmSync(home, { force: true, recursive: true });
});

function script(name: string, body: string): void {
  writeFileSync(join(bin, name), `#!/bin/bash\n${body}\n`);
  chmodSync(join(bin, name), 0o755);
}

function env(extra: Record<string, string> = {}): Record<string, string> {
  return { HOME: home, PATH: `${bin}:/usr/bin:/bin`, TMPDIR: home, ...extra };
}

const b64 = (s: string): string => Buffer.from(s).toString("base64");
const unb64 = (s: string): string => Buffer.from(s, "base64").toString();

/** One connection: the raw request bytes in, the three response lines out. */
function call(request: string, extra: Record<string, string> = {}) {
  const run = spawnSync("bash", [WRAPPER], { env: env(extra), input: request, timeout: 20_000 });
  expect(run.status).toBe(0);
  const lines = run.stdout.toString().split("\n");
  expect(lines.length).toBe(4);
  expect(lines[3]).toBe("");
  return { code: Number(lines[0]), stderr: unb64(lines[2] ?? ""), stdout: unb64(lines[1] ?? "") };
}

function request(args: readonly string[], stdin = ""): string {
  return `overlord-mac-helper/1\n${args.length}\n${args.map((a) => `${b64(a)}\n`).join("")}${stdin}`;
}

const compiles = (): number =>
  existsSync(join(home, "compiles"))
    ? readFileSync(join(home, "compiles"), "utf8").split("\n").length - 1
    : 0;

describe("overlord-mac-helper", () => {
  it("passes arguments, stdin, stdout, stderr and the exit code through", () => {
    const args = ["confirm", "--title", "two  spaces and\nnewline\n\n", "--timeout", "", "é ü"];
    const stdin = "the text\nto confirm\n\0binary";
    const r = call(request(args, stdin), { FAKE_EXIT: "3" });
    expect(r.code).toBe(3);
    expect(JSON.parse(r.stdout)).toEqual({ args, stdin });
    expect(r.stderr).toBe("helper-err\n");
  });

  it("compiles once per source, signed with the fixed identifier, then reuses the binary", () => {
    expect(call(request(["check"])).code).toBe(0);
    expect(call(request(["check"])).code).toBe(0);
    expect(compiles()).toBe(1);
    expect(readFileSync(join(home, "codesigns"), "utf8")).toContain(
      "--identifier io.spare-cycles.overlord.mac-helper",
    );
  });

  it("answers 4 with the compiler's words when the compile fails, and caches nothing", () => {
    const r = call(request(["check"]), { FAKE_SWIFTC_FAIL: "1" });
    expect(r.code).toBe(4);
    expect(r.stderr).toContain("error: no SDK");
    expect(call(request(["check"])).code).toBe(0);
    expect(compiles()).toBe(2);
  });

  it.each([
    ["an unknown subcommand", request(["rm", "-rf"]), "unknown subcommand"],
    ["a bad magic line", "overlord-mac-helper/2\n1\nY2hlY2s=\n", "not an overlord-mac-helper/1"],
    ["no arguments", "overlord-mac-helper/1\n0\n", "not 1 to 16"],
    ["17 arguments", request(["check", ...Array(16).fill("x")]), "not 1 to 16"],
    ["a non-numeric count", "overlord-mac-helper/1\n1x\nY2hlY2s=\n", "not 1 to 16"],
    ["an argument that is not base64", "overlord-mac-helper/1\n1\nch eck\n", "not base64"],
    ["a missing argument", "overlord-mac-helper/1\n2\nY2hlY2s=\n", "missing"],
  ])("refuses %s with 64, running nothing", (_, req, why) => {
    const r = call(req);
    expect(r.code).toBe(64);
    expect(r.stdout).toBe("");
    expect(r.stderr).toContain(why);
    expect(compiles()).toBe(0);
  });

  it("accepts 16 arguments", () => {
    const args = ["ask", ...Array.from({ length: 15 }, (_, i) => `a${i}`)];
    expect(JSON.parse(call(request(args)).stdout).args).toEqual(args);
  });
});

describe("overlord-mac-node follow", () => {
  const dir = (): string => join(home, ".local/state/overlord-mac-node/upgrade");

  function follow(code = "0") {
    script("fake-upgrade", `echo "$@" >"$HOME/upgraded"; echo upgrading; exit ${code}`);
    return spawnSync("bash", [NODE, "follow"], {
      env: env({ OVERLORD_MAC_NODE_UPGRADE: join(bin, "fake-upgrade") }),
      timeout: 20_000,
    });
  }

  function ask(version: string, ageMinutes = 0): void {
    mkdirSync(join(dir(), "queue"), { recursive: true });
    const req = join(dir(), "queue/request");
    writeFileSync(req, `${version}\n`);
    const t = Date.now() / 1000 - ageMinutes * 60;
    utimesSync(req, t, t);
  }

  const last = (): string[] => readFileSync(join(dir(), "last"), "utf8").trim().split(" ");
  const upgraded = (): string | null =>
    existsSync(join(home, "upgraded")) ? readFileSync(join(home, "upgraded"), "utf8").trim() : null;

  it("exits 0 and writes nothing without a request", () => {
    expect(follow().status).toBe(0);
    expect(existsSync(join(dir(), "last"))).toBe(false);
    expect(upgraded()).toBeNull();
  });

  it("takes the request, upgrades to v<it>, writes last and the log", () => {
    ask("1.2.3");
    expect(follow().status).toBe(0);
    expect(existsSync(join(dir(), "queue/request"))).toBe(false);
    expect(upgraded()).toBe("v1.2.3");
    expect(last().slice(1)).toEqual(["1.2.3", "0"]);
    expect(Math.abs(Number(last()[0]) - Date.now() / 1000)).toBeLessThan(60);
    expect(readFileSync(join(dir(), "upgrade.log"), "utf8")).toContain("upgrading");
  });

  it("records a failed upgrade's exit code", () => {
    ask("1.2.4");
    expect(follow("7").status).toBe(7);
    expect(last().slice(1)).toEqual(["1.2.4", "7"]);
  });

  it("refuses a request older than 10 minutes", () => {
    ask("1.2.3", 11);
    expect(follow().status).toBe(3);
    expect(upgraded()).toBeNull();
    expect(last().slice(1)).toEqual(["1.2.3", "3"]);
  });

  it("refuses what is not X.Y.Z, writing no last", () => {
    ask("1.2.3; rm -rf /");
    expect(follow().status).toBe(2);
    expect(upgraded()).toBeNull();
    expect(existsSync(join(dir(), "queue/request"))).toBe(false);
    expect(existsSync(join(dir(), "last"))).toBe(false);
    expect(readFileSync(join(dir(), "upgrade.log"), "utf8")).toContain("not a release version");
  });
});
