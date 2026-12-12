// overlord-peers: names the omp of every session overlord started after that session (`OVERLORD_SESSION`), so
// `agent://peers?all` lists each one by its session's name, and refuses a session switch while a turn runs.
//
// The name is set at `session_start` and again after every `session_switch`: omp in RPC mode titles nothing by itself,
// and its `new_session`, which overlordd sends between tickets, clears the name. Only the main agent's session is
// named, never a subagent's.
//
// Every session overlord started registers `/overlord-peers`: overlordd's supervisor reads that command from
// `get_available_commands` to log whether the extension loaded in an rpc child. A session overlord did not start
// registers nothing.
import process from "node:process";
import type { ExtensionAPI, ExtensionContext } from "@oh-my-pi/pi-coding-agent";

/**
 * Whether a session switch may go ahead: never mid-turn. overlordd moves a session between tickets to a new session
 * (`new_session`) after reading it settled, in a second request; a turn that started in between would be aborted by
 * the switch, so the switch is the one refused (omp answers it `cancelled`).
 */
export function holdBusySession(
  ctx: Pick<ExtensionContext, "isIdle">,
): { cancel: true } | undefined {
  return ctx.isIdle() ? undefined : { cancel: true };
}

export default function (pi: ExtensionAPI): void {
  const session = process.env["OVERLORD_SESSION"];
  if (!session) return;

  pi.registerCommand("overlord-peers", {
    description: "Show the name this session goes by among its peers",
    handler: async (_args, ctx) => {
      ctx.ui.notify(`overlord-peers: ${session}`, "info");
    },
  });

  const name = async (_event: unknown, ctx: ExtensionContext) => {
    if (ctx.agent.kind === "main" && pi.getSessionName?.() !== session) {
      await pi.setSessionName(session);
    }
  };
  pi.on("session_start", name);
  pi.on("session_switch", name);

  pi.on("session_before_switch", (_event: unknown, ctx: ExtensionContext) => holdBusySession(ctx));
}
