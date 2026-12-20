// `bun test scripts/mac-node.test.ts`: the Mac container node's host scripts (docker/server/mac-node/), on Linux. The
// helper wrapper's wire (docs/specs/2026-12-15-mac-node-compose.md §2) end to end, through its stdin and stdout as
// launchd's inetd mode hands it the connection, with fake `swiftc` and `codesign`; and `overlord-mac-node follow`'s
// side of the upgrade queue (packaging/linux/overlord-upgrade.sh's contract), `upgrade` stubbed by
// OVERLORD_MAC_NODE_UPGRADE; and `overlord-mac-node up`'s route to the hub, with fake `docker` and `dscacheutil`.
import { afterEach, beforeEach, describe, expect, test as it } from "bun:test";
import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";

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

/** The Mac's helper token, as `overlord-mac-node install` writes it. */
const TOKEN = "ab".repeat(32);
function writeToken(): void {
  const conf = join(home, ".config/overlord-mac-node");
  mkdirSync(conf, { recursive: true });
  writeFileSync(join(conf, "helper.token"), `${TOKEN}\n`);
}

/** The vault's token (vault.token, mounted into the vault node alone), distinct from the node's. */
const VAULT_TOKEN = "cd".repeat(32);
function writeVaultToken(): void {
  const conf = join(home, ".config/overlord-mac-node");
  mkdirSync(conf, { recursive: true });
  writeFileSync(join(conf, "vault.token"), `${VAULT_TOKEN}\n`);
}

const b64 = (s: string): string => Buffer.from(s).toString("base64");
const unb64 = (s: string): string => Buffer.from(s, "base64").toString();

/** One connection: the raw request bytes in, the three response lines out. */
function call(request: string, extra: Record<string, string> = {}) {
  if (
    !(
      existsSync(join(home, ".config/overlord-mac-node/helper.token")) ||
      existsSync(join(home, ".config/overlord-mac-node/vault.token"))
    )
  )
    writeToken();
  const run = spawnSync("bash", [WRAPPER], { env: env(extra), input: request, timeout: 20_000 });
  expect(run.status).toBe(0);
  const lines = run.stdout.toString().split("\n");
  expect(lines.length).toBe(4);
  expect(lines[3]).toBe("");
  return { code: Number(lines[0]), stderr: unb64(lines[2] ?? ""), stdout: unb64(lines[1] ?? "") };
}

function request(args: readonly string[], stdin = "", token = TOKEN): string {
  return `overlord-mac-helper/2\n${token}\n${args.length}\n${args.map((a) => `${b64(a)}\n`).join("")}${stdin}`;
}

const compiles = (): number =>
  existsSync(join(home, "compiles"))
    ? readFileSync(join(home, "compiles"), "utf8").split("\n").length - 1
    : 0;

