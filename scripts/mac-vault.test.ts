// `bun test scripts/mac-vault.test.ts`: the vault's subcommands of the Mac helper (docker/server/mac-node/overlord-mac-vault),
// each subcommand's contract (arguments, exit codes, stdout, files) against fakes: the compiled Swift helper
// (OVERLORD_MAC_HELPER_BIN: ask, biometry-state), `age` and `age-plugin-se`. PATH holds only the
// fakes and the system tools the script uses, so a test removes `age` by not writing its fake.
import { afterEach, beforeEach, describe, expect, test as it } from "bun:test";
import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { platform, tmpdir } from "node:os";
import { join } from "node:path";

const VAULT = join(import.meta.dir, "../docker/server/mac-node/overlord-mac-vault");
const TOOLS = [
  "bash",
  "base64",
  "cat",
  "chmod",
  "cut",
  "env",
  "grep",
  "ln",
  "mkdir",
  "mktemp",
  "mv",
  "pgrep",
  "rm",
  "sed",
  "sh",
  "sleep",
  "tr",
  ...(platform() === "darwin" ? [] : ["flock"]),
];

let home = "";
let fakes = "";
let dir = "";
let helper = "";

beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), "mac-vault-test-"));
  fakes = join(home, "fakes");
  dir = join(home, "vault");
  const tools = join(home, "tools");
  mkdirSync(fakes);
  mkdirSync(tools);
  for (const tool of TOOLS) {
    const path = Bun.which(tool);
    if (!path) {
      throw new Error(`the test needs ${tool} on PATH`);
    }
    symlinkSync(path, join(tools, tool));
  }
  // The compiled Swift helper: each call logged to $HOME/helper.log.
  helper = join(home, "helper");
  writeFileSync(
    helper,
    `#!/bin/bash
echo "$*" >>"$HOME/helper.log"
case $1 in
  biometry-state)
    if [ -n "\${FAKE_BIO_FAIL:-}" ]; then echo "unavailable: Touch ID has no enrolled finger" >&2; exit 4; fi
    printf '%s' "\${FAKE_BIO:-state-A}" ;;
  ask)
    [ -n "\${FAKE_ASK_EXIT:-}" ] && { echo cancelled >&2; exit "$FAKE_ASK_EXIT"; }
    printf '%s' "\${FAKE_ASK_OUT-typed pw}" ;;
  *) exit 64 ;;
esac
`,
  );
  chmodSync(helper, 0o755);
  if (platform() === "darwin") {
    // At the macOS 14 support floor the system does not offer lockf's inherited-fd mode.
    fake("lockf", 'echo "lockf: expected a file and a command" >&2; exit 64');
  }
  // age-plugin-se: keygen writes an identity naming its access control, prints the recipient (a pq one with --pq).
  fake(
    "age-plugin-se",
    `echo "$*" >>"$HOME/plugin.log"
[ "$1" = keygen ] || exit 1
shift; out=; ac=; pq=
while [ $# -gt 0 ]; do
  case $1 in -o) out=$2; shift ;; --access-control=*) ac=\${1#*=} ;; --pq) pq=1 ;; esac
  shift
done
if [ -n "$pq" ] && [ -n "\${FAKE_NO_PQ:-}" ]; then echo "age-plugin-se: error: This OS does not support post-quantum"; exit 255; fi
r=age1se1fake; [ -n "$pq" ] && r=age1tag1pqfake
if [ "$ac" = current-biometry ] && [ -n "\${FAKE_BLOCK_RECIPIENT_RECORD:-}" ]; then
  mkdir "\${out%identity.new}recipient.new" || exit 1
fi
printf '# access control: %s\\nAGE-PLUGIN-SE-1FAKE\\n' "$ac" >"$out"
echo "Public key: $r"`,
  );
  // age: -r R [-o F] seals stdin as "sealed:R:" and its base64; -d -i I F opens it (FAKE_AGE_ERR and FAKE_AGE_SLEEP
  // stand in for the plugin's failures and a sheet nobody answers).
  fake(
    "age",
    `echo "$1" >>"$HOME/age.log"
if [ "$1" = -r ]; then
  set -o pipefail
  data=$(base64 | tr -d '\\n') || exit $?
  if [ "\${3:-}" = -o ]; then printf 'sealed:%s:%s' "$2" "$data" >"$4"; else printf 'sealed:%s:%s' "$2" "$data"; fi
  exit $?
fi
[ -n "\${FAKE_AGE_SLEEP:-}" ] && { sleep "$FAKE_AGE_SLEEP"; echo "$$" >"$HOME/age.survived"; }
[ -n "\${FAKE_AGE_ERR:-}" ] && { echo "$FAKE_AGE_ERR" >&2; exit 1; }
[ -s "$3" ] || { echo "age: error: no identity" >&2; exit 1; }
sed 's/^sealed:[^:]*://' "$4" | base64 -d`,
  );
});

