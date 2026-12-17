// overlord-card: `card` shows the user a rich card in overlord's web chat: a title, an HTML body drawn in a sandboxed
// frame, and no button or 2 to 3 buttons overlord draws itself. The tool returns at once. A card with buttons asks the
// user something: overlordd keeps it (`overlord ask card` over its API, `crates/overlord/src/cli/ask.rs`) until they
// click one, and their click is the main session's next message, opening with `[ask <tool call id>]`. A card raised
// again with the same `id` revises the open one in place.
//
// Every session overlord started gets the tool, since any session may show a card; only the main session's
// (`OVERLORD_MAIN=1`) may carry buttons, as only it asks the user anything. Every such session registers
// `/overlord-card`, which overlordd's supervisor reads from `get_available_commands` to log whether the extension
// loaded. A session overlord did not start registers nothing.
//
// The card's rule is the transcript's (`crates/overlord/src/session_files/action_card.rs`): what this tool refuses,
// the web chat never draws. Keep the copies equal: each is tested on the `action_card` rows of
// `crates/overlord-core/tests/fixtures/lead-rules.json`.
import process from "node:process";
import type { ExtensionAPI } from "@oh-my-pi/pi-coding-agent";
import { apiVerb, endpointOf } from "./lib/overlord.ts";

const CARD = "card";
const MAX_ID = 64;
const MAX_TITLE = 120;
const MAX_BODY = 65_536;
const MAX_LABEL = 40;
const KEBAB = /^[a-z0-9]+(?:-[a-z0-9]+)*$/u;
/** What a non-main session is told when its card carries buttons (`store::asks::CARD_GATE`). */
const CARD_GATE =
  "only the main session asks Loup; mail your question to it, or raise the card without actions to only show it";

type Args = Readonly<Record<string, unknown>>;

function isId(value: unknown): boolean {
  return typeof value === "string" && value.length <= MAX_ID && KEBAB.test(value);
}

function actionProblem(value: unknown, at: number): string | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return `action ${at} is no object: pass {id, label, default?, danger?}`;
  }
  const action = value as Args;
  if (!isId(action["id"])) {
    return `action ${at}'s id ${JSON.stringify(action["id"] ?? null)} is not kebab-case: use lowercase words joined by dashes, at most ${MAX_ID} characters`;
  }
  const label = typeof action["label"] === "string" ? action["label"].trim() : "";
  if (label === "") {
    return `action ${at} has no label: give it the button's words`;
  }
  if (label.length > MAX_LABEL) {
    return `action ${at}'s label is over ${MAX_LABEL} characters: shorten it`;
  }
  for (const flag of ["default", "danger"]) {
    if (flag in action && typeof action[flag] !== "boolean") {
      return `action ${at}'s ${flag} is no boolean: pass true or false`;
    }
  }
  return null;
}

function actionsProblem(actions: unknown): string | null {
  if (!Array.isArray(actions)) {
    return "actions is no list: pass [] or 2 to 3 actions";
  }
  if (actions.length === 1 || actions.length > 3) {
    return `a card has no action or 2 to 3 actions, not ${actions.length}: add or drop actions`;
  }
  for (const [at, action] of actions.entries()) {
    const problem = actionProblem(action, at + 1);
    if (problem !== null) return problem;
  }
  const seen = new Set<unknown>();
  for (const action of actions as Args[]) {
    if (seen.has(action["id"])) {
      return `the action id "${String(action["id"])}" is named twice: give each action its own id`;
    }
    seen.add(action["id"]);
  }
  const defaults = (actions as Args[]).filter((a) => a["default"] === true).length;
  if (actions.length > 0 && defaults !== 1) {
    return `a card with actions has exactly one default, not ${defaults}: mark the recommended action "default": true`;
  }
  return null;
}

/** Why a `card` call's arguments are not shown, or null when they are. Each reason names the fix. */
function cardProblem(args: Args): string | null {
  if ("id" in args && !isId(args["id"])) {
    return `the id ${JSON.stringify(args["id"])} is not kebab-case: use lowercase words joined by dashes, at most ${MAX_ID} characters`;
  }
  const title = typeof args["title"] === "string" ? args["title"].trim() : "";
  if (title === "") {
    return "the card has no title: give it one of 1 to 120 characters";
  }
  if (title.length > MAX_TITLE) {
    return `the title is over ${MAX_TITLE} characters: shorten it and put the rest in the body`;
  }
  if ("body" in args) {
    if (typeof args["body"] !== "string") {
      return "the body is no string: pass the card's HTML as one string";
    }
    if (args["body"].length > MAX_BODY) {
      return `the body is over ${MAX_BODY} characters: cut it, and inline no large image`;
    }
  }
  return "actions" in args ? actionsProblem(args["actions"]) : null;
}