describe("compose.yml", () => {
  it("hides the home's Mac-side controls from every service that mounts the home", () => {
    type Mount = string | { type?: string; source?: string; target?: string };
    const compose = Bun.YAML.parse(readFileSync(join(DIR, "compose.yml"), "utf8")) as {
      services: Record<string, { volumes?: Mount[] }>;
    };
    const home = "${OVERLORD_NODE_HOST_HOME}";
    const hidden = [
      ".config/overlord-mac-node",
      ".local/share/overlord-mac-node",
      ".local/state/overlord-mac-node",
      "Library/LaunchAgents",
      "Library/Caches/overlord-mac-helper",
      "Library/Logs/overlord-mac-helper",
      ".local/bin",
      ".orbstack",
    ];
    // The home itself, as a long-syntax bind or a short `<home>:<target>[:<mode>]` string.
    const homeSource = /^\$\{OVERLORD_NODE_HOST_HOME(:\?[^}]*)?\}\/?$/u;
    const mountsHome = (m: Mount): boolean =>
      typeof m === "string"
        ? homeSource.test(m.split(/:(?![?])/u)[0] ?? "")
        : m.type === "bind" && homeSource.test(m.source ?? "");
    const homeServices = Object.entries(compose.services).filter(([, s]) =>
      (s.volumes ?? []).some(mountsHome),
    );
    expect(homeServices.map(([name]) => name).sort()).toEqual(["node", "relay-forward"]);
    for (const [name, service] of homeServices) {
      const masked = (service.volumes ?? [])
        .filter((m): m is Exclude<Mount, string> => typeof m === "object" && m.type === "tmpfs")
        .map((m) => m.target);
      expect({ name, masked }).toEqual({ name, masked: hidden.map((p) => `${home}/${p}`) });
    }
  });

  it("gives the node only the upgrade queue to write, never the follow job's own files", () => {
    type Bind = { type?: string; source?: string; target?: string; read_only?: boolean };
    const compose = Bun.YAML.parse(readFileSync(join(DIR, "compose.yml"), "utf8")) as {
      services: Record<string, { volumes?: (string | Bind)[] }>;
    };
    const upgrade = (compose.services["node"]?.volumes ?? []).filter(
      (m): m is Bind =>
        typeof m === "object" && (m.source ?? "").includes("OVERLORD_MAC_UPGRADE_DIR"),
    );
    expect(upgrade.map((m) => [m.target, m.read_only === true])).toEqual([
      ["/var/lib/overlord-node-upgrade", true],
      ["/var/lib/overlord-node-upgrade/queue", false],
    ]);
  });

  it("no service sets extra_hosts while sharing another service's network namespace (Docker refuses the pair)", () => {
    const compose = Bun.YAML.parse(readFileSync(join(DIR, "compose.yml"), "utf8")) as {
      services: Record<string, { network_mode?: string; extra_hosts?: unknown }>;
    };
    const offenders = Object.entries(compose.services)
      .filter(([, s]) => s.network_mode?.startsWith("service:") && s.extra_hosts !== undefined)
      .map(([name]) => name);
    expect(offenders).toEqual([]);
  });
});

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
    [
      "a version 1 request (no token)",
      "overlord-mac-helper/1\n1\nY2hlY2s=\n",
      "not an overlord-mac-helper/2",
    ],
    ["no token", "overlord-mac-helper/2\n", "no token"],
    ["a wrong token", request(["check"], "", "f".repeat(64)), "token is not this Mac's"],
    ["an empty token", request(["check"], "", ""), "token is not this Mac's"],
    ["the token's prefix", request(["check"], "", TOKEN.slice(0, 63)), "token is not this Mac's"],
    ["no arguments", `overlord-mac-helper/2\n${TOKEN}\n0\n`, "not 1 to 16"],
    ["17 arguments", request(["check", ...Array(16).fill("x")]), "not 1 to 16"],
    ["a non-numeric count", `overlord-mac-helper/2\n${TOKEN}\n1x\nY2hlY2s=\n`, "not 1 to 16"],
    [
      "an argument that is not base64",
      `overlord-mac-helper/2\n${TOKEN}\n1\nch eck\n`,
      "not base64",
    ],
    ["a missing argument", `overlord-mac-helper/2\n${TOKEN}\n2\nY2hlY2s=\n`, "missing"],
  ])("refuses %s with 64, running nothing", (_, req, why) => {
    const r = call(req);
    expect(r.code).toBe(64);
    expect(r.stdout).toBe("");
    expect(r.stderr).toContain(why);
    expect(compiles()).toBe(0);
  });

  it("refuses every request while the Mac has no token, running nothing", () => {
    const conf = join(home, ".config/overlord-mac-node");
    mkdirSync(conf, { recursive: true });
    writeFileSync(join(conf, "helper.token"), "\n");
    const r = call(request(["check"], "", ""));
    expect(r.code).toBe(64);
    expect(r.stderr).toContain("no token");
    expect(compiles()).toBe(0);
  });

  it("gives up on a client that connects and sends nothing, within seconds", () => {
    writeToken();
    const started = Date.now();
    const run = spawnSync("bash", [WRAPPER], {
      env: env(),
      input: "overlord-mac-helper/2\nwrong",
      timeout: 30_000,
    });
    // No newline after the token and no EOF from a real socket: here stdin ends, and the refusal still comes.
    expect(run.status).toBe(0);
    expect(Date.now() - started).toBeLessThan(15_000);
    expect(compiles()).toBe(0);
  });

  it("accepts 16 arguments", () => {
    const args = ["ask", ...Array.from({ length: 15 }, (_, i) => `a${i}`)];
    expect(JSON.parse(call(request(args)).stdout).args).toEqual(args);
  });
});

