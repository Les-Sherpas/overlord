// `bun test scripts/overlord-stack.test.ts`: docker/server/overlord-stack's `mimic-login`, against a fake Mimic hub
// (Bun.serve) that answers its network router as proxyd's does: `/control/oauth/start`, `/control/oauth/finish` and
// `/v1/models` (503 "the hub has no account connected" until an account is added), each behind overlordd's instance key.
// `id` is stubbed to say root; the stack's files live in a temporary directory.
import { afterEach, beforeEach, expect, test as it } from "bun:test";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const STACK = join(import.meta.dir, "../docker/server/overlord-stack");
const KEY = "sk-hub-test-key";
const AUTHORIZE = "https://claude.example/oauth/authorize?state=s1";

interface Hub {
  readonly url: string;
  readonly calls: { method: string; path: string; auth: string | null; body: string }[];
  accounts: number;
  refuseCode: boolean;
  stop: () => void;
}

let home = "";
let hub: Hub;

function startHub(): Hub {
  const state: Omit<Hub, "url" | "stop"> = { accounts: 0, calls: [], refuseCode: false };
  const json = (status: number, body: unknown) => Response.json(body, { status });
  const server = Bun.serve({
    async fetch(request) {
      const path = new URL(request.url).pathname;
      const auth = request.headers.get("authorization");
      const body = await request.text();
      state.calls.push({ auth, body, method: request.method, path });
      if (auth !== `Bearer ${KEY}`) {
        return json(401, { error: "unknown instance key" });
      }
      if (request.method === "POST" && path === "/control/oauth/start") {
        return json(200, { url: AUTHORIZE });
      }
      if (request.method === "POST" && path === "/control/oauth/finish") {
        const parsed: unknown = JSON.parse(body);
        const code =
          typeof parsed === "object" && parsed !== null && "code" in parsed ? parsed.code : null;
        if (state.refuseCode || code !== "abc#s1") {
          return json(400, { error: "the code does not match the sign-in" });
        }
        state.accounts += 1;
        return json(200, { added: "acct-1" });
      }
      if (request.method === "GET" && path === "/v1/models") {
        return state.accounts === 0
          ? json(503, {
              error: { message: "the hub has no account connected", type: "api_error" },
              type: "error",
            })
          : json(200, { data: [{ id: "auto" }, { id: "claude-opus-5-5" }] });
      }
      return json(404, { error: "no route" });
    },
    hostname: "127.0.0.1",
    port: 0,
  });
  return Object.assign(state, {
    stop: () => server.stop(true),
    url: `http://127.0.0.1:${server.port}`,
  });
}

beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), "overlord-stack-test-"));
  for (const d of ["stack", "state", "bin"]) {
    mkdirSync(join(home, d));
  }
  writeFileSync(join(home, "stack/host.env"), "OVERLORD_OWNER=anna\n");
  writeFileSync(join(home, "state/mimic-key"), KEY);
  writeFileSync(join(home, "bin/id"), "#!/bin/sh\necho 0\n");
  chmodSync(join(home, "bin/id"), 0o755);
  hub = startHub();
});

afterEach(() => {
  hub.stop();
  rmSync(home, { force: true, recursive: true });
});

/** `overlord-stack <args>` with `input` on its stdin (a pipe, never a terminal). */
async function stack(args: readonly string[], input = "", extra: Record<string, string> = {}) {
  const env = {
    ...extra,
    OVERLORD_STACK_DIR: join(home, "stack"),
    OVERLORD_STACK_HUB_URL: hub.url,
    OVERLORD_STACK_STATE: join(home, "state"),
    OVERLORD_STACK_UNITS: join(home, "units"),
    OVERLORD_STACK_UPGRADE_DIR: join(home, "upgrade"),
    PATH: `${join(home, "bin")}:/usr/bin:/bin`,
  };
  // Async: the fake hub answers on this process's event loop, which a sync spawn would block.
  const run = Bun.spawn(["bash", STACK, ...args], {
    env,
    stdin: new Blob([input]),
    stderr: "pipe",
    stdout: "pipe",
  });
  const [stdout, stderr, code] = await Promise.all([
    new Response(run.stdout).text(),
    new Response(run.stderr).text(),
    run.exited,
  ]);
  return { code, stderr, stdout };
}

/** The stubs `up` needs: `docker` (no engine here), and `curl` for its own /healthz probe (`up` waits for it). */
function stubUp(): void {
  writeFileSync(join(home, "bin/docker"), "#!/bin/sh\nexit 0\n");
  chmodSync(join(home, "bin/docker"), 0o755);
  writeFileSync(
    join(home, "bin/curl"),
    `#!/bin/bash\nfor a in "$@"; do [ "$a" = http://127.0.0.1:7380/healthz ] && exit 0; done\nexec /usr/bin/curl "$@"\n`,
  );
  chmodSync(join(home, "bin/curl"), 0o755);
  writeFileSync(
    join(home, "stack/images.env"),
    "OVERLORD_SERVER_IMAGE=x\nOVERLORD_CHROME_IMAGE=\n",
  );
  stubInstallAndSystemctl();
}

