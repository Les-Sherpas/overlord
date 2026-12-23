// overlord-merge-guard: no workspace session merges a pull request, or pushes to a protected branch by itself. A
// worker marks its merge slot ready (`merge_update` with `ready: true`), the orchestrator
// calls it (`merge_call`), and overlord lands it itself (brings it up to date with its base, waits for its checks,
// merges through the GitHub API). `gh pr merge` (`--admin` included) and the merge API are refused to every session. A
// plain `git push` to a protected branch follows the user's `guard.push` ladder (refused by default; under the asking
// levels it passes after a yes the main session gave for that repository, branch and session); a force push also
// follows `guard.push-force` (refuse by default, ask, with-lease, allow); a deletion is always refused. This file holds
// no rule: every verdict is `overlord guard check`'s.
//
// In a session overlord started (`OVERLORD_SESSION`/`OVERLORD_PROFILE`/`OVERLORD_MAIN` from overlordd's session env), every `bash` command, `eval`
// cell and other tool call is checked before it runs by `overlord guard check` (`crates/overlord/src/guard/`). These
// are refused before they run, with a one-line reason saying what to do instead:
//   - any merge, or a push to main/master/the default branch the ladder does not allow (`gh`, `git`, `github`
//     `pr_push`, HTTP);
//   - a non-main session's `overlord merge order|attach|update|cancel` of another session's slot, or a main-only setting
//     (`merge.*`, `upgrade.*`, `roles.*`);
//   - setting one of the session's identity variables, starting a session harness (`omp`, `claude`, `codex`, `pi`)
//     after unsetting one, or starting anything through a launcher that drops them (`launchctl`, `open` of a script
//     or a terminal, `osascript`'s shell, `at`, `batch`, `crontab`, `screen -dm`, tmux);
//   - for any session but the main session, naming the session host's socket or overlordd's API token, or a bearer call to overlordd's
//     API (`session-host-reach`): how one session would prompt another, the main session included, in the user's place;
//   - for every session, direct tool paths, shell input redirections and simple jq input operands pointing to the private
//     restore file or its temporary sibling; use session status instead;
//   - an `overlord` verb that is one of its role's MCP tools (`overlord-tool`): the tool is the one path;
//   - a password manager read outside the vault tools (`vault-habit`: `op read`, `bw get`, a `--session` token, an
//     expanded `$BW_SESSION`, ...): credentials come only from `unlock_vault`, `search_credential`, `get_credential`
//     and `with_credentials`;
//   - a `git commit` or `git push` whose change holds a value the vault handed out (`secret-scan`): the binary asks
//     overlordd's `POST /api/vault/scan` (with the session's own token) and names `file:line`, never the value; an
//     overlordd that cannot answer lets the command through, with a warning.
// The same tools typed as commands in bash (`github …`) are read as those tool calls. Any other session — the user's own,
// overlordd — registers nothing.
//
// What it cannot see, so the GitHub side (branch protection, the merge identity of each lane) is the real wall:
//   - a merge or push a program builds at runtime inside its own HTTP or git call: a compiled binary, code it
//     downloads, a URL or argv assembled from computed pieces;
//   - a file written by one call and run by a later one through a path it cannot resolve (`$(mktemp)`, a variable
//     set by a program);
//   - MCP tools that act on GitHub, and programs the `debug` tool runs;
//   - a session started without overlord's env words;
//
// Active, it registers `/overlord-merge-guard`, which reports the identity it guards: overlordd's supervisor reads that
// command from `get_available_commands` to log whether the guard loaded in an rpc child.
//
// Each tool call is one `overlord guard check` (stdin `{tool, input, cwd, state}`, stdout `{block, reason,
// notify, state}`): the reply's `state` (the shell's definitions, the resolved role, the rc snapshot) goes back with
// the next call, so one session's definitions carry from one call to the next. When the binary itself cannot answer,
// every plain merge form (any `gh pr merge`, the merge API, a `git push` naming main or master) is refused here, and
// for any session but the main one every command or code naming a guarded program (`guard-unavailable`): it fails
// closed.
import { basename, resolve } from "node:path";
import process from "node:process";
import type {
  ExtensionAPI,
  ExtensionContext,
  ToolCallEvent,
  ToolResultEvent,
} from "@oh-my-pi/pi-coding-agent";
import {
  apiVerb,
  endpointOf,
  identity,
  type JsonVerb,
  overlordJson,
  type Verb,
} from "./lib/overlord.ts";

/** The tool input field holding the text the fallback reads (`guard/session.rs` `fallback_field`). */
const FALLBACK_FIELD: Readonly<Record<string, string>> = {
  bash: "command",
  eval: "code",
  run_process: "command",
};
/** The plainest merge forms, one line at a time: what the fallback refuses when the checker cannot read a command. */
const PLAIN_MERGE =
  /\bgh\s+pr\s+merge\b|\bpulls\/\S*\/merge\b|\bgit\b.*\bpush\b.*\b(?:main|master)\b/u;