afterEach(() => {
  rmSync(home, { force: true, recursive: true });
});

function fake(name: string, body: string): void {
  writeFileSync(join(fakes, name), `#!/bin/bash\n${body}\n`);
  chmodSync(join(fakes, name), 0o755);
}

function vault(args: readonly string[], extra: Record<string, string> = {}, stdin = "") {
  const run = spawnSync(join(home, "tools/bash"), [VAULT, ...args], {
    env: {
      HOME: home,
      OVERLORD_MAC_HELPER_BIN: helper,
      OVERLORD_MAC_VAULT_DIR: dir,
      PATH: `${fakes}:${join(home, "tools")}`,
      TMPDIR: home,
      ...extra,
    },
    input: stdin,
    timeout: 20_000,
  });
  return { code: run.status, stderr: run.stderr.toString(), stdout: run.stdout.toString() };
}

function lines(name: string): string[] {
  return existsSync(join(home, name))
    ? readFileSync(join(home, name), "utf8").trim().split("\n")
    : [];
}

/** A provider keygen'd while the fingers were `state` and sealed with `password`. */
function sealed(p: string, password: string, state = "state-A"): void {
  const keygen = vault(["keygen", p], { FAKE_BIO: state });
  if (keygen.code !== 0) {
    throw new Error(`fake keygen exited ${keygen.code}: ${keygen.stderr}`);
  }
  const seal = vault(["seal", p, "--from-stdin"], {}, password);
  if (seal.code !== 0) {
    throw new Error(`fake seal exited ${seal.code}: ${seal.stderr}`);
  }
}

describe("capabilities", () => {
  it("reports the tools, Touch ID, post-quantum and each provider's identity, sealed file and rekey", () => {
    sealed("1password", "pw");
    const r = vault(["capabilities"]);
    expect(r.code).toBe(0);
    expect(JSON.parse(r.stdout)).toEqual({
      age: true,
      biometric: true,
      create: true,
      host_exec: "never-ask",
      plugin: true,
      pq: true,
      providers: {
        "1password": { identity: true, rekey: false, sealed: true },
        bitwarden: { identity: false, rekey: false, sealed: false },
      },
    });
  });

  it("is not biometric without an enrolled finger, nor without age, and reports no rekey it cannot tell", () => {
    sealed("1password", "pw");
    const noFinger = JSON.parse(vault(["capabilities"], { FAKE_BIO_FAIL: "1" }).stdout);
    expect(noFinger.biometric).toBe(false);
    expect(noFinger.providers["1password"].rekey).toBe(false);
    rmSync(join(fakes, "age"));
    const noAge = JSON.parse(vault(["capabilities"]).stdout);
    expect([noAge.age, noAge.biometric, noAge.pq]).toEqual([false, false, false]);
  });

  it("says rekey once the fingers changed since keygen", () => {
    sealed("bitwarden", "pw", "state-A");
    const r = JSON.parse(vault(["capabilities"], { FAKE_BIO: "state-B" }).stdout);
    expect(r.providers.bitwarden).toEqual({ identity: true, rekey: true, sealed: true });
  });

  it("says no post-quantum where age-plugin-se cannot make the key", () => {
    expect(JSON.parse(vault(["capabilities"], { FAKE_NO_PQ: "1" }).stdout).pq).toBe(false);
  });
});

const PREVIOUS_VAULT = [
  ["recipient", "previous-recipient\n"],
  ["biometry", "previous-biometry\n"],
  ["identity", "previous-identity\n"],
  ["age", "previous-sealed-bytes\n"],
] as const;

function writePreviousVault(): void {
  mkdirSync(dir);
  for (const [file, bytes] of PREVIOUS_VAULT) {
    writeFileSync(join(dir, `1password.${file}`), bytes);
  }
}

