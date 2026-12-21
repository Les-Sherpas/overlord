// `bun test scripts/mac-node.test.ts`: the Mac container node's host scripts (docker/server/mac-node/), on Linux. The
// helper wrapper's wire (docs/specs/2026-12-15-mac-node-compose.md §2) end to end, through its stdin and stdout as
// launchd's inetd mode hands it the connection, with fake `swiftc` and `codesign`; and `overlord-mac-node follow`'s
// side of the upgrade queue (packaging/linux/overlord-upgrade.sh's contract), `upgrade` stubbed by
// OVERLORD_MAC_NODE_UPGRADE; and `overlord-mac-node up`'s route to the hub, with fake `docker` and `dscacheutil`.
import { afterEach, beforeEach, describe, expect, test as it } from "bun:test";
import { spawn, spawnSync } from "node:child_process";
import {
  chmodSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  statSync,
  symlinkSync,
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
  // The compiled "helper": its arguments and stdin as JSON on stdout and appended to $HOME/helper-calls (host-exec's
  // confirm sends the helper's stdout nowhere), "helper-err" on stderr, exit FAKE_EXIT.
  script(
    "swiftc",
    `out=; while [ $# -gt 0 ]; do [ "$1" = -o ] && out=$2; shift; done
echo compiled >>"$HOME/compiles"
if [ -n "\${FAKE_SWIFTC_FAIL:-}" ]; then echo "error: no SDK" >&2; exit 1; fi
cat >"$out" <<'EOF'
#!/bin/bash
call=$(python3 -c 'import json, sys; print(json.dumps({"args": sys.argv[1:], "stdin": sys.stdin.read()}))' "$@")
printf '%s\\n' "$call"
printf '%s\\n' "$call" >>"$HOME/helper-calls"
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

/** One connection: the raw request bytes in, the three response lines out; `launcher` runs the wrapper (`taskset`). */
function call(
  request: string,
  extra: Record<string, string> = {},
  launcher: readonly string[] = [],
) {
  if (
    !(
      existsSync(join(home, ".config/overlord-mac-node/helper.token")) ||
      existsSync(join(home, ".config/overlord-mac-node/vault.token"))
    )
  )
    writeToken();
  const [command, ...args] = [...launcher, "bash", WRAPPER];
  const run = spawnSync(command ?? "bash", args, {
    env: env(extra),
    input: request,
    timeout: 20_000,
  });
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

type ComposeMount =
  | string
  | { type?: string; source?: string; target?: string; read_only?: boolean };
type ComposeFile = {
  services: Record<
    string,
    { volumes?: ComposeMount[]; environment?: Record<string, string>; network_mode?: string }
  >;
};
const composeFile = (path = join(DIR, "compose.yml")): ComposeFile =>
  Bun.YAML.parse(readFileSync(path, "utf8")) as ComposeFile;

/** compose's interpolation of `${VAR}`, `${VAR:-default}` and `${VAR:?error}`, innermost first, from `vars`. */
function interpolate(text: string, vars: Record<string, string>): string {
  const inner = /\$\{([A-Z0-9_]+)(?::([-?])([^{}]*))?\}/u;
  let out = text;
  for (let m = inner.exec(out); m; m = inner.exec(out)) {
    const [whole, name = "", op, arg = ""] = m;
    const value = vars[name] ?? "";
    if (op === "?" && value === "") throw new Error(`${name} unset: ${arg}`);
    out = out.replace(whole, op === "-" && value === "" ? arg : value);
  }
  return out;
}

/** Each bind of `service` as `<source> -> <target> [ro]`, its paths interpolated from `vars`. */
function binds(compose: ComposeFile, service: string, vars: Record<string, string>): string[] {
  return (compose.services[service]?.volumes ?? []).flatMap((m) => {
    // A short-syntax entry is a named volume here; a path source would be a bind the test must see.
    if (typeof m === "string") {
      expect({ service, mount: m }).toEqual({
        service,
        mount: expect.stringMatching(/^[a-z-]+:/u),
      });
      return [];
    }
    if (m.type !== "bind") return [];
    const ro = m.read_only === true ? " ro" : "";
    return [`${interpolate(m.source ?? "", vars)} -> ${interpolate(m.target ?? "", vars)}${ro}`];
  });
}

describe("compose.yml", () => {
  it("lets only the vault node mount the vault's token and its directory, never the node or a forwarder", () => {
    const compose = composeFile();
    const mounts = (name: string): string => JSON.stringify(compose.services[name]?.volumes ?? []);
    for (const name of Object.keys(compose.services).filter((n) => n !== "vault")) {
      expect({ name, vaultToken: mounts(name).includes("vault.token") }).toEqual({
        name,
        vaultToken: false,
      });
      expect({ name, vaultDir: mounts(name).includes("overlord-mac-node/vault") }).toEqual({
        name,
        vaultDir: false,
      });
      expect({ name, vaultRun: mounts(name).includes("vault-helper-run") }).toEqual({
        name,
        vaultRun: name === "vault-helper-bridge",
      });
    }
    expect(mounts("vault")).toContain("vault.token");
  });

  it("gives the node neither the vault token (which may call host-exec) nor anything under the Mac's Library/", () => {
    const node = JSON.stringify(composeFile().services["node"]?.volumes ?? []);
    expect(node).not.toContain("vault.token");
    expect(node).not.toContain("Library/");
  });

  it("lets vault-helper-bridge wait 780 s for an answer: a 120 s confirm then a command of up to 600 s", () => {
    const compose = Bun.YAML.parse(readFileSync(join(DIR, "compose.yml"), "utf8")) as {
      services: Record<string, { entrypoint?: string[] }>;
    };
    const entrypoint = compose.services["vault-helper-bridge"]?.entrypoint ?? [];
    expect(entrypoint[entrypoint.indexOf("-t") + 1]).toBe("780");
  });

  it("gives the node no Mac SSH agent", () => {
    const node = composeFile().services["node"];
    expect(Object.keys(node?.environment ?? {})).not.toContain("SSH_AUTH_SOCK");
    expect(JSON.stringify(node?.volumes ?? [])).not.toContain("ssh-auth.sock");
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
    expect(call(request(["confirm"])).code).toBe(0);
    expect(call(request(["confirm"])).code).toBe(0);
    expect(compiles()).toBe(1);
    expect(readFileSync(join(home, "codesigns"), "utf8")).toContain(
      "--identifier io.spare-cycles.overlord.mac-helper",
    );
  });

  it("answers 4 with the compiler's words when the compile fails, and caches nothing", () => {
    const r = call(request(["confirm"]), { FAKE_SWIFTC_FAIL: "1" });
    expect(r.code).toBe(4);
    expect(r.stderr).toContain("error: no SDK");
    expect(call(request(["confirm"])).code).toBe(0);
    expect(compiles()).toBe(2);
  });

  it.each([
    ["an unknown subcommand", request(["rm", "-rf"]), "unknown subcommand"],
    [
      "a version 1 request (no token)",
      "overlord-mac-helper/1\n1\nY29uZmlybQ==\n",
      "not an overlord-mac-helper/2",
    ],
    ["no token", "overlord-mac-helper/2\n", "no token"],
    ["a wrong token", request(["confirm"], "", "f".repeat(64)), "token is not this Mac's"],
    ["an empty token", request(["confirm"], "", ""), "token is not this Mac's"],
    ["the token's prefix", request(["confirm"], "", TOKEN.slice(0, 63)), "token is not this Mac's"],
    ["no arguments", `overlord-mac-helper/2\n${TOKEN}\n0\n`, "not 1 to 16"],
    ["17 arguments", request(["confirm", ...Array(16).fill("x")]), "not 1 to 16"],
    ["a non-numeric count", `overlord-mac-helper/2\n${TOKEN}\n1x\nY29uZmlybQ==\n`, "not 1 to 16"],
    [
      "an argument that is not base64",
      `overlord-mac-helper/2\n${TOKEN}\n1\ncon firm\n`,
      "not base64",
    ],
    ["a missing argument", `overlord-mac-helper/2\n${TOKEN}\n2\nY29uZmlybQ==\n`, "missing"],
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
    const r = call(request(["confirm"], "", ""));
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

  it.each(["approve-create", "capabilities", "keygen", "seal", "unlock", "forget"])(
    "refuses %s to the node token, running nothing",
    (subcommand) => {
      const r = call(request([subcommand, "1password"]));
      expect(r.code).toBe(64);
      expect(r.stdout).toBe("");
      expect(r.stderr).toContain(`the node token may not call ${subcommand}`);
      expect(compiles()).toBe(0);
    },
  );

  it("refuses confirm to the vault token, running nothing", () => {
    const r = call(request(["confirm"], "", VAULT_TOKEN));
    expect(r.code).toBe(64);
    expect(r.stderr).toContain("the vault token may not call confirm");
    expect(compiles()).toBe(0);
  });

  it.each(["ask", "confirm"])("lets the node token call %s", (subcommand) => {
    expect(call(request([subcommand, "--x", "y"])).code).toBe(0);
  });

  it.each(["check", "approve", "store"])(
    "refuses %s to the node token as an unknown subcommand, running nothing",
    (subcommand) => {
      const r = call(request([subcommand, "--item", "1password"]));
      expect(r.code).toBe(64);
      expect(r.stdout).toBe("");
      expect(r.stderr).toContain(`unknown subcommand '${subcommand}'`);
      expect(compiles()).toBe(0);
    },
  );

  it("lets the vault token call ask, passed to the compiled helper unchanged", () => {
    const args = ["ask", "--title", "t", "--kind", "code", "--timeout", "5"];
    const r = call(request(args, "", VAULT_TOKEN));
    expect(r.code).toBe(0);
    expect(JSON.parse(r.stdout).args).toEqual(args);
  });

  it("lets the vault token call approve-create, its stdin and arguments passed to the compiled helper unchanged", () => {
    const args = ["approve-create", "--title", "Create an item in 1Password", "--timeout", "120"];
    const stdin = "Title: Qonto API\nFields: client_id (text), client_secret (concealed)\n";
    const r = call(request(args, stdin, VAULT_TOKEN), { FAKE_EXIT: "1" });
    expect(r.code).toBe(1);
    expect(JSON.parse(r.stdout)).toEqual({ args, stdin });
    expect(compiles()).toBe(1);
  });

  it("runs the vault's subcommands through overlord-mac-vault for the vault token", () => {
    const caps = call(request(["capabilities"], "", VAULT_TOKEN));
    expect(caps.code).toBe(0);
    expect(Object.keys(JSON.parse(caps.stdout).providers)).toEqual(["1password", "bitwarden"]);
    expect(JSON.parse(caps.stdout).create).toBe(true);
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
    expect(call(request(["confirm"])).stderr).toContain("token is not this Mac's");
    writeToken();
    rmSync(join(home, ".config/overlord-mac-node/vault.token"));
    expect(call(request(["confirm"])).code).toBe(0);
    expect(call(request(["capabilities"], "", VAULT_TOKEN)).stderr).toContain(
      "token is not this Mac's",
    );
  });

  it("refuses every request while both token files hold the same token", () => {
    writeFileSync(join(home, ".config/overlord-mac-node/vault.token"), `${TOKEN}\n`);
    for (const subcommand of ["unlock", "confirm"]) {
      const r = call(request([subcommand, "1password"]));
      expect(r.code).toBe(64);
      expect(r.stderr).toContain("holds the same token");
    }
    expect(compiles()).toBe(0);
  });
});

// host-exec (overlord-mac-host-exec): a command on macOS itself for the vault token, through the wrapper's real wire.
// The login shell is $SHELL=/bin/bash here (bash -l on Linux, HOME the temp home); commands are named by absolute path,
// since a login shell may reset PATH.
describe("overlord-mac-helper host-exec", () => {
  beforeEach(() => {
    writeToken();
    writeVaultToken();
  });

  const NEVER_ASK = ["--mode", "never-ask", "--who", "main session", "--timeout", "10"];
  const PRINT_ARGV = [
    "/usr/bin/python3",
    "-c",
    "import json, sys; print(json.dumps(sys.argv[1:]))",
  ];
  const grantFile = (): string =>
    join(home, "Library/Application Support/overlord-mac-helper/host-exec.grant");
  const ran = (): string => join(home, "ran");
  const touchRan = (): string[] => ["/usr/bin/touch", join(home, "ran")];

  /** The NUL-terminated argv host-exec reads on stdin. */
  const nulArgv = (argv: readonly string[]): string => argv.map((a) => `${a}\0`).join("");

  /** One host-exec request; its response lines as a map (stdout, stderr and detail decoded). */
  function hostExec(
    options: readonly string[],
    stdin: string,
    extra: Record<string, string> = {},
    token = VAULT_TOKEN,
    launcher: readonly string[] = [],
  ) {
    const r = call(
      request(["host-exec", ...options], stdin, token),
      { SHELL: "/bin/bash", ...extra },
      launcher,
    );
    const lines = r.stdout.split("\n");
    const fields: Record<string, string> = {};
    for (const line of lines.slice(1, -1)) {
      const space = line.indexOf(" ");
      fields[line.slice(0, space)] = line.slice(space + 1);
    }
    return {
      code: r.code,
      stderr: r.stderr,
      magic: lines[0],
      keys: lines.slice(1, -1).map((l) => l.slice(0, l.indexOf(" "))),
      fields,
      stdout: unb64(fields["stdout"] ?? ""),
      commandStderr: unb64(fields["stderr"] ?? ""),
      detail: unb64(fields["detail"] ?? ""),
    };
  }

  /** The helper's confirm calls so far: their arguments and the text on their stdin. */
  const confirms = (): { args: string[]; stdin: string }[] =>
    existsSync(join(home, "helper-calls"))
      ? readFileSync(join(home, "helper-calls"), "utf8")
          .trimEnd()
          .split("\n")
          .map((l) => JSON.parse(l) as { args: string[]; stdin: string })
          .filter((c) => c.args[0] === "confirm")
      : [];

  function writeConfig(text: string): void {
    writeFileSync(join(home, ".config/overlord-mac-node/config"), text);
  }

  it("answers the contract's lines in order, the command's stdout and exit code", () => {
    const r = hostExec(NEVER_ASK, nulArgv(["/bin/sh", "-c", "echo out; echo err >&2; exit 7"]));
    expect(r.code).toBe(0);
    expect(r.magic).toBe("overlord-host-exec/1");
    expect(r.keys).toEqual([
      "outcome",
      "mode",
      "until",
      "exit",
      "killed",
      "duration-ms",
      "stdout-truncated",
      "stderr-truncated",
      "stdout",
      "stderr",
      "detail",
    ]);
    expect(r.fields).toMatchObject({
      outcome: "ran",
      mode: "never-ask",
      until: "0",
      exit: "7",
      killed: "0",
    });
    expect([r.stdout, r.commandStderr, r.detail]).toEqual(["out\n", "err\n", ""]);
    expect(Number(r.fields["duration-ms"])).toBeGreaterThanOrEqual(0);
    expect(confirms()).toHaveLength(0);
  });

  it("hands the command its argv exactly, through no shell string", () => {
    const args = [
      "two  words",
      `"double" 'single'`,
      "$(touch pwned)",
      "; touch pwned",
      "`touch pwned`",
      "line\nbreak",
      "",
      "trailing\\",
    ];
    const r = hostExec([...NEVER_ASK, "--cwd", home], nulArgv([...PRINT_ARGV, ...args]));
    expect(r.fields["outcome"]).toBe("ran");
    expect(r.fields["exit"]).toBe("0");
    expect(JSON.parse(r.stdout)).toEqual(args);
    expect(existsSync(join(home, "pwned"))).toBe(false);
  });

  it("refuses host-exec and host-exec-lock to the node token, running nothing; the vault token may call both", () => {
    for (const subcommand of ["host-exec", "host-exec-lock"]) {
      const r = call(request([subcommand, ...NEVER_ASK], nulArgv(touchRan()), TOKEN), {
        SHELL: "/bin/bash",
      });
      expect(r.code).toBe(64);
      expect(r.stdout).toBe("");
      expect(r.stderr).toContain(`the node token may not call ${subcommand}`);
    }
    expect(existsSync(ran())).toBe(false);
    expect(compiles()).toBe(0);
    expect(hostExec(NEVER_ASK, nulArgv(touchRan())).fields["outcome"]).toBe("ran");
    expect(existsSync(ran())).toBe(true);
    expect(call(request(["host-exec-lock"], "", VAULT_TOKEN))).toEqual({
      code: 0,
      stderr: "",
      stdout: "locked\n",
    });
  });

  it("keeps the first 131072 bytes of each stream, saying it cut them", () => {
    const r = hostExec(
      NEVER_ASK,
      nulArgv([
        "/usr/bin/python3",
        "-c",
        "import sys; sys.stdout.write('a' * 200000); sys.stderr.write('b' * 131073)",
      ]),
    );
    expect(r.fields).toMatchObject({
      outcome: "ran",
      "stdout-truncated": "1",
      "stderr-truncated": "1",
    });
    expect(r.stdout).toBe("a".repeat(131072));
    expect(r.commandStderr).toBe("b".repeat(131072));
    const exact = hostExec(
      NEVER_ASK,
      nulArgv(["/usr/bin/python3", "-c", "import sys; sys.stdout.write('a' * 131072)"]),
    );
    expect(exact.fields).toMatchObject({ "stdout-truncated": "0", "stderr-truncated": "0" });
    expect(exact.stdout).toHaveLength(131072);
  });

  // The drain timer and the watchdog are subshells TERMed right after they fork. On a busy CPU the signal lands before
  // bash has reset the traps the subshell inherited, and bash's handler ran the script's EXIT trap there, deleting the
  // run's directory under the main process: `ran`, exit 0, empty stdout and stderr. One CPU shared with a busy loop
  // makes that the common case (30 of 30 runs before the fix).
  it("answers the command's whole output when its subshells are TERMed before they ran (one busy CPU)", () => {
    const cpu =
      /^Cpus_allowed_list:\s*(\d+)/m.exec(readFileSync("/proc/self/status", "utf8"))?.[1] ?? "0";
    const busy = spawn("taskset", ["-c", cpu, "sh", "-c", "while :; do :; done"], {
      stdio: "ignore",
    });
    try {
      const argv = nulArgv([
        "/usr/bin/python3",
        "-c",
        "import sys; sys.stdout.write('a' * 131072); sys.stderr.write('err')",
      ]);
      for (let run = 0; run < 15; run++) {
        const r = hostExec(NEVER_ASK, argv, {}, VAULT_TOKEN, ["taskset", "-c", cpu]);
        expect({
          run,
          ...r.fields,
          stdout: r.stdout.length,
          stderr: r.commandStderr,
        }).toMatchObject({
          run,
          outcome: "ran",
          exit: "0",
          "stdout-truncated": "0",
          stdout: 131072,
          stderr: "err",
        });
      }
    } finally {
      busy.kill("SIGKILL");
    }
  }, 60_000);

  it("reads an endless stream away while it runs, keeping only the cap, and stops at --timeout", () => {
    const r = hostExec(
      ["--mode", "never-ask", "--who", "main", "--timeout", "1"],
      nulArgv(["/usr/bin/yes"]),
    );
    expect(r.fields).toMatchObject({ outcome: "ran", exit: "124", "stdout-truncated": "1" });
    expect(r.stdout).toHaveLength(131072);
  });

  it("answers within the drain grace when the command leaves a process holding its output", () => {
    const started = Date.now();
    const r = hostExec(
      NEVER_ASK,
      nulArgv(["/bin/sh", "-c", "echo hi; (/bin/sleep 30 &) ; exit 3"]),
    );
    expect(Date.now() - started).toBeLessThan(10_000);
    expect(r.fields).toMatchObject({ outcome: "ran", exit: "3" });
    expect(r.stdout).toBe("hi\n");
  });

  it("stops the command's whole process group at --timeout: exit 124, killed 1, the grandchild dead too", () => {
    const pidFile = join(home, "grandchild.pid");
    const started = Date.now();
    const r = hostExec(
      ["--mode", "never-ask", "--who", "main", "--timeout", "1"],
      nulArgv(["/bin/sh", "-c", '/bin/sleep 30 & echo $! >"$0"; /bin/sleep 30', pidFile]),
    );
    expect(Date.now() - started).toBeLessThan(10_000);
    expect(r.fields).toMatchObject({ outcome: "ran", exit: "124", killed: "1" });
    expect(Number(r.fields["duration-ms"])).toBeGreaterThanOrEqual(1000);
    const pid = readFileSync(pidFile, "utf8").trim();
    // Gone, or a zombie its new parent has not reaped yet: either way no longer running.
    const state = existsSync(`/proc/${pid}/stat`)
      ? (readFileSync(`/proc/${pid}/stat`, "utf8").split(") ")[1] ?? "").charAt(0)
      : "gone";
    expect(["gone", "Z", "X"]).toContain(state);
  });

  it("ask: draws the confirm on every call, the argv quoted one per line, and runs only on approval", () => {
    const options = ["--mode", "ask", "--who", "main session", "--timeout", "10", "--cwd", home];
    const r = hostExec(options, nulArgv([...touchRan(), "; touch pwned"]));
    expect(r.fields).toMatchObject({ outcome: "ran", mode: "ask", until: "0" });
    expect(hostExec(options, nulArgv(touchRan())).fields["outcome"]).toBe("ran");
    const drawn = confirms();
    expect(drawn).toHaveLength(2);
    expect(drawn[0]?.args).toEqual([
      "confirm",
      "--title",
      "Run a command on this Mac",
      "--timeout",
      "120",
    ]);
    expect(drawn[0]?.stdin).toContain("main session");
    expect(drawn[0]?.stdin).toContain(`  /usr/bin/touch\n  ${home}/ran\n  \\;\\ touch\\ pwned\n`);
    expect(drawn[0]?.stdin).toContain(home);
    expect(drawn[0]?.stdin).toContain("10 s");
    expect(existsSync(join(home, "pwned"))).toBe(false);
  });

  it.each([
    ["1", "denied"],
    ["2", "timed-out"],
    ["4", "unavailable"],
  ])("ask: a confirm that exits %s answers %s, running nothing", (exit, outcome) => {
    const r = hostExec(["--mode", "ask", "--who", "main", "--timeout", "10"], nulArgv(touchRan()), {
      FAKE_EXIT: exit,
    });
    expect(r.code).toBe(0);
    expect(r.fields).toMatchObject({
      outcome,
      mode: "ask",
      exit: "",
      killed: "0",
      "duration-ms": "0",
    });
    expect(r.detail).not.toBe("");
    expect(existsSync(ran())).toBe(false);
  });

  it("grant-30m: one confirm opens a 30-minute window, host-exec-lock closes it, an expired one asks again", () => {
    const options = ["--mode", "grant-30m", "--who", "main", "--timeout", "10"];
    const before = Math.floor(Date.now() / 1000);
    const first = hostExec(options, nulArgv(touchRan()));
    expect(first.fields).toMatchObject({ outcome: "ran", mode: "grant-30m" });
    expect(confirms()).toHaveLength(1);
    expect(confirms()[0]?.stdin).toContain("30-minute window");
    expect(confirms()[0]?.stdin).toContain("host-exec-lock");
    const end = Number(readFileSync(grantFile(), "utf8").trim());
    expect(end).toBeGreaterThanOrEqual(before + 1800);
    expect(end).toBeLessThanOrEqual(Math.floor(Date.now() / 1000) + 1800);
    expect(first.fields["until"]).toBe(String(end));
    expect(statSync(grantFile()).mode & 0o777).toBe(0o600);
    expect(statSync(dirname(grantFile())).mode & 0o777).toBe(0o700);

    const second = hostExec(options, nulArgv(touchRan()));
    expect(second.fields).toMatchObject({ outcome: "ran", until: String(end) });
    expect(confirms()).toHaveLength(1);

    expect(call(request(["host-exec-lock"], "", VAULT_TOKEN)).stdout).toBe("locked\n");
    expect(existsSync(grantFile())).toBe(false);
    hostExec(options, nulArgv(touchRan()));
    expect(confirms()).toHaveLength(2);

    writeFileSync(grantFile(), `${Math.floor(Date.now() / 1000) - 10}\n`);
    hostExec(options, nulArgv(touchRan()));
    expect(confirms()).toHaveLength(3);
  });

  it("grant-30m: a denied confirm opens no window", () => {
    const r = hostExec(
      ["--mode", "grant-30m", "--who", "main", "--timeout", "10"],
      nulArgv(touchRan()),
      {
        FAKE_EXIT: "1",
      },
    );
    expect(r.fields).toMatchObject({ outcome: "denied", until: "0" });
    expect(existsSync(grantFile())).toBe(false);
    expect(existsSync(ran())).toBe(false);
  });

  it("the Mac's floor: ask makes a never-ask request draw the confirm", () => {
    writeConfig("OVERLORD_MAC_HOST_EXEC=ask\n");
    const r = hostExec(NEVER_ASK, nulArgv(touchRan()));
    expect(r.fields).toMatchObject({ outcome: "ran", mode: "ask" });
    expect(confirms()).toHaveLength(1);
  });

  it("the Mac's floor never loosens a stricter request", () => {
    writeConfig("OVERLORD_MAC_HOST_EXEC=never-ask\n");
    expect(
      hostExec(["--mode", "ask", "--who", "m", "--timeout", "5"], nulArgv(touchRan())).fields[
        "mode"
      ],
    ).toBe("ask");
    expect(confirms()).toHaveLength(1);
  });

  it.each([
    ["off", "OVERLORD_MAC_HOST_EXEC=off"],
    ["sometimes", "OVERLORD_MAC_HOST_EXEC=sometimes"],
  ])("the Mac's floor %s: outcome off, nothing runs, no confirm", (value, line) => {
    writeConfig(`OTHER=1\n${line}\n`);
    const r = hostExec(NEVER_ASK, nulArgv(touchRan()));
    expect(r.fields).toMatchObject({ outcome: "off", mode: "off", exit: "", "duration-ms": "0" });
    expect(r.detail).toContain(value);
    expect(existsSync(ran())).toBe(false);
    expect(confirms()).toHaveLength(0);
  });

  it("runs in --cwd, $HOME by default", () => {
    const sub = join(home, "sub dir");
    mkdirSync(sub);
    expect(hostExec([...NEVER_ASK, "--cwd", sub], nulArgv(["/bin/pwd"])).stdout).toBe(
      `${realpathSync(sub)}\n`,
    );
    expect(hostExec(NEVER_ASK, nulArgv(["/bin/pwd"])).stdout).toBe(`${realpathSync(home)}\n`);
  });

  it.each([
    ["a relative --cwd", ["--cwd", "sub"], nulArgv(touchRan())],
    ["a --cwd that does not exist", ["--cwd", "/nonexistent/dir"], nulArgv(touchRan())],
    ["an empty argv", [], ""],
    ["a last argument with no NUL", [], `${nulArgv(touchRan())}extra`],
    ["257 arguments", [], nulArgv(["/bin/true", ...Array(256).fill("x")])],
    ["an argv over 65536 bytes", [], nulArgv(["/bin/true", "x".repeat(65536)])],
  ])("answers invalid for %s, running nothing", (_, cwd, stdin) => {
    const r = hostExec([...NEVER_ASK, ...cwd], stdin);
    expect(r.code).toBe(0);
    expect(r.fields).toMatchObject({ outcome: "invalid", exit: "", "duration-ms": "0" });
    expect(r.detail).not.toBe("");
    expect(existsSync(ran())).toBe(false);
  });

  it.each([
    ["no --mode", ["--who", "m", "--timeout", "5"]],
    ["an unknown --mode", ["--mode", "always", "--who", "m", "--timeout", "5"]],
    ["--timeout 0", ["--mode", "never-ask", "--who", "m", "--timeout", "0"]],
    ["--timeout 601", ["--mode", "never-ask", "--who", "m", "--timeout", "601"]],
    ["an unknown option", [...NEVER_ASK, "--shell", "/bin/sh"]],
  ])("exits 64 for %s, running nothing", (_, options) => {
    const r = call(request(["host-exec", ...options], nulArgv(touchRan()), VAULT_TOKEN), {
      SHELL: "/bin/bash",
    });
    expect(r.code).toBe(64);
    expect(r.stdout).toBe("");
    expect(existsSync(ran())).toBe(false);
  });

  it("capabilities reports the Mac's floor as host_exec: never-ask by default, the config's value, off when unknown", () => {
    const floor = (): string =>
      JSON.parse(call(request(["capabilities"], "", VAULT_TOKEN)).stdout).host_exec;
    expect(floor()).toBe("never-ask");
    writeConfig("OVERLORD_MAC_HOST_EXEC=off\n");
    expect(floor()).toBe("off");
    writeConfig("OVERLORD_MAC_HOST_EXEC=grant-30m\n");
    expect(floor()).toBe("grant-30m");
    writeConfig("OVERLORD_MAC_HOST_EXEC=yes\n");
    expect(floor()).toBe("off");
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
  *" --entrypoint op "*" signin "*) cat >"$HOME/op-signin-stdin"; [ ! -e "$HOME/op-wrong" ] ;;
esac
`,
    );
    chmodSync(join(orb, "docker"), 0o755);
    // `sesame keygen <file>`: a key file, and the public half on stdout as the real client prints it; each call logged.
    writeFileSync(
      join(orb, "sesame"),
      `#!/bin/bash
echo "$@" >>"$HOME/sesame.log"
[ "$1" = keygen ] && { echo seed >"$2"; echo "public_key: ed25519:PUB"; }
`,
    );
    chmodSync(join(orb, "sesame"), 0o755);
    const conf = join(home, ".config/overlord-mac-node");
    mkdirSync(conf, { recursive: true });
    const secretive = join(home, "secretive.sock");
    writeFileSync(
      join(conf, "config"),
      `OVERLORD_NODE_NAME=laptop\nOVERLORD_NODE_CENTRAL=https://c.example\nOVERLORD_NODE_SECRETIVE_SOCKET=${secretive}\n${config}`,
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

  it("makes the sessions' broker key once, says its registry entry, and hands compose its file and workload", () => {
    joined("SESAME_URL=https://sesame.example\n");
    const run = up();
    expect(run.status).toBe(0);
    const conf = join(home, ".config/overlord-mac-node");
    const keyPath = join(conf, "sessions-sesame.key");
    expect(readFileSync(keyPath, "utf8")).toBe("seed\n");
    expect(statSync(keyPath).mode & 0o077).toBe(0);
    expect(run.stdout.toString()).toContain(
      'register workload overlord-sessions-laptop with key: { public_key: "ed25519:PUB" }',
    );
    expect(nodeEnv()).toContain(
      `OVERLORD_NODE_NAME=laptop\nOVERLORD_NODE_SESSIONS_SESAME_KEY=${keyPath}\nSESAME_URL=https://sesame.example\n`,
    );
    const vars = Object.fromEntries(
      nodeEnv()
        .split("\n")
        .filter((l) => l.includes("="))
        .map((l) => [l.slice(0, l.indexOf("=")), l.slice(l.indexOf("=") + 1)]),
    );
    const environment = composeFile().services["node"]?.environment ?? {};
    expect(interpolate(environment["SESAME_AUTH"] ?? "", vars)).toBe(
      "key:overlord-sessions-laptop:/etc/overlord-sessions-sesame.key",
    );
    expect(interpolate(environment["SESAME_URL"] ?? "", vars)).toBe("https://sesame.example");
    // A second `up` keeps the key: its public half is the registry's.
    expect(up().status).toBe(0);
    expect(readFileSync(join(home, "sesame.log"), "utf8").match(/^keygen /gmu)).toHaveLength(1);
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

  it("makes relay-forward's endpoints directory before compose starts, and refuses a replica home that exposes the Mac's controls", () => {
    joined("");
    expect(up().status).toBe(0);
    expect(statSync(join(home, ".omp/browser-relay/endpoints")).isDirectory()).toBe(true);
    for (const bad of [
      home,
      join(home, ".config"),
      join(home, "Library/LaunchAgents"),
      join(home, ".ssh"),
      "/tmp",
    ]) {
      rmSync(join(home, "secretive.sock"), { force: true });
      joined(`OVERLORD_NODE_REPLICA_HOME=${bad}\n`);
      const run = up();
      expect({ bad, status: run.status }).toEqual({ bad, status: 1 });
      expect(run.stderr.toString()).toContain("OVERLORD_NODE_REPLICA_HOME");
    }
    // A symlink inside the home that leads to the home's config is resolved, not trusted.
    symlinkSync(join(home, ".config"), join(home, "sneaky"));
    rmSync(join(home, "secretive.sock"), { force: true });
    joined(`OVERLORD_NODE_REPLICA_HOME=${join(home, "sneaky")}\n`);
    expect(up().status).toBe(1);
  });

  it("hands compose a replica home inside the home, and nothing else of the home reaches the node", () => {
    joined("");
    expect(up().status).toBe(0);
    const vars = Object.fromEntries(
      nodeEnv()
        .split("\n")
        .filter((l) => l.includes("="))
        .map((l) => [l.slice(0, l.indexOf("=")), l.slice(l.indexOf("=") + 1)]),
    );
    const real = realpathSync(home);
    expect(vars["OVERLORD_NODE_HOME"]).toBe(join(real, ".overlord/home"));
    const compose = composeFile();
    const seen = [...binds(compose, "node", vars), ...binds(compose, "relay-forward", vars)];
    // Every bind of a path under the home: the session folders, one token file, the upgrade directory (read-only, its
    // queue/ writable), Secretive's socket (made in the home by the test), the relay's endpoint files (read-only).
    const underHome = seen.filter((b) => b.startsWith(`${real}/`) || b.startsWith(`${home}/`));
    expect(underHome.map((b) => b.replaceAll(real, "~").replaceAll(home, "~")).sort()).toEqual(
      [
        "~/.config/overlord-mac-node/helper.token -> /etc/overlord-mac-helper.token ro",
        "~/.config/overlord-mac-node/sessions-sesame.key -> /etc/overlord-sessions-sesame.key ro",
        "~/.local/state/overlord-mac-node/upgrade -> /var/lib/overlord-node-upgrade ro",
        "~/.local/state/overlord-mac-node/upgrade/queue -> /var/lib/overlord-node-upgrade/queue",
        "~/.omp/browser-relay/endpoints -> /run/omp-browser-relay/endpoints ro",
        "~/.overlord/home -> ~/.overlord/home",
        "~/secretive.sock -> /run/secretive/socket.ssh",
      ].sort(),
    );
    for (const b of seen) {
      const [source = ""] = b.split(" -> ");
      // No source is the home, an ancestor of a Mac-side control, or the node's config, share or state directory.
      expect(source === real || source === home).toBe(false);
      for (const control of [
        ".config/overlord-mac-node",
        ".local/share/overlord-mac-node",
        "Library",
        ".ssh",
      ]) {
        expect({ b, control, covers: `${real}/${control}/`.startsWith(`${source}/`) }).toEqual({
          b,
          control,
          covers: false,
        });
      }
    }
  });

  it("writes the node's own ssh and git files from node-home/, refusing a key name that is a path", () => {
    joined("");
    const src = join(home, ".config/overlord-mac-node/node-home");
    mkdirSync(src, { recursive: true });
    writeFileSync(join(src, "known_hosts"), "github.com ssh-ed25519 AAAA\n");
    writeFileSync(join(src, "ssh-keys"), "github\nnetcup\n");
    // The fake docker keeps the tar it is fed on stdin, and the key names it is handed.
    script(
      "docker",
      `echo "$@" >>"$HOME/docker.log"; case "$*" in *"-i "*) cat >"$HOME/node-home.tar" ;; esac`,
    );
    cpSync(join(bin, "docker"), join(home, ".orbstack/bin/docker"));
    expect(up().status).toBe(0);
    const log = readFileSync(join(home, "docker.log"), "utf8");
    expect(log).toContain("sh github netcup");
    const listing = spawnSync("tar", ["-tf", join(home, "node-home.tar")]).stdout.toString();
    expect(listing).toContain("known_hosts");
    expect(listing).not.toContain("overlord-mac-node/helper.token");
    writeFileSync(join(src, "ssh-keys"), "../../.ssh/id\n");
    const bad = up();
    expect(bad.status).toBe(1);
    expect(bad.stderr.toString()).toContain("is not a key name");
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
     * $HOME/helper/<key>.{code,out} (default 0 and nothing; key the subcommand, `seal-stdin` for a seal
     * --from-stdin), its stderr `says <key>`. The nth ask answers `asks[n-1]`. What a request carries after its
     * arguments (the subcommand's stdin) goes to $HOME/helper/<key>.stdin.
     */
    function fakeHelper(
      answers: Record<string, { code?: number; out?: string }>,
      asks: string[] = [],
    ): void {
      const dir = join(home, "helper");
      mkdirSync(dir, { recursive: true });
      for (const [key, a] of Object.entries(answers)) {
        writeFileSync(join(dir, `${key}.code`), String(a.code ?? 0));
        writeFileSync(join(dir, `${key}.out`), a.out ?? "");
      }
      for (const [i, out] of asks.entries()) writeFileSync(join(dir, `ask.${i + 1}.out`), out);
      writeFileSync(
        join(share(), "overlord-mac-helper"),
        `#!/bin/bash
read -r magic; read -r token; read -r argc
[ "$magic" = overlord-mac-helper/2 ] || exit 9
[ "$token" = "$(cat "$HOME/.config/overlord-mac-node/vault.token")" ] || { printf '64\\n\\n%s\\n' "$(printf 'wrong token' | base64)"; exit 0; }
args=(); for _ in $(seq "$argc"); do read -r a; args+=("$(printf '%s' "$a" | base64 --decode)"); done
echo "\${args[*]}" >>"$HOME/helper.log"
key=\${args[0]}; [ "\${args[0]}" = seal ] && [ "\${args[2]:-}" = --from-stdin ] && key=seal-stdin
cat >"$HOME/helper/$key.stdin"
code=$(cat "$HOME/helper/$key.code" 2>/dev/null || echo 0)
out=$(cat "$HOME/helper/$key.out" 2>/dev/null)
[ "$key" = ask ] && out=$(cat "$HOME/helper/ask.$(grep -c '^ask' "$HOME/helper.log").out" 2>/dev/null)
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

    it("asks 1Password's Secret Key and password in one window, joins with the code, adds the account, seals the password, ups", () => {
      joined(OP);
      writeFileSync(join(home, "vault-unjoined"), "");
      fakeHelper({ capabilities: { out: caps(true) } }, ["A3-SECRET-KEY\nMASTER-PW"]);
      const run = setup("CODE-1");
      expect(run.status).toBe(0);
      // One window asks the Secret Key and the master password together.
      expect(helperLog()).toEqual([
        "capabilities",
        "keygen 1password",
        "ask --title Add your 1Password account --timeout 300 --message For me@x.com at team.1password.com. Overlord adds the account to its vault node, then seals the password to Touch ID. --field key:Secret Key --field password:Master password",
        "seal 1password --from-stdin",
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
      // Sealed through stdin once op took it.
      expect(readFileSync(join(home, "helper", "seal-stdin.stdin"), "utf8")).toBe("MASTER-PW");
      expect(composeUps()).toHaveLength(1);
    });

    it("the account already added, one window asks the master password alone, checked by op before sealing", () => {
      joined(OP);
      writeFileSync(join(home, "op-accounts"), '[{"url":"team.1password.com"}]');
      fakeHelper({ capabilities: { out: caps(true) } }, ["MASTER-PW"]);
      expect(setup().status).toBe(0);
      expect(helperLog().slice(2)).toEqual([
        "ask --title Seal your 1Password master password --timeout 300 --message For me@x.com at team.1password.com. This Mac's Secure Enclave seals it; reading it back takes Touch ID. --field password:Master password",
        "seal 1password --from-stdin",
      ]);
      expect(readFileSync(join(home, "helper", "seal-stdin.stdin"), "utf8")).toBe("MASTER-PW");
      expect(readFileSync(join(home, "op-signin-stdin"), "utf8")).toBe("MASTER-PW");
    });

    it("seals nothing when the typed master password does not sign in", () => {
      joined(OP);
      writeFileSync(join(home, "op-accounts"), '[{"url":"team.1password.com"}]');
      writeFileSync(join(home, "op-wrong"), "");
      fakeHelper({ capabilities: { out: caps(true) } }, ["TYPO-PW"]);
      const run = setup();
      expect(run.status).toBe(1);
      expect(run.stderr.toString()).toContain("does not sign in");
      expect(helperLog()).not.toContain("seal 1password --from-stdin");
    });

    it("a cancelled window stops setup, adding and sealing nothing", () => {
      joined(OP);
      fakeHelper({
        capabilities: { out: caps(true) },
        ask: { code: 1 },
      });
      const run = setup();
      expect(run.status).toBe(1);
      expect(helperLog()).not.toContain("seal 1password --from-stdin");
      expect(dockerLog()).not.toContain("account add");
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

    it("Bitwarden: a two-step demand is answered from a second window, the code the only secret on a command line", () => {
      joined(BW);
      writeFileSync(join(home, "bw-says"), "Two-step login code required. Use --code.\n");
      fakeHelper({ capabilities: { out: caps(true) } }, ["MASTER-PW", "123456"]);
      expect(setup().status).toBe(0);
      expect(helperLog().filter((l) => l.startsWith("ask"))).toEqual([
        "ask --title Log in to Bitwarden --timeout 300 --message For me@x.com. Overlord logs its vault node in, then seals the password to Touch ID. --field password:Master password",
        "ask --title Log in to Bitwarden --timeout 300 --message For me@x.com: Bitwarden asks for your two-step code. --field code:Two-step code",
      ]);
      const login = readFileSync(join(home, "bw-code-login"), "utf8");
      expect(login).toContain(
        "login me@x.com --passwordenv OVERLORD_BW_PASSWORD --method 0 --code 123456 --raw",
      );
      expect(dockerLog()).not.toContain("MASTER-PW");
    });

    it("Bitwarden: a refused login stops with bw's words, asking no code", () => {
      joined(BW);
      writeFileSync(join(home, "bw-says"), "Username or password is incorrect.\n");
      fakeHelper({ capabilities: { out: caps(true) } }, ["WRONG-PW"]);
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

  it("pins no image the release key did not sign, so the follow job can apply nothing else", () => {
    configured();
    const reg = "123456789012.dkr.ecr.eu-west-3.amazonaws.com";
    put(
      join(home, ".local/bin"),
      "sesame",
      `case "$1" in aws) echo "AWS_ACCESS_KEY_ID=a AWS_SECRET_ACCESS_KEY=b AWS_SESSION_TOKEN=c" ;; *) echo pw ;; esac`,
    );
    put(
      join(home, ".orbstack/bin"),
      "curl",
      `cat >/dev/null; echo '<Account>123456789012</Account>'`,
    );
    put(
      join(home, ".orbstack/bin"),
      "docker",
      `case "$1 $2" in "image inspect") echo "${reg}/overlord-server@sha256:aa" ;; login*) cat >/dev/null ;; esac`,
    );
    put(join(home, ".orbstack/bin"), "cosign", `echo "$@" >>"$HOME/cosign.log"; exit 1`);
    const run = pull();
    expect(run.status).toBe(1);
    expect(run.stderr.toString()).toContain("is not signed by");
    expect(readFileSync(join(home, "cosign.log"), "utf8")).toContain(
      `verify --key ${join(home, ".config/overlord-mac-node/cosign.pub")}`,
    );
    expect(existsSync(join(home, ".local/share/overlord-mac-node/images.env"))).toBe(false);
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
