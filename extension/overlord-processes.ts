// overlord-processes: the host's processing queue, on the session's side. A build, a test, a linter or a formatter an
// session starts waits for room in CPU and RAM (overlordd's admission pass, `crates/overlord/src/processes/pass.rs`), so
// a dozen sessions' suites never run on one Mac at once.
//
// In a session overlord started (`OVERLORD_SESSION`/`OVERLORD_MAIN`, as the merge guard reads them), the main session's excepted
// (builds are a session's job, and a block pointing at a tool she may lack would strand her), while overlordd's
// heartbeat says the queue is on (`overlord guard process-queueing`):
//   - its root session's `bash` refuses a command that launches one (`overlord guard launches`: the guard's
//     interpreter, so `timeout 900 bun test`, `env CI=1 bun test` and a `bunx` are seen through), pointing at
//     `run_process`. A subagent's bash is left alone: its tool set is restricted and may not gain `run_process`, so
//     blocking it would deadlock it.
//   - `run_process {command, cwd?, timeout_s?}` queues the command, waits for its admit, runs it in its own process
//     group and returns the last 200 lines of each stream and the exit code (`overlord guard run-process`,
//     `crates/overlord/src/processes/runner.rs`).
// With no fresh heartbeat (overlordd down, or `processes.enabled` off) bash is not blocked and `run_process` runs at
// once. Any other session registers nothing.
//
// Active, it registers `/overlord-processes`: overlordd's supervisor reads that command from `get_available_commands`
// to log whether the queue's extension loaded in an rpc child.
//
import { randomUUID } from "node:crypto";
import { resolve } from "node:path";
import process from "node:process";
import type { ExtensionAPI, ExtensionContext } from "@oh-my-pi/pi-coding-agent";
import {
  identity,
  type JsonVerb,
  type Launch,
  launch,
  overlordJson,
  overlordProgram,
} from "./lib/overlord.ts";

/** Lines of each stream the answer keeps; the queued and running bounds, and their ceiling (`processes/runner.rs`). */
const TAIL_LINES = 200;
const QUEUED_S = 900;
const RUN_S = 1800;
const MAX_S = 7200;
/** The runner's answer for a request stopped before its admit. */
const CANCELLED = "cancelled before admission";
/** How long an aborted runner has to answer its SIGTERM before it is killed. */
const KILL_GRACE_MS = 5000;

const BLOCKED =
  "Blocked by overlord: commands that run a repository process (build, test, fmt, lint, dev server) go through the `run_process` tool, so the host's processing queue can schedule them. Call run_process with this command and its cwd; it returns the process's output and exit code.";

/** A subagent's session: omp names it in `ctx.agent.kind` (`sub`; the root is `main`). */
function inSubagent(ctx: ExtensionContext): boolean {
  return ctx.agent.kind === "sub";
}

async function queueing(json: JsonVerb): Promise<boolean> {
  return (await json(["guard", "process-queueing"], {}))["queueing"] === true;
}

type Answer = { text: string; isError: boolean };

/**
 * One `overlord guard run-process`: stdin the request, stdout a JSON line per tail report (`{"update": …}`), then the
 * answer (`{"text": …, "is_error": …}`). The tool's abort is its SIGTERM: the runner cancels, removes its files and
 * still answers; a runner that has not closed `KILL_GRACE_MS` later is killed, and the call settles as cancelled
 * either way. A runner the signal stops before it handles signals has written no request yet, so that is a
 * cancellation before admission too. It is a long-running streaming call: no deadline.
 */
