// What Overlord's omp extensions share: the session's identity as Overlord's env words name it; overlordd's API (`POST
// /api/verb` with the session's `$OVERLORD_URL` and `$OVERLORD_TOKEN`, which `session_env` in `crates/overlord/src/bind.rs`
// gives every session), the extensions' one way to reach overlordd; and a call to one of the `overlord` binary's local
// JSON verbs (`overlord guard check|launches|process-queueing|process-cancel`, `crates/overlord/src/cli/guard.rs`):
// stdin one JSON request, stdout one JSON reply, the guard's engine running on the session's side. The extensions ship
// inside the `overlord` binary and are written to `<overlord root>/omp/extensions/` at each omp launch (`crate::omp`);
// omp loads them as TypeScript, this file beside them.
import { type ChildProcessByStdio, spawn } from "node:child_process";
import process from "node:process";
import type { Readable, Writable } from "node:stream";

type Env = Readonly<Record<string, string | undefined>>;

/** The session's identity: its name, profile, main flag and workspace key, as its environment names them (empty is unset). */
type Identity = {
  session: string | null;
  key: string | null;
  profile: string | null;
  main: boolean;
};

/** The session's identity, or null when nothing names it a workspace session (`guard/session.rs` `identity`). */
export function identity(env: Env): Identity | null {
  const session = env["OVERLORD_SESSION"] || null;
  const profile = env["OVERLORD_PROFILE"] || null;
  const main = env["OVERLORD_MAIN"] === "1";
  if (session === null && profile === null && !main) {
    return null;
  }
  return { key: env["OVERLORD_KEY"] || null, main, profile, session };
}

/** Where overlordd is, and the token the session proves itself with. */
type Endpoint = { url: string; token: string };

/** The session's endpoint, or null when its environment names none (a session started before its token). */
export function endpointOf(env: Env): Endpoint | null {
  const url = env["OVERLORD_URL"];
  const token = env["OVERLORD_TOKEN"];
  return url && token ? { token, url } : null;
}

/** One verb on overlordd, `stdin` its input: the verb's JSON answer. Throws on a refusal, a failure or no answer. */
export type Verb = (argv: readonly string[], stdin?: string) => Promise<unknown>;

/** How long one call to overlordd may take. */
const VERB_TIMEOUT_MS = 30_000;
/** How long one local `overlord` JSON verb may take before it is killed. */
const JSON_VERB_TIMEOUT_MS = 30_000;
/** The wire protocol of `POST /api/verb` (`client.rs` `CLI_PROTOCOL`). */
const CLI_PROTOCOL = "1";

/** `Verb` over `POST <url>/api/verb` with the session's token. */
export function apiVerb(endpoint: Endpoint, fetcher: typeof fetch = fetch): Verb {
  return async (argv, stdin) => {
    const name = `overlord ${argv.join(" ")}`;
    const body: Record<string, unknown> = { argv: [...argv] };
    if (stdin !== undefined) body["stdin"] = Buffer.from(stdin).toString("base64");
    const res = await fetcher(`${endpoint.url.replace(/\/+$/u, "")}/api/verb`, {
      body: JSON.stringify(body),
      headers: {
        authorization: `Bearer ${endpoint.token}`,
        "content-type": "application/json",
        "x-overlord-cli": CLI_PROTOCOL,
      },
      method: "POST",
      signal: AbortSignal.timeout(VERB_TIMEOUT_MS),
    });
    const text = await res.text();
    if (!res.ok)
      throw new Error(`${name}: overlordd answered ${res.status}: ${text.slice(0, 200)}`);
    const ran = verbRun(name, text);
    if (ran.code !== 0) throw new Error(`${name} failed: ${refusalOf(ran.stdout || ran.stderr)}`);
    return JSON.parse(ran.stdout);
  };
}

type VerbRun = { code: number; stdout: string; stderr: string };

