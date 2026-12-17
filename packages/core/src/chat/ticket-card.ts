/**
 * The one rule for a ticket card, shared by the `overlord-ticket-card` extension (which refuses a bad call) and both
 * transcript mappings (which draw only what it accepts): the web's own copy of `crates/overlord-core/src/ticket_card.rs`.
 * `lead-rules.test.ts` holds the copies equal on the rows they all share,
 * `crates/overlord-core/tests/fixtures/lead-rules.json`.
 */

export const TICKET_CARD = "ticket_card";

/** What the main session reports: a pull request ready, merged or live, or merged tickets waiting for an upgrade. */
const CARD_KINDS = ["ready", "merged", "live", "upgrade"] as const;
export type CardKind = (typeof CARD_KINDS)[number];

export type Card = { readonly kind: CardKind; readonly slugs: readonly string[] };

/** Tickets one upgrade card lists. */
const MAX = 12;
const SLUG = /^[a-z0-9][a-z0-9-]*$/u;

function isKind(kind: unknown): kind is CardKind {
  return CARD_KINDS.some((k) => k === kind);
}

/** Why `{kind, slugs}` is not shown as a card, or null when it is. */
export function cardProblem(kind: unknown, slugs: unknown): string | null {
  if (!isKind(kind)) {
    // i18n-ignore: refusal read by the agent
    return `the kind is one of ${CARD_KINDS.join(", ")}`;
  }
  // Said to the main session, never shown in the web app: in slugs, which no workspace renames.
  if (!Array.isArray(slugs) || slugs.length === 0) {
    // i18n-ignore: refusal read by the agent
    return "name at least one slug";
  }
  const bad = slugs.find((s) => typeof s !== "string" || !SLUG.test(s));
  if (bad !== undefined) {
    // i18n-ignore: refusal read by the agent
    return `${JSON.stringify(bad)} is not a slug`;
  }
  if (new Set(slugs).size !== slugs.length) {
    // i18n-ignore: refusal read by the agent
    return "a slug is named twice";
  }
  if (kind !== "upgrade" && slugs.length > 1) {
    // i18n-ignore: refusal read by the agent
    return `a ${kind} card names one slug: one call per slug`;
  }
  if (slugs.length > MAX) {
    // i18n-ignore: refusal read by the agent
    return `an upgrade card lists at most ${MAX} slugs`;
  }
  return null;
}

/** The card a call's arguments show; null when the rule refuses them. */
export function cardOf(args: Readonly<Record<string, unknown>> | null): Card | null {
  const kind = args?.["kind"];
  const slugs = args?.["slugs"];
  return isKind(kind) && Array.isArray(slugs) && cardProblem(kind, slugs) === null
    ? { kind, slugs: slugs.filter((s): s is string => typeof s === "string") }
    : null;
}

/** The card in words, for the tool's result and anything that cannot draw it: `ready: process-footprint`. */
export function cardLine(card: Card): string {
  return `${card.kind}: ${card.slugs.join(", ")}`;
}
