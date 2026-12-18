// overlord-ask: a session's `ask`, which puts one HTML form to the user in overlord's web chat and returns at once. It
// shadows omp's own `ask` (same `{html}` input plus an optional `urgent`, so the model's knowledge of it applies), which
// under `--mode rpc-ui` blocks the tool call until the host answers: a session waiting hours on a form handles no mail and
// no ticket. Here the form is kept by overlordd (`overlord ask raise` over its API, `crates/overlord/src/cli/ask.rs`)
// until the user answers it in the chat card or the Brief; their answer is the session's next message, opening with
// `[ask <tool call id>]`, their answers as they read them, then the form data as JSON.
//
// Every session overlord started gets the tool, the main session and each ticket's session alike; overlordd refuses one
// that holds no ticket. `urgent`, a one-sentence reason, marks the card red for the user. Every session overlord started
// also registers `/overlord-ask`, which says the tool is on: overlordd's supervisor reads that command from
// `get_available_commands` to log whether the extension loaded in an rpc child, for every profile alike. A session
// overlord did not start registers nothing.
//
// The form's rule is the transcript's (`crates/overlord/src/api/transcript.rs` `form_problem`): what this tool
// refuses, the web chat never draws as a card. Keep the copies equal: each is tested on the rows of
// `crates/overlord-core/tests/fixtures/lead-rules.json`.
import process from "node:process";
import type { ExtensionAPI } from "@oh-my-pi/pi-coding-agent";
import { apiVerb, endpointOf } from "./lib/overlord.ts";

const ASK = "ask";
/** The longest form, in UTF-16 code units (`MAX_FORM`). */
const MAX = 65_536;
/** A control the user answers by name: what makes a form answerable. */
const NAMED = /<(?:input|select|textarea|card)\b[^>]*\bname\s*=/iu;

/** Why `html` is not shown as an ask, or null when it is. */
function formProblem(html: string): string | null {
  const h = html.trim();
  if (h === "") {
    return "the form is empty";
  }
  if (h.length > MAX) {
    return `the form is over ${MAX} characters`;
  }
  if (!h.toLowerCase().includes("<form")) {
    return "the html holds no <form>";
  }
  if (!NAMED.test(h)) {
    return "the form has no named control";
  }
  return null;
}

const DESCRIPTION = `Ask the user in their web chat with one HTML <form>; returns at once. Use it for every decision that is their: a yes/no, a choice among options, several decisions at once (one fieldset each), triage of many items (<booldeck>), a number or a short text. Plain text is for anything that is not a choice.

The form: radio (one of), checkbox (many of; same name, own value each), <select>, <input type="text|number|date">, <textarea>, and <booldeck><card name="…"><p>question</p>…</card></booldeck> for yes/no per item (answers true/false). Give every control a name and wrap it in a <label>; put each question in a <fieldset> with a <legend>, or a <p> before the group. Preselect your recommendation (checked/selected/value). Context the user needs goes inside the form: <p>, <ul>, <table>, <pre>, <img>. Radio and checkbox groups get an "Other" free text automatically: never add your own. No <script>, <style>, style= or buttons.

The user's answer is their next message, opening with [ask <this call's id>]: their answers line by line, then the form data as JSON {name: value}; a dismissal opens the same way. That id is this call's own toolCallId, the question's identity: overlordd keeps the ask under it. When you are unsure which of your questions an [ask <id>] message settles, never guess from which ask is newest: the main session reads it with ask_show (id: that id) and lists its asks, open first, with ask_list; any other session matches that id to the ask call of that id in its own transcript. Do not wait for the answer in this turn: ask everything you need in one form, then end your turn. A new ask supersedes any of yours still open: the user can no longer answer those, so put every question still undecided in the newest form. Set urgent (one sentence saying why) only when the user must act now: the card then draws red; leave it out otherwise. A ticket's session asks under its ticket, and the card names it; a session holding no ticket is refused. Ask when only the user can act and no rule forbids it; a worker never messages the main session a question instead.`;

function shown(call: string): string {
  return `Shown to the user. Their answer arrives as their next message, opening with [ask ${call}]: ${call} is this ask's id, which the main session's ask_show reads it by. Do not wait for it in this turn.`;
}

export default function (pi: ExtensionAPI): void {
  if (!process.env["OVERLORD_SESSION"]) {
    return;
  }
  pi.registerCommand("overlord-ask", {
    description: "Show whether this session's ask goes to the user's web chat",
    handler: async (_args, ctx) => {
      ctx.ui.notify("overlord-ask: on", "info");
    },
  });
  const { Type } = pi.typebox;
  pi.registerTool({
    name: ASK,
    label: "Ask",
    description: DESCRIPTION,
    parameters: Type.Object({
      html: Type.String({ description: "One HTML <form>, every control named." }),
      urgent: Type.Optional(
        Type.String({
          description: "only when the user must act now; one sentence saying why",
        }),
      ),
    }),
    loadMode: "essential",
    approval: "read",
    async execute(toolCallId, params) {
      const problem = formProblem(params.html);
      if (problem !== null) {
        return {
          content: [{ type: "text", text: `Not shown: ${problem}.` }],
          details: undefined,
          isError: true,
        };
      }
      try {
        const endpoint = endpointOf(process.env);
        if (endpoint === null) {
          throw new Error("no OVERLORD_URL and OVERLORD_TOKEN: the session predates its token");
        }
        await apiVerb(endpoint)(
          ["ask", "raise"],
          JSON.stringify(
            params.urgent === undefined
              ? { call: toolCallId, html: params.html }
              : { call: toolCallId, html: params.html, urgent: params.urgent },
          ),
        );
      } catch (e) {
        const why = e instanceof Error ? e.message : String(e);
        return {
          content: [{ type: "text", text: `Not shown: ${why}.` }],
          details: undefined,
          isError: true,
        };
      }
      return { content: [{ type: "text", text: shown(toolCallId) }], details: undefined };
    },
  });
}