it("rejects capabilities while an existing provider is locked without losing its records", () => {
  writePreviousVault();
  rmSync(join(fakes, "age-plugin-se"));
  fake(
    "age",
    `"$HOME/tools/bash" "$VAULT_UNDER_TEST" capabilities 9>&- >"$HOME/caps.out" 2>"$HOME/caps.err"
echo "$?" >"$HOME/caps.status"
echo "synthetic seal failure" >&2
exit 1`,
  );

  const failed = vault(["seal", "1password", "--from-stdin"], { VAULT_UNDER_TEST: VAULT }, "pw");
  expect(failed.code).toBe(6);
  expect(failed.stderr).toContain("synthetic seal failure");
  expect(lines("caps.status")).toEqual(["75"]);
  expect(readFileSync(join(home, "caps.out"), "utf8")).toBe("");
  expect(lines("caps.err")).toContain("failed: another vault operation for 1password is running");

  const released = vault(["capabilities"], { FAKE_BIO: "previous-biometry" });
  expect(released.code).toBe(0);
  expect(JSON.parse(released.stdout).providers).toEqual({
    "1password": { identity: true, sealed: true, rekey: false },
    bitwarden: { identity: false, sealed: false, rekey: false },
  });
  for (const [file, bytes] of PREVIOUS_VAULT) {
    expect(readFileSync(join(dir, `1password.${file}`), "utf8")).toBe(bytes);
  }
});

describe("failed keygen", () => {
  beforeEach(writePreviousVault);

  it.each(["record write", "identity rename", "sealed-file removal"])(
    "reports a failed %s without losing the previous vault",
    (failure) => {
      fake(
        "mv",
        `if [ "$3" = "$OVERLORD_MAC_VAULT_DIR/1password.identity" ] &&
  [[ "$2" = *identity.new ]] &&
  [ "$FAILURE" = "identity rename" ]; then
  echo "mock identity rename failure" >&2
  exit 1
fi
exec "$HOME/tools/mv" "$@"`,
      );
      fake(
        "rm",
        `if [ "$2" = "$OVERLORD_MAC_VAULT_DIR/1password.age" ] &&
  [ "$FAILURE" = "sealed-file removal" ]; then
  echo "mock sealed-file removal failure" >&2
  exit 1
fi
exec "$HOME/tools/rm" "$@"`,
      );
      const result = vault(["keygen", "1password"], {
        FAKE_BLOCK_RECIPIENT_RECORD: failure === "record write" ? "1" : "",
        FAILURE: failure,
      });
      expect(result.code).toBe(6);
      expect(result.stdout).toBe("");
      expect(result.stderr).toContain("failed:");
      for (const [file, bytes] of PREVIOUS_VAULT) {
        expect(readFileSync(join(dir, `1password.${file}`), "utf8")).toBe(bytes);
      }
    },
  );

  it("reports where to recover old records if the filesystem also refuses rollback", () => {
    fake(
      "mv",
      `case "$3" in
  "$OVERLORD_MAC_VAULT_DIR/1password.identity") exit 1 ;;
  "$OVERLORD_MAC_VAULT_DIR/1password.recipient")
    if [[ "$2" = */restore ]]; then exit 1; fi ;;
esac
exec "$HOME/tools/mv" "$@"`,
    );
    const result = vault(["keygen", "1password"]);
    expect(result.code).toBe(6);
    expect(result.stdout).toBe("");
    const recovery = result.stderr.split("recovery directory: ")[1]?.split("\n")[0];
    if (!recovery) {
      throw new Error(`no recovery directory in: ${result.stderr}`);
    }
    expect(readFileSync(join(recovery, "recipient"), "utf8")).toBe("previous-recipient\n");
    expect(readFileSync(join(dir, "1password.identity"), "utf8")).toBe("previous-identity\n");
    expect(readFileSync(join(dir, "1password.age"), "utf8")).toBe("previous-sealed-bytes\n");
  });
});

it("isolates a faulting rotation from other commands for the same provider", () => {
  writePreviousVault();
  fake(
    "mv",
    `if [ "\${FAULTING:-}" = yes ] && [[ "$2" = */biometry.new ]]; then
  # The pending rotation has published its recipient, but not its identity.
  FAULTING= "$HOME/tools/bash" "$VAULT_UNDER_TEST" keygen 1password 9>&-; echo "$?" >>"$HOME/overlap.log"
  printf 'new password' | "$HOME/tools/bash" "$VAULT_UNDER_TEST" seal 1password --from-stdin 9>&-
  echo "$?" >>"$HOME/overlap.log"
  "$HOME/tools/bash" "$VAULT_UNDER_TEST" forget 1password 9>&-; echo "$?" >>"$HOME/overlap.log"
  FAULTING= "$HOME/tools/bash" "$VAULT_UNDER_TEST" keygen bitwarden 9>&-; echo "$?" >>"$HOME/overlap.log"
  exit 1
fi
exec "$HOME/tools/mv" "$@"`,
  );

  const failed = vault(["keygen", "1password"], { FAULTING: "yes", VAULT_UNDER_TEST: VAULT });
  expect(failed.code).toBe(6);
  expect(failed.stderr).toContain("cannot install biometry");
  expect(lines("overlap.log")).toEqual(["6", "6", "6", "0"]);
  for (const [file, bytes] of PREVIOUS_VAULT) {
    expect(readFileSync(join(dir, `1password.${file}`), "utf8")).toBe(bytes);
  }

  sealed("1password", "new password");
  expect(vault(["unlock", "1password", "--reason", "r", "--timeout", "5"]).stdout).toBe(
    "new password",
  );
}, 15_000);