// The token table (vault design §4): which subcommands each token may call.
describe("overlord-mac-helper tokens", () => {
  beforeEach(() => {
    writeToken();
    writeVaultToken();
  });

  it.each(["capabilities", "keygen", "seal", "unlock", "forget"])(
    "refuses %s to the node token, running nothing",
    (subcommand) => {
      const r = call(request([subcommand, "1password"]));
      expect(r.code).toBe(64);
      expect(r.stdout).toBe("");
      expect(r.stderr).toContain(`the node token may not call ${subcommand}`);
      expect(compiles()).toBe(0);
    },
  );

  it.each(["check", "approve", "store", "confirm"])(
    "refuses %s to the vault token, running nothing",
    (subcommand) => {
      const r = call(request([subcommand], "", VAULT_TOKEN));
      expect(r.code).toBe(64);
      expect(r.stderr).toContain(`the vault token may not call ${subcommand}`);
      expect(compiles()).toBe(0);
    },
  );

  it.each(["ask", "confirm", "check", "approve", "store"])(
    "lets the node token call %s",
    (subcommand) => {
      expect(call(request([subcommand, "--x", "y"])).code).toBe(0);
    },
  );

  it("lets the vault token call ask, passed to the compiled helper unchanged", () => {
    const args = ["ask", "--title", "t", "--kind", "code", "--timeout", "5"];
    const r = call(request(args, "", VAULT_TOKEN));
    expect(r.code).toBe(0);
    expect(JSON.parse(r.stdout).args).toEqual(args);
  });

  it("runs the vault's subcommands through overlord-mac-vault for the vault token", () => {
    const caps = call(request(["capabilities"], "", VAULT_TOKEN));
    expect(caps.code).toBe(0);
    expect(Object.keys(JSON.parse(caps.stdout).providers)).toEqual(["1password", "bitwarden"]);
    const bad = call(request(["unlock", "lastpass"], "", VAULT_TOKEN));
    expect(bad.code).toBe(64);
    expect(bad.stderr).toContain("the provider is 1password or bitwarden");
  });

  it.each(["ask confirm", "capabilities keygen", " unlock", ""])(
    "refuses the subcommand name '%s' that only matches a row as a substring",
    (name) => {
      for (const token of [TOKEN, VAULT_TOKEN]) {
        const r = call(request([name], "", token));
        expect(r.code).toBe(64);
      }
      expect(compiles()).toBe(0);
    },
  );

  it("refuses a token that is neither, and an unknown subcommand under either", () => {
    expect(call(request(["capabilities"], "", "e".repeat(64))).stderr).toContain(
      "token is not this Mac's",
    );
    expect(call(request(["rm"], "", VAULT_TOKEN)).stderr).toContain("unknown subcommand");
    expect(call(request(["rm"])).stderr).toContain("unknown subcommand");
  });

  it("serves the vault token alone when the node token is not written, and the node token alone likewise", () => {
    rmSync(join(home, ".config/overlord-mac-node/helper.token"));
    expect(call(request(["capabilities"], "", VAULT_TOKEN)).code).toBe(0);
    expect(call(request(["check"])).stderr).toContain("token is not this Mac's");
    writeToken();
    rmSync(join(home, ".config/overlord-mac-node/vault.token"));
    expect(call(request(["check"])).code).toBe(0);
    expect(call(request(["capabilities"], "", VAULT_TOKEN)).stderr).toContain(
      "token is not this Mac's",
    );
  });

  it("refuses every request while both token files hold the same token", () => {
    writeFileSync(join(home, ".config/overlord-mac-node/vault.token"), `${TOKEN}\n`);
    for (const subcommand of ["unlock", "check"]) {
      const r = call(request([subcommand, "1password"]));
      expect(r.code).toBe(64);
      expect(r.stderr).toContain("holds the same token");
    }
    expect(compiles()).toBe(0);
  });
});