function runProcess(
  request: {
    id: string;
    command: string;
    cwd: string;
    timeout_s?: number;
    service?: boolean;
    port?: number;
    on_move?: "restart" | "stop" | "none";
  },
  signal: AbortSignal | undefined,
  report: ((text: string) => void) | undefined,
  start: Launch,
): Promise<Answer> {
  const { promise, resolve: done, reject } = Promise.withResolvers<Answer>();
  if (signal?.aborted) {
    done({ isError: true, text: CANCELLED });
    return promise;
  }
  const child = start(overlordProgram(), ["guard", "run-process"], request.cwd);
  let answer: Answer | undefined;
  let aborted = false;
  let kill: ReturnType<typeof setTimeout> | undefined;
  let pending = "";
  let err = "";
  const abort = () => {
    aborted = true;
    child.kill("SIGTERM");
    kill = setTimeout(() => {
      child.kill("SIGKILL");
      done({ isError: true, text: CANCELLED });
    }, KILL_GRACE_MS);
  };
  signal?.addEventListener("abort", abort, { once: true });
  const line = (text: string) => {
    if (text.trim() === "") {
      return;
    }
    let value: unknown;
    try {
      value = JSON.parse(text);
    } catch {
      err += `${text}\n`;
      return;
    }
    if (typeof value !== "object" || value === null) {
      return;
    }
    const update = Reflect.get(value, "update");
    const said = Reflect.get(value, "text");
    if (typeof update === "string") {
      report?.(update);
    } else if (typeof said === "string") {
      answer = { isError: Reflect.get(value, "is_error") === true, text: said };
    }
  };
  child.stdout.setEncoding("utf8");
  child.stderr.setEncoding("utf8");
  child.stdout.on("data", (chunk: string) => {
    pending += chunk;
    for (let at = pending.indexOf("\n"); at >= 0; at = pending.indexOf("\n")) {
      line(pending.slice(0, at));
      pending = pending.slice(at + 1);
    }
  });
  child.stderr.on("data", (chunk: string) => {
    err += chunk;
  });
  child.on("error", (e) => {
    clearTimeout(kill);
    signal?.removeEventListener("abort", abort);
    reject(new Error(`overlord guard run-process could not run: ${e.message}`));
  });
  child.on("close", (code, sig) => {
    clearTimeout(kill);
    signal?.removeEventListener("abort", abort);
    line(pending);
    if (answer !== undefined) {
      done(answer);
    } else if (aborted && (sig === "SIGTERM" || sig === "SIGKILL")) {
      done({ isError: true, text: CANCELLED });
    } else {
      const said = err.trim().slice(0, 500);
      reject(
        new Error(
          `overlord guard run-process failed (${said === "" ? `exit ${code ?? sig}` : said})`,
        ),
      );
    }
  });
  child.stdin.on("error", () => undefined); // a runner that exits before reading reports through its exit code
  child.stdin.end(JSON.stringify(request));
  return promise;
}

/** What the extension reaches the `overlord` binary through: the real one unless a test hands in its own. */
type Deps = { json: JsonVerb; start: Launch };