describe("keygen", () => {
  it("makes a current-biometry post-quantum identity when supported, and drops the old sealed file", () => {
    sealed("1password", "pw");
    const r = vault(["keygen", "1password"]);
    expect(r.code).toBe(0);
    expect(JSON.parse(r.stdout)).toEqual({
      pq: true,
      provider: "1password",
      recipient: "age1tag1pqfake",
    });
    expect(lines("plugin.log").at(-1)).toContain("--access-control=current-biometry --pq");
    expect(readFileSync(join(dir, "1password.identity"), "utf8")).toContain("current-biometry");
    expect(readFileSync(join(dir, "1password.recipient"), "utf8")).toBe("age1tag1pqfake\n");
    expect(readFileSync(join(dir, "1password.biometry"), "utf8")).toBe("state-A\n");
    expect(existsSync(join(dir, "1password.age"))).toBe(false);
  });

  it("makes a classic identity where post-quantum is not supported", () => {
    const r = vault(["keygen", "bitwarden"], { FAKE_NO_PQ: "1" });
    expect(r.code).toBe(0);
    expect(JSON.parse(r.stdout)).toEqual({
      pq: false,
      provider: "bitwarden",
      recipient: "age1se1fake",
    });
    expect(lines("plugin.log").at(-1)).not.toContain("--pq");
  });

  it("answers 4 without age-plugin-se or an enrolled finger, writing nothing", () => {
    expect(vault(["keygen", "1password"], { FAKE_BIO_FAIL: "1" }).code).toBe(4);
    rmSync(join(fakes, "age-plugin-se"));
    const r = vault(["keygen", "1password"]);
    expect(r.code).toBe(4);
    expect(r.stderr).toContain("age-plugin-se");
    expect(existsSync(join(dir, "1password.identity"))).toBe(false);
  });
});

const SEAL_SHEET =
  /^ask --title Seal your 1Password master password --field password:Master password --timeout 180/u;

describe("seal", () => {
  it("seals what the sheet gives, trailing newlines kept", () => {
    vault(["keygen", "1password"]);
    const r = vault(["seal", "1password"], { FAKE_ASK_OUT: "pass word\n\n" });
    expect(r.code).toBe(0);
    expect(lines("helper.log").at(-1)).toMatch(SEAL_SHEET);
    expect(vault(["unlock", "1password", "--reason", "r", "--timeout", "5"]).stdout).toBe(
      "pass word\n\n",
    );
  });

  it("answers the sheet's 1 when it is cancelled, sealing nothing", () => {
    vault(["keygen", "1password"]);
    expect(vault(["seal", "1password"], { FAKE_ASK_EXIT: "1" }).code).toBe(1);
    expect(existsSync(join(dir, "1password.age"))).toBe(false);
  });

  it("answers 4 before keygen, and 6 on an empty password", () => {
    expect(vault(["seal", "1password", "--from-stdin"], {}, "pw").code).toBe(4);
    vault(["keygen", "1password"]);
    expect(vault(["seal", "1password", "--from-stdin"], {}, "").code).toBe(6);
  });

  it("reports 6 rather than cancellation if the new sealed file cannot be installed", () => {
    sealed("1password", "old password");
    fake("mv", `echo 'install failed' >&2; exit 1`);
    const result = vault(["seal", "1password", "--from-stdin"], {}, "new password");
    expect(result.code).toBe(6);
    expect(result.stderr).toContain("install failed");
    expect(vault(["unlock", "1password", "--reason", "r", "--timeout", "5"]).stdout).toBe(
      "old password",
    );
  });
});