describe("overlord-mac-node up", () => {
  const share = (): string => join(home, ".local/share/overlord-mac-node");
  const nodeEnv = (): string => readFileSync(join(share(), "node.env"), "utf8");
  const composeUps = (): string[] =>
    existsSync(join(home, "docker.log"))
      ? readFileSync(join(home, "docker.log"), "utf8")
          .split("\n")
          .filter((l) => l.startsWith("compose ") && l.includes(" up "))
      : [];

  /** A unix socket file at path, as the helper's agent and Secretive leave them. */
  function socket(path: string): void {
    mkdirSync(join(path, ".."), { recursive: true });
    // Bound by a relative name: a unix socket path is limited to about 104 bytes, which a temp dir's can pass.
    const made = spawnSync(
      "python3",
      ["-c", "import socket, sys; socket.socket(socket.AF_UNIX).bind(sys.argv[1])", basename(path)],
      {
        cwd: dirname(path),
      },
    );
    expect(made.status).toBe(0);
  }

  /** A joined node: config, images.env and the node.env `join` wrote (no HUB_ADDR, as an earlier script's). */
  function joined(config: string): void {
    // In $HOME/.orbstack/bin, the first directory the script puts on its PATH, ahead of any docker on the host.
    const orb = join(home, ".orbstack/bin");
    mkdirSync(orb, { recursive: true });
    // The vault node's volume holds an identity unless $HOME/vault-unjoined exists; `op account list` names the
    // accounts in $HOME/op-accounts.
    writeFileSync(
      join(orb, "docker"),
      `#!/bin/bash
echo "$@" >>"$HOME/docker.log"
case " $* " in
  *" --entrypoint test "*) [ ! -e "$HOME/vault-unjoined" ] ;;
  *" --entrypoint bw "*" login "*) case " $* " in *" --code "*) echo "$@" >"$HOME/bw-code-login" ;; *) [ ! -e "$HOME/bw-says" ] || { cat "$HOME/bw-says" >&2; exit 1; } ;; esac ;;
  *" --entrypoint op "*" account add "*) cat >"$HOME/op-stdin"; echo "$OP_SECRET_KEY" >"$HOME/op-key" ;;
  *" --entrypoint op "*" account list "*) cat "$HOME/op-accounts" 2>/dev/null || echo "[]" ;;
esac
`,
    );
    chmodSync(join(orb, "docker"), 0o755);
    const conf = join(home, ".config/overlord-mac-node");
    mkdirSync(conf, { recursive: true });
    const secretive = join(home, "secretive.sock");
    writeFileSync(
      join(conf, "config"),
      `OVERLORD_NODE_CENTRAL=https://c.example\nOVERLORD_NODE_SECRETIVE_SOCKET=${secretive}\n${config}`,
    );
    mkdirSync(share(), { recursive: true });
    writeFileSync(
      join(share(), "images.env"),
      "OVERLORD_SERVER_IMAGE=r/overlord-server@sha256:00\n",
    );
    writeFileSync(join(share(), "node.env"), "HUB_HOST=hub.tail.example\nHUB_PORT=8080\n");
    // This release's compose.yml, which `pull` installs (the route tests run against the real file).
    const compose = readFileSync(join(DIR, "compose.yml"), "utf8");
    // The vault node's service arrives with its own change; until the base has it, the script only needs the name.
    writeFileSync(
      join(share(), "compose.yml"),
      /^ {2}vault:/mu.test(compose) ? compose : `${compose}\n  vault: {}\n`,
    );
    socket(secretive);
    // The helper's agent: loaded, its port open (fake launchctl, nc).
    script("launchctl", `echo "$@" >>"$HOME/launchctl.log"`);
    script("nc", `[ "$*" = "-z 127.0.0.1 47821" ]`);
    writeFileSync(
      join(share(), "io.spare-cycles.overlord.mac-helper.plist.in"),
      readFileSync(join(DIR, "io.spare-cycles.overlord.mac-helper.plist.in")),
    );
  }

  const up = () => spawnSync("bash", [NODE, "up"], { env: env(), timeout: 20_000 });

  it("keeps the hub on hub-forward by default, its address 127.0.0.1", () => {
    joined("");
    const run = up();
    expect(run.stderr.toString()).toBe("");
    expect(run.status).toBe(0);
    expect(nodeEnv()).toContain("HUB_HOST=hub.tail.example\nHUB_PORT=8080\nHUB_ADDR=127.0.0.1\n");
    expect(composeUps()).toHaveLength(1);
    expect(composeUps()[0]).toEndWith("up -d --remove-orphans");
  });

  it("writes the helper's token once, loads the helper's agent on its port, and hands both to compose", () => {
    joined("");
    expect(up().status).toBe(0);
    const tokenPath = join(home, ".config/overlord-mac-node/helper.token");
    const token = readFileSync(tokenPath, "utf8");
    expect(token).toMatch(/^[0-9a-f]{64}$/u);
    expect(statSync(join(home, ".config/overlord-mac-node")).mode & 0o777).toBe(0o700);
    expect(nodeEnv()).toContain(
      `OVERLORD_MAC_HELPER_PORT=47821\nOVERLORD_MAC_HELPER_TOKEN_FILE=${tokenPath}\n`,
    );
    const plist = readFileSync(
      join(home, "Library/LaunchAgents/io.spare-cycles.overlord.mac-helper.plist"),
      "utf8",
    );
    expect(plist).toContain("<string>127.0.0.1</string>");
    expect(plist).toContain("<string>47821</string>");
    expect(plist).toContain(`<string>${tokenPath}</string>`);
    expect(readFileSync(join(home, "launchctl.log"), "utf8")).toContain("bootstrap");
    // A second `up` keeps the token: the node's container mounts that file.
    expect(up().status).toBe(0);
    expect(readFileSync(tokenPath, "utf8")).toBe(token);
  });

  it("stops before compose when nothing listens on the helper's port", () => {
    joined("");
    script("nc", "exit 1");
    const run = up();
    expect(run.status).toBe(1);
    expect(run.stderr.toString()).toContain("127.0.0.1:47821");
    expect(composeUps()).toHaveLength(0);
  });

  it("direct: the hub at the address the Mac resolves, hub-forward scaled to 0", () => {
    joined("OVERLORD_NODE_HUB_ROUTE=direct\n");
    script(
      "dscacheutil",
      `[ "$*" = "-q host -a name hub.tail.example" ] || exit 1
printf 'name: hub.tail.example\\nipv6_address: fd7a::7\\nip_address: 100.64.0.7\\n'`,
    );
    const run = up();
    expect(run.stderr.toString()).toBe("");
    expect(run.status).toBe(0);
    expect(nodeEnv()).toContain("HUB_ADDR=100.64.0.7\n");
    expect(composeUps()).toHaveLength(1);
    expect(composeUps()[0]).toEndWith("up -d --remove-orphans --scale hub-forward=0");
  });

  it("direct: stops before compose when the Mac cannot resolve the hub", () => {
    joined("OVERLORD_NODE_HUB_ROUTE=direct\n");
    script("dscacheutil", "exit 0");
    const run = up();
    expect(run.status).toBe(1);
    expect(run.stderr.toString()).toContain("hub.tail.example does not resolve on this Mac");
    expect(composeUps()).toHaveLength(0);
    // The hub of the enrollment survives, for the `up` that follows once the Mac resolves it.
    expect(nodeEnv()).toContain("HUB_HOST=hub.tail.example\nHUB_PORT=8080\nHUB_ADDR=\n");
  });

  it("direct: stops before compose when the installed compose.yml predates the route", () => {
    joined("OVERLORD_NODE_HUB_ROUTE=direct\n");
    writeFileSync(join(share(), "compose.yml"), "services: {}\n");
    script("dscacheutil", "echo 'ip_address: 100.64.0.7'");
    const run = up();
    expect(run.status).toBe(1);
    expect(run.stderr.toString()).toContain("predates OVERLORD_NODE_HUB_ROUTE=direct");
    expect(composeUps()).toHaveLength(0);
  });

  it("writes the vault's token once, apart from the node's, and the vault directory 0700", () => {
    joined("");
    expect(up().status).toBe(0);
    const conf = join(home, ".config/overlord-mac-node");
    const vaultToken = readFileSync(join(conf, "vault.token"), "utf8");
    expect(vaultToken).toMatch(/^[0-9a-f]{64}$/u);
    expect(vaultToken).not.toBe(readFileSync(join(conf, "helper.token"), "utf8"));
    expect(statSync(join(conf, "vault")).mode & 0o777).toBe(0o700);
    expect(nodeEnv()).toContain(
      `OVERLORD_MAC_HELPER_VAULT_TOKEN_FILE=${join(conf, "vault.token")}\n`,
    );
    expect(up().status).toBe(0);
    expect(readFileSync(join(conf, "vault.token"), "utf8")).toBe(vaultToken);
  });

  it("starts a release without a vault service as before, with no vault volume", () => {
    joined("");
    writeFileSync(join(share(), "compose.yml"), "services: {}\n");
    expect(up().status).toBe(0);
    expect(composeUps()[0]).toEndWith("up -d --remove-orphans");
    expect(readFileSync(join(home, "docker.log"), "utf8")).not.toContain("overlord-vault-home");
  });

  it("makes every path compose.yml masks over the home before compose starts", () => {
    joined("");
    expect(up().status).toBe(0);
    const compose = Bun.YAML.parse(readFileSync(join(DIR, "compose.yml"), "utf8")) as {
      services: Record<string, { volumes?: (string | { type?: string; target?: string })[] }>;
    };
    const targets = new Set(
      Object.values(compose.services).flatMap((s) =>
        (s.volumes ?? []).flatMap((m) =>
          typeof m === "object" && m.type === "tmpfs" ? [m.target ?? ""] : [],
        ),
      ),
    );
    expect(targets.size).toBeGreaterThan(0);
    for (const target of targets) {
      const path = target.replace("${OVERLORD_NODE_HOST_HOME}", home);
      expect({ path, made: existsSync(path) && statSync(path).isDirectory() }).toEqual({
        path,
        made: true,
      });
    }
  });

  it("keeps the vault node at 0 until its volume holds an identity", () => {
    joined("");
    writeFileSync(join(home, "vault-unjoined"), "");
    expect(up().status).toBe(0);
    expect(composeUps()[0]).toEndWith("up -d --remove-orphans --scale vault=0");
    rmSync(join(home, "vault-unjoined"));
    expect(up().status).toBe(0);
    expect(composeUps()[1]).toEndWith("up -d --remove-orphans");
  });

  describe("vault setup", () => {
    /**
     * The helper's wrapper, faked: each request's arguments go to $HOME/helper.log, one line each; the answer is
     * $HOME/helper/<key>.{code,out} (default 0 and nothing; key the subcommand, `seal-keychain` for a seal
     * --from-keychain), its stderr `says <key>`.
     */
    function fakeHelper(answers: Record<string, { code?: number; out?: string }>): void {
      const dir = join(home, "helper");
      mkdirSync(dir, { recursive: true });
      for (const [key, a] of Object.entries(answers)) {
        writeFileSync(join(dir, `${key}.code`), String(a.code ?? 0));
        writeFileSync(join(dir, `${key}.out`), a.out ?? "");
      }
      writeFileSync(
        join(share(), "overlord-mac-helper"),
        `#!/bin/bash
read -r magic; read -r token; read -r argc
[ "$magic" = overlord-mac-helper/2 ] || exit 9
[ "$token" = "$(cat "$HOME/.config/overlord-mac-node/vault.token")" ] || { printf '64\\n\\n%s\\n' "$(printf 'wrong token' | base64)"; exit 0; }
args=(); for _ in $(seq "$argc"); do read -r a; args+=("$(printf '%s' "$a" | base64 --decode)"); done
echo "\${args[*]}" >>"$HOME/helper.log"
key=\${args[0]}; [ "\${args[0]}" = seal ] && [ "\${args[2]:-}" = --from-keychain ] && key=seal-keychain
code=$(cat "$HOME/helper/$key.code" 2>/dev/null || echo 0)
out=$(cat "$HOME/helper/$key.out" 2>/dev/null)
[ "$key" = ask ] && out=$(printf '%s' "$out" | sed -n "$(grep -c '^ask' "$HOME/helper.log")p")
printf '%s\\n%s\\n%s\\n' "$code" "$(printf '%s' "$out" | base64 | tr -d '\\n')" "$(printf 'says %s' "$key" | base64)"
`,
      );
      chmodSync(join(share(), "overlord-mac-helper"), 0o755);
    }

    const NONE = { identity: false, sealed: false, rekey: false };
    const caps = (biometric: boolean, op = NONE): string =>
      JSON.stringify({
        biometric,
        age: true,
        plugin: true,
        pq: false,
        providers: { "1password": op, bitwarden: NONE },
      });

    const OP = "OVERLORD_VAULT_OP_ADDRESS=team.1password.com\nOVERLORD_VAULT_OP_EMAIL=me@x.com\n";
    const setup = (...args: string[]) =>
      spawnSync("bash", [NODE, "vault", "setup", ...args], { env: env(), timeout: 20_000 });
    const helperLog = (): string[] =>
      existsSync(join(home, "helper.log"))
        ? readFileSync(join(home, "helper.log"), "utf8").trimEnd().split("\n")
        : [];
    const dockerLog = (): string => readFileSync(join(home, "docker.log"), "utf8");

    it("migrates 1Password from the keychain, joins the vault node with the code, adds the account, then ups", () => {
      joined(OP);
      writeFileSync(join(home, "vault-unjoined"), "");
      fakeHelper({ capabilities: { out: caps(true) }, ask: { out: "A3-SECRET-KEY\nMASTER-PW" } });
      const run = setup("CODE-1");
      expect(run.status).toBe(0);
      expect(helperLog()).toEqual([
        "capabilities",
        "keygen 1password",
        "seal 1password --from-keychain",
        "ask --title Add your 1Password account --kind password --timeout 300 --message Your Secret Key (A3-…), for me@x.com at team.1password.com.",
        "ask --title Add your 1Password account --kind password --timeout 300 --message Your 1Password master password, for me@x.com at team.1password.com.",
      ]);
      expect(dockerLog()).toContain(
        "r/overlord-server@sha256:00 vault join https://c.example CODE-1",
      );
      expect(dockerLog()).toContain(
        "-i -e OP_SECRET_KEY --user overlord-vault -e HOME=/var/lib/overlord-vault -w /var/lib/overlord-vault -v overlord-vault-home:/var/lib/overlord-vault --entrypoint op r/overlord-server@sha256:00 account add --address team.1password.com --email me@x.com --signin --raw",
      );
      // The Secret Key and the password reach op by environment and stdin, never by a command line.
      expect(readFileSync(join(home, "op-key"), "utf8")).toBe("A3-SECRET-KEY\n");
      expect(readFileSync(join(home, "op-stdin"), "utf8")).toBe("MASTER-PW");
      expect(dockerLog()).not.toContain("A3-SECRET-KEY");
      expect(dockerLog()).not.toContain("MASTER-PW");
      expect(composeUps()).toHaveLength(1);
    });

    it("seals from the sheet when the keychain holds no item", () => {
      joined(OP);
      fakeHelper({ capabilities: { out: caps(true) }, "seal-keychain": { code: 3 } });
      expect(setup().status).toBe(0);
      expect(helperLog().slice(1, 4)).toEqual([
        "keygen 1password",
        "seal 1password --from-keychain",
        "seal 1password",
      ]);
    });

    it("touches nothing already sealed under a live key, nor an account already added, nor a joined node", () => {
      joined(OP);
      writeFileSync(join(home, "op-accounts"), '[{"url":"team.1password.com"}]');
      fakeHelper({
        capabilities: { out: caps(true, { identity: true, sealed: true, rekey: false }) },
      });
      expect(setup().status).toBe(0);
      expect(helperLog()).toEqual(["capabilities"]);
      expect(dockerLog()).not.toContain("vault join");
      expect(dockerLog()).not.toContain("account add");
    });

    const BW = "OVERLORD_VAULT_BW_EMAIL=me@x.com\n";

    it("Bitwarden: a two-step demand is answered from a second sheet, the code the only secret on a command line", () => {
      joined(BW);
      writeFileSync(join(home, "bw-says"), "Two-step login code required. Use --code.\n");
      fakeHelper({ capabilities: { out: caps(true) }, ask: { out: "MASTER-PW\n123456" } });
      expect(setup().status).toBe(0);
      const login = readFileSync(join(home, "bw-code-login"), "utf8");
      expect(login).toContain(
        "login me@x.com --passwordenv OVERLORD_BW_PASSWORD --method 0 --code 123456 --raw",
      );
      expect(dockerLog()).not.toContain("MASTER-PW");
    });

    it("Bitwarden: a refused login stops with bw's words, asking no code", () => {
      joined(BW);
      writeFileSync(join(home, "bw-says"), "Username or password is incorrect.\n");
      fakeHelper({ capabilities: { out: caps(true) }, ask: { out: "WRONG-PW" } });
      const run = setup();
      expect(run.status).toBe(1);
      expect(run.stderr.toString()).toContain("Username or password is incorrect.");
      expect(helperLog().filter((l) => l.startsWith("ask"))).toHaveLength(1);
    });

    it("makes a new key when the fingers changed", () => {
      joined(OP);
      fakeHelper({
        capabilities: { out: caps(true, { identity: true, sealed: true, rekey: true }) },
      });
      expect(setup().status).toBe(0);
      expect(helperLog().slice(1, 2)).toEqual(["keygen 1password"]);
    });

    it("stops before sealing anything when Touch ID cannot unlock", () => {
      joined(OP);
      fakeHelper({ capabilities: { out: caps(false) } });
      const run = setup();
      expect(run.status).toBe(1);
      expect(run.stderr.toString()).toContain("no Touch ID unlock on this Mac");
      expect(helperLog()).toEqual(["capabilities"]);
      expect(composeUps()).toHaveLength(0);
    });

    it("stops when the vault node is not joined and no code is given, after sealing", () => {
      joined(OP);
      writeFileSync(join(home, "vault-unjoined"), "");
      fakeHelper({ capabilities: { out: caps(true) } });
      const run = setup();
      expect(run.status).toBe(1);
      expect(run.stderr.toString()).toContain("overlord node enroll <name>-vault");
      expect(composeUps()).toHaveLength(0);
    });

    it("stops when no provider is configured, asking the helper nothing", () => {
      joined("");
      fakeHelper({});
      const run = setup();
      expect(run.status).toBe(1);
      expect(run.stderr.toString()).toContain("OVERLORD_VAULT_OP_EMAIL or OVERLORD_VAULT_BW_EMAIL");
      expect(helperLog()).toEqual([]);
    });
  });

  it("refuses a route that is neither socks nor direct", () => {
    joined("OVERLORD_NODE_HUB_ROUTE=tun\n");
    const run = up();
    expect(run.status).toBe(1);
    expect(run.stderr.toString()).toContain("OVERLORD_NODE_HUB_ROUTE=tun");
    expect(composeUps()).toHaveLength(0);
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

  /** A pinned image whose /opt/overlord/version.json says `version` (fake docker, first on the script's PATH). */
  function pinned(version: string | null): void {
    const share = join(home, ".local/share/overlord-mac-node");
    mkdirSync(share, { recursive: true });
    writeFileSync(join(share, "images.env"), "OVERLORD_SERVER_IMAGE=r/overlord-server@sha256:00\n");
    const orb = join(home, ".orbstack/bin");
    mkdirSync(orb, { recursive: true });
    const answer =
      version === null ? "exit 1" : `echo '{"version": "${version}", "commit": "abc"}'`;
    writeFileSync(
      join(orb, "docker"),
      `#!/bin/bash\n[ "$*" = "run --rm --entrypoint cat r/overlord-server@sha256:00 /opt/overlord/version.json" ] || exit 9\n${answer}\n`,
    );
    chmodSync(join(orb, "docker"), 0o755);
  }

  it("follows only a release newer than the pinned image", () => {
    pinned("16.1.0");
    for (const older of ["16.1.0", "16.0.9", "9.99.99"]) {
      ask(older);
      const run = follow();
      expect(run.status).toBe(4);
      expect(upgraded()).toBeNull();
      expect(last().slice(1)).toEqual([older, "4"]);
      expect(readFileSync(join(dir(), "upgrade.log"), "utf8")).toContain(
        "not newer than the pinned 16.1.0",
      );
    }
    ask("16.10.0");
    expect(follow().status).toBe(0);
    expect(upgraded()).toBe("v16.10.0");
  });

  it("refuses when the pinned image's version cannot be read", () => {
    pinned(null);
    ask("99.0.0");
    expect(follow().status).toBe(4);
    expect(upgraded()).toBeNull();
    expect(last().slice(1)).toEqual(["99.0.0", "4"]);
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

describe("overlord-mac-node pull under launchd's bare PATH", () => {
  /** A configured Mac: config, the broker key and the cosign key; docker and cosign in OrbStack's and Homebrew's place. */
  function configured(): void {
    const conf = join(home, ".config/overlord-mac-node");
    mkdirSync(conf, { recursive: true });
    writeFileSync(
      join(conf, "config"),
      "OVERLORD_NODE_NAME=laptop\nOVERLORD_NODE_CENTRAL=https://c.example\nSESAME_URL=https://sesame.example\n",
    );
    writeFileSync(join(conf, "sesame.key"), "key\n");
    writeFileSync(join(conf, "cosign.pub"), "pub\n");
    for (const tool of ["docker", "cosign", "curl"])
      put(join(home, ".orbstack/bin"), tool, "exit 0");
  }

  function put(dir: string, name: string, body: string): void {
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, name), `#!/bin/bash\n${body}\n`);
    chmodSync(join(dir, name), 0o755);
  }

  // The follow job's PATH: launchd's, without ~/.local/bin (where the play installs sesame).
  const pull = () =>
    spawnSync("bash", [NODE, "pull", "v1.2.3"], {
      env: { HOME: home, PATH: "/usr/bin:/bin", TMPDIR: home },
      timeout: 20_000,
    });

  it("finds sesame in ~/.local/bin", () => {
    configured();
    put(join(home, ".local/bin"), "sesame", `echo "$@" >>"$HOME/sesame.log"; exit 1`);
    const run = pull();
    expect(readFileSync(join(home, "sesame.log"), "utf8")).toStartWith("aws ecr-pull-overlord");
    expect(run.stderr.toString()).not.toContain("command not found");
  });

  // The script also searches /usr/local/bin and /opt/homebrew/bin: a host with sesame there cannot run this case.
  const hostSesame = ["/usr/local/bin/sesame", "/opt/homebrew/bin/sesame"].some((p) =>
    existsSync(p),
  );
  it.skipIf(hostSesame)("names a missing sesame instead of blaming the broker", () => {
    configured();
    const run = pull();
    expect(run.status).toBe(1);
    expect(run.stderr.toString()).toContain("not found on PATH: sesame");
    expect(run.stderr.toString()).not.toContain("the broker refused");
  });

  it("renders the LaunchAgents with an absolute PATH holding ~/.local/bin, XML-escaped", () => {
    // A home with & in its name: the plists must stay XML.
    const amp = join(home, "a&b");
    mkdirSync(amp);
    const share = join(amp, ".local/share/overlord-mac-node");
    mkdirSync(share, { recursive: true });
    for (const f of [
      "io.spare-cycles.overlord.mac-helper.plist.in",
      "io.spare-cycles.overlord.mac-node.follow.plist.in",
    ])
      writeFileSync(join(share, f), readFileSync(join(DIR, f)));
    put(share, "overlord-mac-helper", "exit 0");
    mkdirSync(join(amp, ".config/overlord-mac-node"), { recursive: true });
    writeFileSync(
      join(amp, ".config/overlord-mac-node/config"),
      "OVERLORD_NODE_CENTRAL=https://c.example\n",
    );
    put(join(amp, ".local/bin"), "launchctl", "exit 0");
    const run = spawnSync("bash", [NODE, "install"], {
      env: { HOME: amp, PATH: "/usr/bin:/bin", TMPDIR: home },
      timeout: 20_000,
    });
    expect(run.stderr.toString()).toBe("");
    expect(run.status).toBe(0);
    const esc = amp.replace("&", "&amp;");
    for (const label of [
      "io.spare-cycles.overlord.mac-helper",
      "io.spare-cycles.overlord.mac-node.follow",
    ]) {
      const plist = readFileSync(join(amp, `Library/LaunchAgents/${label}.plist`), "utf8");
      const path = plist.match(/<key>PATH<\/key>\s*<string>([^<]*)<\/string>/u)?.[1] ?? "";
      expect(path.split(":")).toEqual([
        `${esc}/.orbstack/bin`,
        `${esc}/.local/bin`,
        "/usr/local/bin",
        "/opt/homebrew/bin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
      ]);
    }
  });
});