/** A word naming a program the guard reads (`guard/session.rs` `GUARDED_WORD`). */
const GUARDED_WORD = /\b(?:git|gh|hub|curl|wget|http|https|xh|xhs|overlord)\b/u;

/** Read a string field from the fallback's tool input. */
function inputText(input: unknown, name: string): string | null {
  const text = typeof input === "object" && input !== null ? Reflect.get(input, name) : null;
  return typeof text === "string" ? text : null;
}

// First simple shell command; keep quoted jq filters intact and leave later stages alone. Mirrors guard/session.rs.
const FIRST_DIAGNOSTIC_COMMAND = /^(?:[^'"\\|;&\n]|\\[\s\S]|'[^']*'|"(?:[^"\\]|\\[\s\S])*")*/u;
const STORE_PATH_PARTS = /[\s'"`()<>;|&,]+/u;
const SHELL_SPACE = /\s+/u;

/** Direct tool paths and simple jq diagnostics only; never scan search patterns or eval code as paths. */
function mentionsLaunchStore(tool: string, text: string, cwd: string): boolean {
  if (tool.startsWith("mcp__") || tool === "eval" || !text.includes("session-host.json")) {
    return false;
  }
  const diagnostic = tool === "bash" || tool === "run_process";
  const [program = ""] = text.trimStart().split(SHELL_SPACE, 1);
  if (diagnostic && basename(program) !== "jq") {
    return false;
  }
  const home = process.env["HOME"] ?? "";
  const state = process.env["OVERLORD_STATE_DIR"] ?? resolve(home, ".local/state/overlord");
  const paths = diagnostic
    ? (FIRST_DIAGNOSTIC_COMMAND.exec(text.trimStart())?.[0] ?? "").split(STORE_PATH_PARTS)
    : text.split(";");
  return paths.some((word) => {
    const [path = ""] = word.trim().split(":", 1);
    const name = basename(path);
    if (name !== "session-host.json" && name !== "session-host.json.tmp") {
      return false;
    }
    const expanded = path.startsWith("~/") && home !== "" ? resolve(home, path.slice(2)) : path;
    return resolve(cwd, expanded) === resolve(cwd, state, name);
  });
}

/** The fallback's refusal for this call, or null: a plain merge form for every session; for any session but the main
 * one, also any line naming a guarded program, which waits for the checker. */
function fallbackRefusal(tool: string, input: unknown, main: boolean, cwd: string): string | null {
  const field = FALLBACK_FIELD[tool];
  const text = inputText(input, field ?? "path");
  if (
    text !== null &&
    mentionsLaunchStore(tool, text, resolve(cwd, inputText(input, "cwd") ?? ""))
  ) {
    return field === undefined ? LAUNCH_STORE_REASON : LAUNCH_STORE_CHECKER_UNAVAILABLE;
  }
  if (field === undefined || text === null) {
    return null;
  }
  const lines = text.split("\n");
  if (lines.some((l) => PLAIN_MERGE.test(l))) {
    return FALLBACK_REASON;
  }
  return !main && lines.some((l) => GUARDED_WORD.test(l)) ? UNAVAILABLE_REASON : null;
}

/** The launch store fallback uses the same fixed advice as `guard/session.rs`. */
const LAUNCH_STORE_REASON = [
  "overlord guard: refused before it ran (rule `session-host-reach`)",
  "The session host's restore store is private launch state. Use `overlord api get /sessions/<name>/status` for one session, or `overlord_status` for the workspace when your role has it. Neither exposes the launch environment.",
].join("\n");

const LAUNCH_STORE_CHECKER_UNAVAILABLE = [
  "overlord guard: refused before it ran (rule `session-host-reach`)",
  "The checker is unavailable and cannot verify this jq diagnostic's input paths. Retry once the checker answers. For host metadata, use `overlord api get /sessions/<name>/status`.",
].join("\n");

/** The refusal the fallback gives every session, worded as the binary's (`guard/session.rs` `MERGE_TOLD`); the line
 * is not quoted. */
const FALLBACK_REASON = [
  "merge guard: refused before it ran (rule `unparsed-merge`)",
  "No session merges a pull request: overlord lands it. A worker pushes until its head is green and ends its turn: overlord reviews each head itself and marks its merge slot ready once the newest review on the head left no finding open and the head is green, and once the orchestrator calls the slot, overlord lands it itself: it brings it up to date with its base, waits for its checks and merges it through the GitHub API. The orchestrator calls a ready slot with `merge_call` and never merges by hand.",
].join("\n");

/** The refusal a non-main session reads when the checker cannot answer a call naming a guarded program, worded as the
 * binary's (`guard/session.rs`, rule `guard-unavailable`). */
const UNAVAILABLE_REASON = [
  "overlord guard: refused before it ran (rule `guard-unavailable`)",
  "The guard's checker could not answer, and this call names a program it guards (`git`, `gh`, `hub`, `curl`, `wget`, an HTTP client or `overlord`): outside the main session such a call waits for the checker. Retry in a moment; if it keeps failing, tell the main session.",
].join("\n");

/** `json` runs `overlord guard check`: the `overlord` binary unless a test hands in its own. */
export default function (
  pi: ExtensionAPI,
  json: JsonVerb = overlordJson,
  verb: Verb | null = null,
): void {
  const id = identity(process.env);
  if (id === null) {
    return;
  }
  pi.registerCommand("overlord-merge-guard", {
    description: "Show which workspace identity this session is guarded as",
    handler: async (_args, ctx) => {
      ctx.ui.notify(
        `overlord-merge-guard: ${id.session ?? "?"} (${id.main ? "main" : (id.profile ?? "no profile")}) in ${id.key ?? "?"}`,
        "info",
      );
    },
  });
  // The session state the binary hands back; null until its first reply.
  let state: unknown = null;
  let failing = "";
  // The gate's calls run one at a time: each reads `state` and writes it after an await.
  let chain: Promise<unknown> = Promise.resolve();
  // Whether a refusal this session recorded is still open, and the calls the gate passed since: the first of those to
  // succeed, or the end of the session's turn, ends the refusal's card.
  let refusalOpen = false;
  const passedSince = new Set<string>();
  const gate = async (event: ToolCallEvent, ctx: ExtensionContext) => {
    let reply: Record<string, unknown>;
    try {
      reply = await json(["guard", "check"], {
        cwd: ctx.cwd,
        input: event.input,
        state,
        tool: event.toolName,
      });
      failing = "";
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      if (msg !== failing) {
        ctx.ui.notify(
          `overlord-merge-guard: checker failed (${msg}); plain-text check only`,
          "warning",
        );
      }
      failing = msg;
      const refusal = fallbackRefusal(event.toolName, event.input, id.main, ctx.cwd);
      return refusal === null ? undefined : { block: true, reason: refusal };
    }
    state = reply["state"] ?? null;
    if (typeof reply["notify"] === "string") {
      ctx.ui.notify(reply["notify"], "warning");
    }
    if (reply["block"] !== true) {
      if (refusalOpen && event.toolCallId !== undefined) {
        passedSince.add(event.toolCallId);
      }
      return undefined;
    }
    await recordRefusal(reply, ctx);
    return { block: true, reason: String(reply["reason"] ?? "") };
  };
  // A refusal leaves an amber Blockers card on the session's ticket (`overlord subject block-rule`; overlordd finds
  // the ticket the session holds, and a session holding none records nothing). The card is a record, never a gate:
  // a failure to write it changes nothing for the call.
  const sender = (): Verb | null => {
    const endpoint = endpointOf(process.env);
    return verb ?? (endpoint === null ? null : apiVerb(endpoint));
  };
  const recordRefusal = async (reply: Record<string, unknown>, ctx: ExtensionContext) => {
    const rule = reply["rule"];
    const call = reply["call"];
    if (typeof rule !== "string" || typeof call !== "string") {
      return;
    }
    const send = sender();
    if (send === null) {
      return;
    }
    try {
      await send(
        ["subject", "block-rule"],
        JSON.stringify({ call, reason: String(reply["reason"] ?? ""), rule }),
      );
      refusalOpen = true;
      passedSince.clear();
    } catch (e) {
      ctx.ui.notify(
        `overlord-merge-guard: the refusal was not recorded (${e instanceof Error ? e.message : String(e)})`,
        "warning",
      );
    }
  };
  // The session moved on: its refusal cards end (`overlord subject clear-rule`). A failure leaves them open for the
  // next success or turn end to retry; the user's Clear stays. A turn end asks even with no refusal seen here, so a
  // card a restarted process recorded ends too; only a failure after a refusal seen here is said.
  const endRefusals = async (ctx: ExtensionContext) => {
    const send = sender();
    if (send === null) {
      return;
    }
    const seen = refusalOpen;
    try {
      await send(["subject", "clear-rule"]);
      refusalOpen = false;
      passedSince.clear();
    } catch (e) {
      if (!seen) {
        return;
      }
      ctx.ui.notify(
        `overlord-merge-guard: the refusal card was not cleared (${e instanceof Error ? e.message : String(e)})`,
        "warning",
      );
    }
  };
  pi.on("tool_call", (event: ToolCallEvent, ctx: ExtensionContext) => {
    chain = chain.then(
      () => gate(event, ctx),
      () => gate(event, ctx),
    );
    return chain;
  });
  pi.on("tool_result", async (event: ToolResultEvent, ctx: ExtensionContext) => {
    if (refusalOpen && event.isError !== true && passedSince.has(event.toolCallId)) {
      await endRefusals(ctx);
    }
    return undefined;
  });
  pi.on("agent_end", async (_event: unknown, ctx: ExtensionContext) => {
    await endRefusals(ctx);
  });
}
