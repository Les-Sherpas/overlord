import { postApiBlockersByIdClear, postApiTaskDepsClear } from "@overlord/api/client/sdk.gen";
import type { BlockerJson } from "@overlord/api/client/types.gen";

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