const DESCRIPTION = `Show the user a card in their web chat; returns at once. Use it to present something you built or found (a plugin, a panel, a report) with a rich HTML body, and, from the main session only, to ask the user to pick one of 2 or 3 actions.

title: 1 to 120 characters. body: optional HTML, at most 65536 characters, drawn in a sandboxed frame: inline <style> and <script> run, but nothing loads from the network (no external images, fonts or fetch); images only as data: URIs, kept small. Unstyled HTML inherits Overlord's theme (dark or light, its fonts, links, lists, quotes, code, tables): write plain semantic HTML and leave colours, fonts and backgrounds out; your own <style> wins where you set one. The frame is as tall as its content. actions: none, or 2 to 3 buttons {id: kebab-case, label: at most 40 characters, default?: true on exactly one (the recommended), danger?: true for one that destroys or cannot be undone}. overlord draws the buttons itself, outside the body; never draw your own.

id: optional kebab-case, at most 64 characters. A card raised again with the same id revises the open one in place (a new version of the same plugin); different ids stay open side by side. Without an id the card is its own.

A card with actions asks the user: their click is your next message, opening with [ask <this call's id>]: Card "<title>": the user chose "<label>" (<action id>), then their note when they wrote one; a dismissal opens the same way. Do not wait for it in this turn. Only the main session may give actions: any other session shows cards without actions, and mails its questions to the main session.`;

export default function (pi: ExtensionAPI): void {
  if (!process.env["OVERLORD_SESSION"]) {
    return;
  }
  const main = process.env["OVERLORD_MAIN"] === "1";
  pi.registerCommand("overlord-card", {
    description: "Show whether this session's cards may ask the user",
    handler: async (_args, ctx) => {
      ctx.ui.notify(
        `overlord-card: on${main ? "" : " (display only: not the main session)"}`,
        "info",
      );
    },
  });
  const { Type } = pi.typebox;
  pi.registerTool({
    name: CARD,
    label: "Card",
    description: DESCRIPTION,
    parameters: Type.Object({
      id: Type.Optional(
        Type.String({ description: "kebab-case; the same id revises the open card" }),
      ),
      title: Type.String({ description: "1 to 120 characters" }),
      body: Type.Optional(
        Type.String({ description: "HTML drawn in a sandboxed frame, no network" }),
      ),
      actions: Type.Optional(
        Type.Array(
          Type.Object({
            id: Type.String({ description: "kebab-case" }),
            label: Type.String({ description: "the button's words" }),
            default: Type.Optional(Type.Boolean()),
            danger: Type.Optional(Type.Boolean()),
          }),
          { description: "none, or 2 to 3 buttons, exactly one default" },
        ),
      ),
    }),
    loadMode: "essential",
    approval: "read",
    async execute(toolCallId, params) {
      const args = params as Args;
      const fail = (why: string) => ({
        content: [{ type: "text" as const, text: `Not shown: ${why}.` }],
        details: undefined,
        isError: true,
      });
      const problem = cardProblem(args);
      if (problem !== null) return fail(problem);
      const asks = Array.isArray(args["actions"]) && args["actions"].length > 0;
      if (asks && !main) return fail(CARD_GATE);
      try {
        const endpoint = endpointOf(process.env);
        if (endpoint === null) {
          throw new Error("no OVERLORD_URL and OVERLORD_TOKEN: the session predates its token");
        }
        await apiVerb(endpoint)(["ask", "card"], JSON.stringify({ args, call: toolCallId }));
      } catch (e) {
        return fail(e instanceof Error ? e.message : String(e));
      }
      const title = String(args["title"]).trim();
      const id = typeof args["id"] === "string" ? args["id"] : toolCallId;
      const text = asks
        ? `Card shown: ${title} (${id}). The user's click arrives as your next message opening with [ask ${toolCallId}]; do not wait for it in this turn.`
        : `Card shown: ${title} (${id}).`;
      return { content: [{ type: "text", text }], details: undefined };
    },
  });
}