/** The `{code, stdout, stderr}` overlordd answers a verb with; any other reply fails the call, naming the verb. */
function verbRun(name: string, text: string): VerbRun {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch (cause) {
    throw new Error(`${name}: overlordd answered no JSON: ${text.trim().slice(0, 200)}`, { cause });
  }
  if (typeof value === "object" && value !== null) {
    const code = Reflect.get(value, "code");
    const stdout = Reflect.get(value, "stdout");
    const stderr = Reflect.get(value, "stderr");
    if (typeof code === "number" && typeof stdout === "string" && typeof stderr === "string") {
      return { code, stderr, stdout };
    }
  }
  throw new Error(`${name}: overlordd answered an unreadable reply: ${text.trim().slice(0, 200)}`);
}

/** A failed verb's words: its JSON `{"error": …}` reason when it printed one, else its text. */
function refusalOf(text: string): string {
  try {
    const said: unknown = JSON.parse(text);
    if (typeof said === "object" && said !== null && "error" in said) {
      return String(said.error).slice(0, 200);
    }
  } catch {
    // not JSON: the text itself
  }
  return text.trim().slice(0, 200);
}

/** The reply's JSON object; a reply that is not one is the call's failure. */
function objectOf(verb: string, text: string): Record<string, unknown> {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    throw new Error(`overlord ${verb} answered no JSON: ${text.trim().slice(0, 200)}`);
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new Error(`overlord ${verb} answered no JSON object: ${text.trim().slice(0, 200)}`);
  }
  return value as Record<string, unknown>;
}

function failure(verb: string, status: number | string | null, stderr: string): Error {
  const said = stderr.trim().slice(0, 200);
  return new Error(`overlord ${verb} failed (${said === "" ? `exit ${status ?? "?"}` : said})`);
}

/**
 * The `overlord` binary to run: `$OVERLORD_EXE`, the host's own build which every omp child is given, else `overlord`
 * from PATH.
 */
export function overlordProgram(): string {
  return process.env["OVERLORD_EXE"] || "overlord";
}

/** A child process with its three standard streams piped. */
export type Child = ChildProcessByStdio<Writable, Readable, Readable>;

/** Starts `program` with `args` in `cwd` (unset: ours) and the session's environment; node's `spawn` unless a test hands in its own. */
export type Launch = (program: string, args: readonly string[], cwd?: string) => Child;

/** The real launch: the program as a child of this one. */
export const launch: Launch = (program, args, cwd) =>
  spawn(program, [...args], { cwd, env: process.env, stdio: ["pipe", "pipe", "pipe"] });

/** One `overlord` JSON verb: what `overlordJson` is, and what the extensions that call it take to be tested without a binary. */
export type JsonVerb = (
  verb: readonly string[],
  request: unknown,
) => Promise<Record<string, unknown>>;

/**
 * `overlord <verb…>` with `request` on stdin: its JSON reply. Throws when it cannot run, fails, answers no object, or
 * has not answered within `timeoutMs` (the child is then killed).
 */
export function overlordJson(
  verb: readonly string[],
  request: unknown,
  timeoutMs: number = JSON_VERB_TIMEOUT_MS,
  start: Launch = launch,
): Promise<Record<string, unknown>> {
  const name = verb.join(" ");
  const { promise, resolve, reject } = Promise.withResolvers<Record<string, unknown>>();
  const child = start(overlordProgram(), verb);
  let out = "";
  let err = "";
  child.stdout.setEncoding("utf8");
  child.stderr.setEncoding("utf8");
  child.stdout.on("data", (chunk: string) => {
    out += chunk;
  });
  child.stderr.on("data", (chunk: string) => {
    err += chunk;
  });
  const timer = setTimeout(() => {
    child.kill("SIGKILL");
    reject(new Error(`overlord ${name} timed out after ${timeoutMs} ms`));
  }, timeoutMs);
  child.on("error", (e) => {
    clearTimeout(timer);
    reject(new Error(`overlord ${name} could not run: ${e.message}`));
  });
  child.on("close", (code, signal) => {
    clearTimeout(timer);
    if (code !== 0) {
      reject(failure(name, code ?? signal, err));
      return;
    }
    try {
      resolve(objectOf(name, out));
    } catch (e) {
      reject(e);
    }
  });
  child.stdin.on("error", () => undefined); // a verb that exits before reading reports through its exit code
  child.stdin.end(JSON.stringify(request));
  return promise;
}