describe("unlock", () => {
  it("gives the sealed password on stdout, nothing else", () => {
    sealed("1password", "s3cret\n");
    const r = vault(["unlock", "1password", "--reason", "deploy", "--timeout", "30"]);
    expect(r.code).toBe(0);
    expect(r.stdout).toBe("s3cret\n");
    expect(r.stderr).not.toContain("s3cret");
  });

  it("answers 5 (rekey) without running age once the fingers changed", () => {
    sealed("1password", "pw", "state-A");
    const r = vault(["unlock", "1password", "--reason", "r", "--timeout", "5"], {
      FAKE_BIO: "state-B",
    });
    expect(r.code).toBe(5);
    expect(r.stderr).toContain("seal 1password --from-stdin");
    expect(lines("age.log")).not.toContain("-d");
  });

  it.each([
    [
      "a cancelled sheet",
      "age: se plugin: The operation couldn’t be completed. (com.apple.LocalAuthentication error -2.) LAError error -2",
      1,
      "cancelled",
    ],
    [
      "a CryptoKit cancel",
      "age: se plugin: The operation couldn’t be completed. (CryptoTokenKit.TKError error -4.)",
      1,
      "cancelled",
    ],
    [
      "any other failure",
      "age: error: no identity matched any of the recipients",
      6,
      "no identity matched",
    ],
  ] as const)("maps %s to the expected status and explanation", (_, err, code, message) => {
    sealed("1password", "pw");
    const r = vault(["unlock", "1password", "--reason", "r", "--timeout", "5"], {
      FAKE_AGE_ERR: err,
    });
    expect(r.code).toBe(code);
    expect(r.stdout).toBe("");
    expect(r.stderr).toContain(message);
  });

  it("answers 2 at the deadline and kills age", () => {
    sealed("1password", "pw");
    const started = Date.now();
    const r = vault(["unlock", "1password", "--reason", "r", "--timeout", "1"], {
      FAKE_AGE_SLEEP: "3",
    });
    expect(r.code).toBe(2);
    expect(Date.now() - started).toBeLessThan(2500);
    Bun.sleepSync(3000);
    expect(existsSync(join(home, "age.survived"))).toBe(false);
  }, 15_000);

  it("answers 4 when nothing is sealed, Touch ID is not reachable, or age is missing", () => {
    expect(vault(["unlock", "bitwarden", "--reason", "r", "--timeout", "5"]).code).toBe(4);
    sealed("bitwarden", "pw");
    expect(
      vault(["unlock", "bitwarden", "--reason", "r", "--timeout", "5"], { FAKE_BIO_FAIL: "1" })
        .code,
    ).toBe(4);
    rmSync(join(fakes, "age"));
    expect(vault(["unlock", "bitwarden", "--reason", "r", "--timeout", "5"]).code).toBe(4);
  });

  it("--password-sheet: the typed password, the reason under the sheet's title, no age", () => {
    const r = vault(
      ["unlock", "bitwarden", "--password-sheet", "--reason", "sync the repo", "--timeout", "60"],
      {
        FAKE_ASK_OUT: "typed",
      },
    );
    expect(r.code).toBe(0);
    expect(r.stdout).toBe("typed");
    expect(lines("helper.log")).toEqual([
      "ask --title Unlock Bitwarden --field password:Master password --timeout 60 --message sync the repo",
    ]);
    expect(lines("age.log")).toEqual([]);
    expect(
      vault(["unlock", "bitwarden", "--password-sheet", "--reason", "r", "--timeout", "5"], {
        FAKE_ASK_EXIT: "2",
      }).code,
    ).toBe(2);
  });
});

describe("forget", () => {
  it("deletes the sealed file, and is fine when there is none", () => {
    sealed("1password", "pw");
    expect(vault(["forget", "1password"]).code).toBe(0);
    expect(existsSync(join(dir, "1password.age"))).toBe(false);
    expect(existsSync(join(dir, "1password.identity"))).toBe(true);
    expect(vault(["forget", "1password"]).code).toBe(0);
  });
});

describe("arguments", () => {
  it.each([
    ["an unknown subcommand", ["rekey", "1password"]],
    ["an unknown provider", ["unlock", "lastpass", "--reason", "r", "--timeout", "5"]],
    ["no provider", ["forget"]],
    ["an option of another subcommand", ["keygen", "1password", "--from-stdin"]],
    ["seal from a source it no longer has", ["seal", "1password", "--from-keychain"]],
    ["unlock without a reason", ["unlock", "1password", "--timeout", "5"]],
    ["unlock without a timeout", ["unlock", "1password", "--reason", "r"]],
    ["a zero timeout", ["unlock", "1password", "--reason", "r", "--timeout", "0"]],
    ["a timeout over 600", ["unlock", "1password", "--reason", "r", "--timeout", "601"]],
    ["capabilities with an argument", ["capabilities", "1password"]],
  ])("refuses %s with 64, prompting nothing", (_, args) => {
    const r = vault(args);
    expect(r.code).toBe(64);
    expect(lines("helper.log")).toEqual([]);
  });
});
