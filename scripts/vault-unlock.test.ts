// `bun test scripts/vault-unlock.test.ts`: the central vault node's SSH unlock (design art-kteplztg §3c, F2).
// docker/server/overlord-vault-unlock, the forced command of the host login overlord-vault, driven through a real
// pseudo-terminal (python3's pty) against a fake vault node on a Unix socket: it runs no command the SSH client asks for,
// needs a terminal, sends the one JSON line the node reads, and never shows the password. Then the stack's compose.yml:
// no service but the vault node and setup mounts the vault's state or socket, so overlordd's uid never reaches them.
import { afterEach, beforeEach, describe, expect, test as it } from "bun:test";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";

const CLIENT = join(import.meta.dir, "../docker/server/overlord-vault-unlock");
const COMPOSE = join(import.meta.dir, "../docker/server/compose.yml");
const PASSWORD = "correct horse battery staple";

let home = "";
let sock = "";
let received: string[] = [];
let reply = "";
let server: { stop: (closeActive?: boolean) => void } | null = null;

beforeEach(() => {
  // A Unix socket path holds 108 bytes: /tmp, not a long $TMPDIR.
  home = mkdtempSync(join("/tmp", "vut-"));
  sock = join(home, "unlock.sock");
  received = [];
  reply = `${JSON.stringify({ ok: true, until: 1_900_000_000 })}\n`;
  server = Bun.listen({
    unix: sock,
    socket: {
      data(socket, data) {
        received.push(data.toString());
        if (data.toString().endsWith("\n")) {
          socket.write(reply);
          socket.end();
        }
      },
    },
  });
});

afterEach(() => {
  server?.stop(true);
  rmSync(home, { force: true, recursive: true });
});

// The client in a pty: each answer is typed once its prompt (a regex) shows; prints everything the terminal showed.
const DRIVER = `
import os, pty, re, sys, json, select, time
argv, answers = json.loads(sys.argv[1]), json.loads(sys.argv[2])
pid, fd = pty.fork()
if pid == 0:
    os.execv(argv[0], argv)
out, deadline = b"", time.time() + 20
while time.time() < deadline:
    r, _, _ = select.select([fd], [], [], 0.2)
    if r:
        try:
            chunk = os.read(fd, 4096)
        except OSError:
            break
        if not chunk:
            break
        out += chunk
    if answers and re.search(answers[0][0].encode(), out):
        os.write(fd, answers.pop(0)[1].encode() + b"\\n")
_, status = os.waitpid(pid, 0)
sys.stdout.write(out.decode(errors="replace"))
sys.exit(os.waitstatus_to_exitcode(status))
`;

// Async: the fake node answers on this process's event loop, which a spawnSync would block.
async function inPty(answers: [string, string][], env: Record<string, string> = {}) {
  const child = Bun.spawn(
    ["python3", "-c", DRIVER, JSON.stringify([CLIENT, "--socket", sock]), JSON.stringify(answers)],
    {
      env: { PATH: process.env["PATH"] ?? "/usr/bin:/bin", ...env },
      stderr: "pipe",
      stdout: "pipe",
    },
  );
  const [out, err, code] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  return { code, out: out + err };
}

const ANSWERS: [string, string][] = [
  ["Vault: ", "2"],
  ["How long", "1.5"],
  ["master password", PASSWORD],
];

describe("overlord-vault-unlock", () => {
  it("sends the node one JSON line with the vault, the duration and the password, and says until when", async () => {
    const { code, out } = await inPty(ANSWERS);
    expect(code).toBe(0);
    expect(received.join("")).toBe(
      `${JSON.stringify({ provider: "bitwarden", duration_s: 5400, password: PASSWORD })}\n`,
    );
    expect(out).toContain("bitwarden unlocked until ");
    expect(out).not.toContain(PASSWORD);
  });

  it("runs no command the SSH client asked for, and never reaches the node then", async () => {
    for (const asked of ["id", "sh -c 'cat /etc/shadow'", "internal-sftp", "scp -t /tmp"]) {
      const { code, out } = await inPty(ANSWERS, { SSH_ORIGINAL_COMMAND: asked });
      expect(code).toBe(2);
      expect(out).toContain("runs no command");
      expect(out).not.toContain("Vault: ");
    }
    expect(received).toEqual([]);
  });

  it("refuses to read the password without a terminal", () => {
    const run = spawnSync(CLIENT, ["--socket", sock], {
      encoding: "utf8",
      input: `1\n1\n${PASSWORD}\n`,
    });
    expect(run.status).toBe(2);
    expect(run.stderr).toContain("needs a terminal");
    expect(received).toEqual([]);
  });

  it("takes no argument but its socket: a forced command line cannot be bent into another use", () => {
    const run = spawnSync(CLIENT, ["--socket", sock, "extra"], { encoding: "utf8" });
    expect(run.status).toBe(2);
    expect(run.stderr).toContain("usage");
  });
});

describe("overlord-vault-unlock, its prompts and the node's answers", () => {
  it("asks again for a duration outside 0.5 to 6 hours, and sends none outside it", async () => {
    const { code } = await inPty([
      ["Vault: ", "1"],
      ["How long", "7"],
      ["outside", "0.5"],
      ["master password", PASSWORD],
    ]);
    expect(code).toBe(0);
    expect(JSON.parse(received.join(""))).toMatchObject({
      provider: "1password",
      duration_s: 1800,
    });
  });

  it("reports the node's refusal with its code and exits 1", async () => {
    reply = `${JSON.stringify({ ok: false, error: "sign_in_failed", message: "wrong password" })}\n`;
    const { code, out } = await inPty(ANSWERS);
    expect(code).toBe(1);
    expect(out).toContain("not unlocked: sign_in_failed: wrong password");
    expect(out).not.toContain(PASSWORD);
  });

  it("says the node is not running when its socket is missing", async () => {
    server?.stop(true);
    server = null;
    rmSync(sock, { force: true });
    const { code, out } = await inPty(ANSWERS);
    expect(code).toBe(1);
    expect(out).toContain("the central vault node is not running");
  });
});

function mountSources(volumes: (string | { source?: string })[] | undefined): string[] {
  return (volumes ?? []).map((v) =>
    typeof v === "string" ? (v.split(":")[0] ?? "") : (v.source ?? ""),
  );
}

describe("the stack's compose.yml", () => {
  interface Service {
    volumes?: (string | { source?: string })[];
    profiles?: string[];
    command?: string[];
  }
  const compose = Bun.YAML.parse(readFileSync(COMPOSE, "utf8")) as {
    services: Record<string, Service>;
  };
  const vault = compose.services["vault"];

  it("mounts the vault's state and socket in the vault node and setup only, never in overlordd's", () => {
    const reaching = Object.entries(compose.services)
      .filter(([, service]) =>
        mountSources(service.volumes).some((source) => source.includes("overlord-vault")),
      )
      .map(([name]) => name)
      .toSorted((a, b) => a.localeCompare(b));
    expect(reaching).toEqual(["setup", "vault"]);
    expect(mountSources(vault?.volumes).toSorted((a, b) => a.localeCompare(b))).toEqual([
      "/run/overlord-vault",
      "/var/lib/overlord-vault",
    ]);
  });

  it("runs the vault node only under the vault profile", () => {
    expect(vault?.profiles).toEqual(["vault"]);
    expect(vault?.command).toEqual([
      "vault",
      "--node",
      "${OVERLORD_VAULT_CENTRAL:-http://127.0.0.1:7380}",
      "--vault-only",
      "--vault-unlock-socket",
      "/run/overlord-vault/unlock.sock",
    ]);
  });
});