/** The stubs `pull` needs: the broker, STS, a docker that logs in under $DOCKER_CONFIG (root's home otherwise, as the real one), and a cosign that, like the real one, reads credentials only from $DOCKER_CONFIG or $HOME/.docker. */
function stubPull(): Record<string, string> {
  const digest = `sha256:${"a".repeat(64)}`;
  const registry = "123456789012.dkr.ecr.eu-west-3.amazonaws.com";
  const stub = (name: string, body: string) => {
    writeFileSync(join(home, "bin", name), `#!/bin/bash\n${body}\n`);
    chmodSync(join(home, "bin", name), 0o755);
  };
  mkdirSync(join(home, "fake-root"));
  writeFileSync(join(home, "image-file"), "from the image\n");
  stub(
    "sesame",
    'case $1 in aws) echo "export AWS_ACCESS_KEY_ID=a AWS_SECRET_ACCESS_KEY=b AWS_SESSION_TOKEN=c";; *) echo pw;; esac',
  );
  stub("curl", "cat >/dev/null; echo '<Account>123456789012</Account>'");
  stub(
    "docker",
    `case $1 in
  login) cat >/dev/null; d=\${DOCKER_CONFIG:-${join(home, "fake-root")}}; mkdir -p "$d"; echo '{"auths":{}}' >"$d/config.json" ;;
  image) echo "${registry}/overlord-server@${digest}" ;;
  create) echo id ;;
  cp) tar -c -f - -C ${home} image-file ;;
esac`,
  );
  stub(
    "cosign",
    `[ -f "\${DOCKER_CONFIG:-\${HOME:-/nonexistent}/.docker}/config.json" ] || { echo "Error: GET https://${registry}/v2/overlord-server/manifests/sha256-x.sig: unexpected status code 401 Unauthorized" >&2; exit 1; }`,
  );
  writeFileSync(
    join(home, "stack/host.env"),
    "OVERLORD_OWNER=anna\nSESAME_AUTH=x\nSESAME_ECR_ROLE=ecr-pull-overlord\n",
  );
  return {
    OVERLORD_STACK_DOCKER_CONFIG: join(home, "docker-config"),
    OVERLORD_STACK_SELF: join(home, "self"),
  };
}

it("`pull` verifies the signature with the credentials its own docker login wrote, with no $HOME as under systemd", async () => {
  const run = await stack(["pull", "v12.2.0"], "", stubPull());
  expect(run.stderr).toBe("");
  expect(run.code).toBe(0);
  expect(run.stdout).toContain(
    `images: 123456789012.dkr.ecr.eu-west-3.amazonaws.com/overlord-server@sha256:${"a".repeat(64)}\n`,
  );
});

it("`up` ends by saying the hub has no Claude account and what connects one", async () => {
  stubUp();
  const run = await stack(["up"]);
  expect(run.code).toBe(0);
  expect(run.stderr).toBe("");
  expect(run.stdout).toContain(
    "overlord-stack: the hub has no Claude account connected: `overlord-stack mimic-login`, or Settings › Models in the web app\n",
  );
});

it("`up` ends by saying how many models the hub serves", async () => {
  stubUp();
  hub.accounts = 1;
  const run = await stack(["up"]);
  expect(run.code).toBe(0);
  expect(run.stdout).toContain("overlord-stack: the hub serves 2 models\n");
});

it("prints the sign-in link, finishes with the code read from stdin, and waits for the hub to serve models", async () => {
  const run = await stack(["mimic-login"], "abc#s1\n");
  expect(run.stderr).toBe("");
  expect(run.code).toBe(0);
  expect(run.stdout).toContain(`\n${AUTHORIZE}\n`);
  expect(run.stdout).toContain("overlord-stack: the hub took the account\n");
  expect(run.stdout).toContain("overlord-stack: the hub serves 2 models");
  expect(hub.calls.map((c) => `${c.method} ${c.path}`)).toEqual([
    "POST /control/oauth/start",
    "POST /control/oauth/finish",
    "GET /v1/models",
  ]);
  expect(hub.calls.every((c) => c.auth === `Bearer ${KEY}`)).toBe(true);
  expect(JSON.parse(hub.calls[1]?.body ?? "")).toEqual({ code: "abc#s1" });
});

it("finishes a sign-in already started with the code as its argument, without starting another", async () => {
  const run = await stack(["mimic-login", "abc#s1"]);
  expect(run.code).toBe(0);
  expect(hub.calls.map((c) => c.path)).toEqual(["/control/oauth/finish", "/v1/models"]);
});

it("with no code on stdin, says how to finish later and changes nothing", async () => {
  const run = await stack(["mimic-login"]);
  expect(run.code).toBe(0);
  expect(run.stdout).toContain("finish with `overlord-stack mimic-login '<code>#<state>'`");
  expect(hub.calls.map((c) => c.path)).toEqual(["/control/oauth/start"]);
  expect(hub.accounts).toBe(0);
});

