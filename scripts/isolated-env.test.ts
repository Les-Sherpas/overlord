import { expect, test as it } from "bun:test";
import { mkdirSync, mkdtempSync, rmdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";

const script = join(import.meta.dir, "ci", "isolated-env.sh");

function run(env: Record<string, string>, ...cmd: string[]) {
  const result = Bun.spawnSync(["bash", script, ...cmd], {
    env: { PATH: process.env["PATH"] ?? "", ...env },
  });
  return { code: result.exitCode, out: result.stdout.toString(), err: result.stderr.toString() };
}

it("the command runs in a throwaway home and the caller's own variables are gone", () => {
  const real = mkdtempSync(join(tmpdir(), "isolated-env-real-"));
  mkdirSync(join(real, ".local/state/overlord"), { recursive: true });
  const { code, out, err } = run(
    {
      HOME: real,
      XDG_STATE_HOME: `${real}/.local/state`,
      TMPDIR: "/tmp",
      OVERLORD_STATE_DIR: "/x",
      NTFY_TOPIC: "t",
      OMP_AGENT_DIR: "a",
      PI_CODING_AGENT_DIR: "b",
      KEEP_ME: "yes",
    },
    "bash",
    "-c",
    'echo "$HOME|$XDG_CONFIG_HOME|$XDG_DATA_HOME|$XDG_STATE_HOME|$XDG_CACHE_HOME|$TMPDIR"; env | grep -E "^(OVERLORD|NTFY|OMP|PI)_" || echo none; echo "$KEEP_ME"; test -d "$HOME"',
  );
  expect({ code, err }).toEqual({ code: 0, err: "" });
  const [dirs, vars, keep] = out.trim().split("\n");
  for (const dir of (dirs ?? "").split("|")) {
    expect(dir).toContain("overlord-isolated-");
    expect(dir).not.toContain(real);
  }
  expect(vars).toBe("none");
  expect(keep).toBe("yes");
});

it("the command's TMPDIR has no empty component when the caller's TMPDIR ends in a slash", () => {
  const parent = mkdtempSync(join(tmpdir(), "isolated-env-parent-"));
  try {
    const { code, out, err } = run({ TMPDIR: `${parent}/` }, "bash", "-c", 'printf "%s" "$TMPDIR"');
    expect({ code, err }).toEqual({ code: 0, err: "" });
    expect(out).toStartWith(`${parent}/overlord-isolated-`);
  } finally {
    rmdirSync(parent);
  }
});

it("the throwaway dir is removed and the exit status is the command's", () => {
  const { code, out } = run({}, "bash", "-c", 'echo "$HOME"; exit 7');
  expect(code).toBe(7);
  expect(Bun.file(out.trim()).size).toBe(0);
  expect(Bun.spawnSync(["test", "-e", out.trim()]).exitCode).not.toBe(0);
});
