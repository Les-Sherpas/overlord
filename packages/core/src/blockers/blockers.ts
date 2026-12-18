import {
  postApiBlockersByIdAllow,
  postApiBlockersByIdClear,
  postApiGuardGrantsByIdRevoke,
  postApiTaskDepsClear,
} from "@overlord/api/client/sdk.gen";
import type { AllowScope, BlockerJson, RuleGrant } from "@overlord/api/client/types.gen";

/** A card's tone, worst first: red (broken), amber (a refusing rule), blue (a wait or a park). */
export type BlockerTone = "danger" | "warn" | "info";

const TONES: readonly BlockerTone[] = ["danger", "warn", "info"];

/** The tone a card draws in; a tone the server newly invents reads as the quietest. */
export function toneOf(b: Pick<BlockerJson, "tone">): BlockerTone {
  return TONES.find((tone) => tone === b.tone) ?? "info";
}

/** The worst tone among `blockers`, null when there are none: the Blockers button's colour. */
export function worstTone(blockers: readonly Pick<BlockerJson, "tone">[]): BlockerTone | null {
  const worst = blockers.map(toneOf).sort((a, b) => TONES.indexOf(a) - TONES.indexOf(b))[0];
  return worst ?? null;
}

function raisedAt(b: Pick<BlockerJson, "raised">): number {
  const at = Date.parse(b.raised);
  return Number.isNaN(at) ? Number.POSITIVE_INFINITY : at;
}

/** Every open card and link in one list, oldest first (the order they waited in); an undated one last. */
export function sortBlockers(blockers: readonly BlockerJson[]): BlockerJson[] {
  return blockers.toSorted((a, b) => raisedAt(a) - raisedAt(b) || a.id.localeCompare(b.id));
}

/** The chip's words for a card's kind. */
export function kindLabel(b: Pick<BlockerJson, "kind" | "name">): string {
  switch (b.kind) {
    case "wait-task":
      return "waits on task";
    case "wait":
      return b.name.startsWith("probe:") ? "waits: probe" : b.name.replace(/^wait-/u, "waits: ");
    case "parked":
      return "parked";
    case "rule":
      return "blocked by rule";
    case "broken-infra":
      return "broken: infra";
    case "broken-agent":
      return "broken: agent";
    default:
      return b.kind;
  }
}

/** The Blockers button's accessible name: "1 blocker", "3 blockers". */
export function blockersLabel(count: number): string {
  return `${count} ${count === 1 ? "blocker" : "blockers"}`;
}

/**
 * Clears one entry as the user: a card by its number (`B12`), a task link (`D:<slug>:<on_slug>`) by its two slugs.
 * A refusal throws, as every call of the client does.
 */
export async function clearBlocker(project: string, b: Pick<BlockerJson, "id">): Promise<void> {
  if (b.id.startsWith("D:")) {
    const [slug = "", ...rest] = b.id.slice(2).split(":");
    await postApiTaskDepsClear({ body: { on_slug: rest.join(":"), slug }, query: { project } });
    return;
  }
  await postApiBlockersByIdClear({ path: { id: Number(b.id.slice(1)) }, query: { project } });
}

/** The Allow choices of a refused-call card, the split button's main one first. */
export const ALLOW_SCOPES: readonly { readonly scope: AllowScope; readonly label: string }[] = [
  { label: "Allow once", scope: "once" },
  { label: "Allow for 30 min", scope: "minutes" },
  { label: "Allow for this session", scope: "session" },
  { label: "Allow forever", scope: "forever" },
];

/**
 * Lets the refused session past the card's rule, as the user: `once` the refused call, `minutes` 30 minutes, `session`
 * until it ends, `forever` the rule's Settings switch off for every session. The session is told it may retry.
 */
export async function allowBlocker(
  project: string,
  b: Pick<BlockerJson, "id">,
  scope: AllowScope,
): Promise<void> {
  await postApiBlockersByIdAllow({
    body: { scope },
    path: { id: Number(b.id.slice(1)) },
    query: { project },
  });
}

/** Ends a pass past a guard rule early, as the user. */
export async function revokeGuardGrant(project: string, g: Pick<RuleGrant, "id">): Promise<void> {
  await postApiGuardGrantsByIdRevoke({ path: { id: g.id }, query: { project } });
}

/** What a pass says on its card: "Allowed once", "Allowed until 14:32", "Allowed for this session". */
export function grantLabel(g: Pick<RuleGrant, "scope" | "expires_ts">): string {
  switch (g.scope) {
    case "once":
      return "Allowed once";
    case "minutes": {
      const until = new Date((g.expires_ts ?? 0) * 1000);
      const hhmm = until.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
      return `Allowed until ${hhmm}`;
    }
    default:
      return "Allowed for this session";
  }
}
