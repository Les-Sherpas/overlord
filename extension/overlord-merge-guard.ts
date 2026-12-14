// overlord-merge-guard: no workspace session merges a pull request, or pushes to a protected branch by itself. A
// worker marks its merge slot ready (`merge_update` with `ready: true`), the orchestrator
// calls it (`merge_call`), and overlord lands it itself (brings it up to date with its base, waits for its checks,
// merges through the GitHub API). `gh pr merge` (`--admin` included) and the merge API are refused to every session. A
// plain `git push` to a protected branch follows the user's `guard.push` ladder (refused by default; under the asking
// levels it passes after a yes the main session gave for that repository, branch and session); a force push and a
// deletion are always refused. This file holds no rule: every verdict is `overlord guard check`'s.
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
//   - an `overlord` verb that is one of its role's MCP tools (`overlord-tool`): the tool is the one path;
//   - a password manager read outside the grant tools (`vault-habit`: `op read`, `bw get`, a `--session` token, an
//     expanded `$BW_SESSION`, ...): credentials come only from `credential_grant`, `search_credential` and
//     `with_credentials`;
//   - a `git commit` or `git push` whose change holds a value a grant handed out (`secret-scan`): the binary asks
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
// every plain merge form (any `gh pr merge`, the merge API, a `git push` naming main or master) is refused here.
import process from "node:process";
import type { ExtensionAPI, ExtensionContext } from "@oh-my-pi/pi-coding-agent";
import { identity, type JsonVerb, overlordJson } from "./lib/overlord.ts";

/** The tool input field holding the text the fallback reads (`guard/session.rs` `fallback_field`). */
const FALLBACK_FIELD: Readonly<Record<string, string>> = {
  bash: "command",
  eval: "code",
  run_process: "command",
};
/** The plainest merge forms, one line at a time: what the fallback refuses when the checker cannot read a command. */
const PLAIN_MERGE =
  /\bgh\s+pr\s+merge\b|\bpulls\/\S*\/merge\b|\bgit\b.*\bpush\b.*\b(?:main|master)\b/u;

/** Whether the plain-text fallback refuses this call: a line of its command or code in a plain merge form. */
function plainMerge(tool: string, input: unknown): boolean {
  const name = FALLBACK_FIELD[tool];
  const text =
    name !== undefined && typeof input === "object" && input !== null
      ? Reflect.get(input, name)
      : null;
  return typeof text === "string" && text.split("\n").some((l) => PLAIN_MERGE.test(l));
}

/** The refusal the fallback gives every session, worded as the binary's (`guard/session.rs` `MERGE_TOLD`); the line
 * is not quoted. */
const FALLBACK_REASON = [
  "merge guard: refused before it ran (rule `unparsed-merge`)",
  "No session merges a pull request: overlord lands it. A worker marks its merge slot ready (`merge_update` with `ready: true`) and ends its turn; once the orchestrator calls the slot, overlord lands it itself: it brings it up to date with its base, waits for its checks and merges it through the GitHub API. The orchestrator calls a ready slot with `merge_call` and never merges by hand.",
].join("\n");

/** `json` runs `overlord guard check`: the `overlord` binary unless a test hands in its own. */
export default function (pi: ExtensionAPI, json: JsonVerb = overlordJson): void {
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
  const gate = async (event: { toolName: string; input: unknown }, ctx: ExtensionContext) => {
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
      return plainMerge(event.toolName, event.input)
        ? { block: true, reason: FALLBACK_REASON }
        : undefined;
    }
    state = reply["state"] ?? null;
    if (typeof reply["notify"] === "string") {
      ctx.ui.notify(reply["notify"], "warning");
    }
    return reply["block"] === true
      ? { block: true, reason: String(reply["reason"] ?? "") }
      : undefined;
  };
  pi.on("tool_call", (event: { toolName: string; input: unknown }, ctx: ExtensionContext) => {
    chain = chain.then(
      () => gate(event, ctx),
      () => gate(event, ctx),
    );
    return chain;
  });
}