it("reads a hub key filed with a trailing newline as the same key", async () => {
  // The hub's key file may end its line: the header curl reads must not carry that newline.
  writeFileSync(join(home, "state/mimic-key"), `${KEY}\n`);
  const run = await stack(["mimic-login", "abc#s1"]);
  expect(run.code).toBe(0);
  expect(hub.calls.every((c) => c.auth === `Bearer ${KEY}`)).toBe(true);
});

it("refuses a code without its #state before asking the hub", async () => {
  const run = await stack(["mimic-login", "abc"]);
  expect(run.code).toBe(1);
  expect(run.stderr).toContain("the code is <code>#<state>");
  expect(hub.calls).toEqual([]);
});

it("says the hub's refusal of the code, in its own words", async () => {
  hub.refuseCode = true;
  const run = await stack(["mimic-login", "abc#s1"]);
  expect(run.code).toBe(1);
  expect(run.stderr).toBe(
    "overlord-stack: the hub refused the code (400): the code does not match the sign-in\n",
  );
});

it("without overlordd's hub key, names `keys` and asks nothing", async () => {
  rmSync(join(home, "state/mimic-key"));
  const run = await stack(["mimic-login"]);
  expect(run.code).toBe(1);
  expect(run.stderr).toContain("`overlord-stack keys` mints it");
  expect(hub.calls).toEqual([]);
});

it("never puts the hub key on a command line", async () => {
  // curl reads the header from its stdin config: a stub that records its argv shows the key is not in it.
  writeFileSync(
    join(home, "bin/curl"),
    `#!/bin/bash\necho "$@" >>"${join(home, "curl-argv")}"\nexec /usr/bin/curl "$@"\n`,
  );
  chmodSync(join(home, "bin/curl"), 0o755);
  const run = await stack(["mimic-login", "abc#s1"]);
  expect(run.code).toBe(0);
  const argv = spawnSync("cat", [join(home, "curl-argv")]).stdout.toString();
  expect(argv).toContain("/control/oauth/finish");
  expect(argv).not.toContain(KEY);
});

/** `install -d [-o u] [-g g] [-m m] <dir>`, owners recorded instead of set (the test does not run as root). */
function stubInstallAndSystemctl(): void {
  writeFileSync(
    join(home, "bin/install"),
    `#!/bin/bash\necho "install $*" >>"${join(home, "calls")}"\nfor a; do d=$a; done\nmkdir -p "$d"\n`,
  );
  writeFileSync(
    join(home, "bin/systemctl"),
    `#!/bin/sh\necho "systemctl $*" >>"${join(home, "calls")}"\n`,
  );
  chmodSync(join(home, "bin/install"), 0o755);
  chmodSync(join(home, "bin/systemctl"), 0o755);
  mkdirSync(join(home, "units"));
}

function calls(): string {
  try {
    return readFileSync(join(home, "calls"), "utf8");
  } catch {
    return "";
  }
}

it("`up` gives overlordd the Upgrade now queue and enables the host unit that follows it, reloading systemd once", async () => {
  stubUp();
  hub.accounts = 1;
  expect((await stack(["up"])).code).toBe(0);
  expect(calls()).toContain(`install -d -o 1000 -g 1000 -m 0755 ${join(home, "upgrade/queue")}\n`);
  expect(calls()).toContain("systemctl daemon-reload\n");
  expect(calls()).toContain("systemctl enable --now --quiet overlord-stack-follow.path\n");
  const path = readFileSync(join(home, "units/overlord-stack-follow.path"), "utf8");
  expect(path).toContain(`PathExists=${join(home, "upgrade/queue/request")}\n`);
  const service = readFileSync(join(home, "units/overlord-stack-follow.service"), "utf8");
  expect(service).toContain("ExecStart=/usr/local/sbin/overlord-stack follow\n");
  writeFileSync(join(home, "calls"), "");
  expect((await stack(["up"])).code).toBe(0);
  expect(calls()).not.toContain("daemon-reload");
});

it("`keys` files the key proxyd 1.16 mints (`sk-ant-oat01-…`), as it filed `sk-hub-…`", async () => {
  rmSync(join(home, "state/mimic-key"));
  const minted = `sk-ant-oat01-${"A1b2_-".repeat(16).slice(0, 95)}`;
  writeFileSync(
    join(home, "bin/docker"),
    `#!/bin/bash\ncase "$*" in *"instance list"*) ;; *"instance add"*) echo "${minted}" ;; esac\n`,
  );
  writeFileSync(join(home, "bin/install"), `#!/bin/bash\nfor a; do d=$a; done\n: >"$d"\n`);
  for (const f of ["docker", "install"]) {
    chmodSync(join(home, "bin", f), 0o755);
  }
  const run = await stack(["keys"]);
  expect(run.code).toBe(0);
  expect(readFileSync(join(home, "state/mimic-key"), "utf8")).toBe(minted);
  expect(run.stdout + run.stderr).not.toContain(minted);
});