export default function (pi: ExtensionAPI, deps: Partial<Deps> = {}): void {
  const { json = overlordJson, start = launch } = deps;
  const id = identity(process.env);
  if (id === null) {
    return;
  }
  const epoch = randomUUID();
  let requests = 0;
  const outstanding = new Set<string>();
  // Services outlive their run_process call (their runner returns at once) but still die with this session.
  const services = new Set<string>();
  // The session state `guard launches` hands back (the rc snapshot it read); null until its first reply.
  let state: unknown = null;
  let failing = "";
  // The gate's calls run one at a time: each reads `state` and writes it after an await.
  let chain: Promise<unknown> = Promise.resolve();

  pi.registerCommand("overlord-processes", {
    description: "Show whether this session's builds go through the processing queue",
    handler: async (_args, ctx) => {
      const who = `overlord-processes: ${id.session ?? "?"}`;
      try {
        const on = await queueing(json);
        ctx.ui.notify(`${who}, overlordd's queue ${on ? "on" : "off"}`, "info");
      } catch (e) {
        const msg = e instanceof Error ? e.message : String(e);
        ctx.ui.notify(`${who}, queue check failed (${msg})`, "warning");
      }
    },
  });

  if (id.main) {
    return;
  }
  const gate = async (
    event: { toolName: string; input: unknown },
    ctx: ExtensionContext,
  ): Promise<{ block: true; reason: string } | undefined> => {
    if (event.toolName !== "bash" || inSubagent(ctx)) {
      return undefined;
    }
    const input = event.input;
    const command =
      typeof input === "object" && input !== null ? Reflect.get(input, "command") : undefined;
    const cwd = typeof input === "object" && input !== null ? Reflect.get(input, "cwd") : undefined;
    if (typeof command !== "string") {
      return undefined;
    }
    const at = typeof cwd === "string" ? resolve(ctx.cwd, cwd) : ctx.cwd;
    try {
      if (!(await queueing(json))) {
        failing = "";
        return undefined;
      }
      const reply = await json(["guard", "launches"], { command, cwd: at, state });
      state = reply["state"] ?? null;
      failing = "";
      return reply["launches"] === true ? { block: true, reason: BLOCKED } : undefined;
    } catch (e) {
      // The queue's check failing leaves bash alone: a block would strand the session on a broken binary.
      const msg = e instanceof Error ? e.message : String(e);
      if (msg !== failing) {
        ctx.ui.notify(`overlord-processes: ${msg}; bash is not sent to run_process`, "warning");
      }
      failing = msg;
      return undefined;
    }
  };
  pi.on("tool_call", (event: { toolName: string; input: unknown }, ctx: ExtensionContext) => {
    chain = chain.then(
      () => gate(event, ctx),
      () => gate(event, ctx),
    );
    return chain;
  });

  pi.registerTool({
    name: "run_process",
    label: "Run process",
    loadMode: "essential",
    description: `Run a repository process (build, test, formatter, linter) on the host's processing queue: it waits for room in CPU and memory, then returns the last ${TAIL_LINES} lines of each stream and the exit code. timeout_s bounds the wait and the run (default ${QUEUED_S} s queued, ${RUN_S} s running; at most ${MAX_S}). With service: true (a dev server, a watcher, anything long-lived) it runs at once, detached, holds no queue slot, and is reaped when the agent's ticket closes or its session ends; port names the port the service serves; on_move says what becomes of the service when the session moves to another machine: restart (default: ended here, the session starts it again there), stop, or none (left running here). A run that timed out (exit 124) or that you killed is diagnosed, never rerun with a longer timeout_s: read its last lines and find what it waits on (cat /proc/<pid>/wchan on Linux, sample <pid> on macOS). Test runs take a short timeout_s and a name filter first; the whole suite once, last.`,
    parameters: pi.zod.object({
      command: pi.zod.string(),
      cwd: pi.zod.string().optional(),
      timeout_s: pi.zod.number().optional(),
      service: pi.zod.boolean().optional(),
      port: pi.zod.number().optional(),
      on_move: pi.zod.enum(["restart", "stop", "none"]).optional(),
    }),
    async execute(_toolCallId, params, signal, onUpdate, ctx) {
      requests += 1;
      const rid = `${epoch}.r${requests}`;
      outstanding.add(rid);
      if (params.service === true) {
        services.add(rid);
      }
      try {
        const answer = await runProcess(
          {
            command: params.command,
            cwd: params.cwd === undefined ? ctx.cwd : resolve(ctx.cwd, params.cwd),
            id: rid,
            ...(params.timeout_s === undefined ? {} : { timeout_s: params.timeout_s }),
            ...(params.service === undefined ? {} : { service: params.service }),
            ...(params.port === undefined ? {} : { port: params.port }),
            ...(params.on_move === undefined ? {} : { on_move: params.on_move }),
          },
          signal,
          onUpdate === undefined
            ? undefined
            : (text) => onUpdate({ content: [{ type: "text", text }] }),
          start,
        );
        return { content: [{ type: "text", text: answer.text }], isError: answer.isError };
      } finally {
        outstanding.delete(rid);
      }
    },
  });

  // A process still queued or running when the session ends is ours to stop: its runner goes with this session, and a
  // service's runner is already gone, so its `.cancel` is what the pass's reaper acts on.
  // omp gives the hook about 2 s, so the cancels run in parallel.
  pi.on("session_shutdown", async () => {
    const ids = [...outstanding, ...services];
    await Promise.all(
      ids.map((rid) =>
        json(["guard", "process-cancel"], { id: rid }).catch(() => {
          // for a service its files go with the pass's reaper; for a runner its files go with it or the dead-pid rule
        }),
      ),
    );
  });
}
