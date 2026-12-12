// overlord-ticket-card: the main session reports a ticket's pull request ready, merged or live, or merged tickets waiting for an
// upgrade, with `ticket_card`, and overlord's web chat draws a card from overlord's own facts about them, current at
// every render. The tool returns at once; it only names the tickets and what is reported.
//
// Only the main session gets the tool (`OVERLORD_MAIN=1`). Every session overlord started registers
// `/overlord-ticket-card`, which says whether the tool is on: overlordd's supervisor reads that command from
// `get_available_commands` to log whether the extension loaded in an rpc child. A session overlord did not start
// registers nothing.
//
// The card's rule is the transcript's (`crates/overlord-core/src/ticket_card.rs`): what this tool refuses, the web chat
// never draws. Keep the copies equal: each is tested on the rows of
// `crates/overlord-core/tests/fixtures/lead-rules.json`.
import process from "node:process";
import type { ExtensionAPI } from "@oh-my-pi/pi-coding-agent";

const TICKET_CARD = "ticket_card";
/** What the main session reports: a pull request ready, merged or live, or merged tickets waiting for an upgrade. */
const CARD_KINDS = ["ready", "merged", "live", "upgrade"] as const;
type CardKind = (typeof CARD_KINDS)[number];
type Card = { readonly kind: CardKind; readonly slugs: readonly string[] };
/** Tickets one upgrade card lists. */
const MAX = 12;
const SLUG = /^[a-z0-9][a-z0-9-]*$/u;

function isKind(kind: unknown): kind is CardKind {
  return CARD_KINDS.some((k) => k === kind);
}

/** Why `{kind, slugs}` is not shown as a card, or null when it is. */
function cardProblem(kind: unknown, slugs: unknown): string | null {
  if (!isKind(kind)) {
    return `the kind is one of ${CARD_KINDS.join(", ")}`;
  }
  // Said to the main session, never shown in the web app: in slugs, which no workspace renames.
  if (!Array.isArray(slugs) || slugs.length === 0) {
    return "name at least one slug";
  }
  const bad = slugs.find((s) => typeof s !== "string" || !SLUG.test(s));
  if (bad !== undefined) {
    return `${JSON.stringify(bad)} is not a slug`;
  }
  if (new Set(slugs).size !== slugs.length) {
    return "a slug is named twice";
  }
  if (kind !== "upgrade" && slugs.length > 1) {
    return `a ${kind} card names one slug: one call per slug`;
  }
  if (slugs.length > MAX) {
    return `an upgrade card lists at most ${MAX} slugs`;
  }
  return null;
}

/** The card a call's arguments show; null when the rule refuses them. */
function cardOf(args: Readonly<Record<string, unknown>>): Card | null {
  const kind = args["kind"];
  const slugs = args["slugs"];
  return isKind(kind) && Array.isArray(slugs) && cardProblem(kind, slugs) === null
    ? { kind, slugs: slugs.filter((s): s is string => typeof s === "string") }
    : null;
}

export default function (pi: ExtensionAPI): void {
  if (!process.env["OVERLORD_SESSION"]) {
    return;
  }
  const main = process.env["OVERLORD_MAIN"] === "1";
  pi.registerCommand("overlord-ticket-card", {
    description: "Show whether this session offers ticket_card",
    handler: async (_args, ctx) => {
      ctx.ui.notify(`overlord-ticket-card: ${main ? "on" : "off (not the main session)"}`, "info");
    },
  });
  if (!main) {
    return;
  }
  const { Type } = pi.typebox;
  pi.registerTool({
    name: TICKET_CARD,
    label: "Ticket card",
    description:
      "Show the user a card for tickets you report on: `ready` (its pull request has a merge slot), `merged`, `live`, or `upgrade` (merged tickets waiting for `overlord upgrade`). The card draws the ticket, its pull request, merge and install from overlord's facts and stays current; your own words go beside it, for what the card cannot say. Returns at once.",
    parameters: Type.Object({
      kind: Type.Union(
        CARD_KINDS.map((k) => Type.Literal(k)),
        { description: "What you report" },
      ),
      slugs: Type.Array(Type.String(), {
        description:
          "The tickets' slugs: one for ready, merged and live; every merged-not-live ticket for upgrade",
      }),
    }),
    loadMode: "essential",
    approval: "read",
    async execute(_toolCallId, params) {
      const card = cardOf(params);
      return card === null
        ? {
            content: [
              { type: "text", text: `Not shown: ${cardProblem(params.kind, params.slugs)}.` },
            ],
            details: undefined,
            isError: true,
          }
        : {
            // The card in words (`card_line`): `ready: process-footprint`.
            content: [
              {
                type: "text",
                text: `Shown to the user as a card: ${card.kind}: ${card.slugs.join(", ")}.`,
              },
            ],
            details: undefined,
          };
    },
  });
}
