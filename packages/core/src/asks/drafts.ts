import { useState } from "react";
import type { StringStore } from "../stringStore";
import { type AskPart, parseAsk } from "./parseForm";

/**
 * What the owner typed into each ask's form, by workspace, then ask id (ids are per workspace), for as long as the
 * page lives: closing the dialog, a refused reply or a trip to the session's chat keeps it; a reply overlordd took, an
 * ask settled elsewhere or signing out drops it.
 */
const drafts = new Map<string, Map<number, readonly AskPart[]>>();

/** Drops the draft of every ask of `project` that `live`, the asks its snapshot still lists, no longer holds. */
export function dropSettledDrafts(project: string, live: readonly { readonly id: number }[]): void {
  const kept = drafts.get(project);
  if (kept === undefined) {
    return;
  }
  const ids = new Set(live.map((a) => a.id));
  for (const id of kept.keys()) {
    if (!ids.has(id)) {
      kept.delete(id);
    }
  }
}

/** The parts the owner left in ask `id`'s form, or undefined when none were touched. */
export function peekAskDraft(project: string, id: number): readonly AskPart[] | undefined {
  return drafts.get(project)?.get(id);
}

/** Forgets every draft, as signing out does. */
export function clearDrafts(): void {
  drafts.clear();
}

/**
 * The parts of ask `id`'s form as the owner left them, else as its html reads: `setPart` changes one and keeps the
 * draft, `drop` forgets it.
 */
export function useAskDraft(
  project: string,
  ask: {
    readonly id: number;
    readonly html: string;
    readonly call?: string | null;
    readonly question?: unknown;
  },
): {
  readonly parts: readonly AskPart[];
  readonly setPart: (at: number, next: AskPart) => void;
  readonly drop: () => void;
} {
  const [parts, setParts] = useState<readonly AskPart[]>(
    () =>
      drafts.get(project)?.get(ask.id) ??
      parseAsk(ask.html, { other: ask.call != null && ask.question == null }),
  );
  const setPart = (at: number, next: AskPart) => {
    const nextParts = parts.map((p, i) => (i === at ? next : p));
    let kept = drafts.get(project);
    if (kept === undefined) {
      kept = new Map();
      drafts.set(project, kept);
    }
    kept.set(ask.id, nextParts);
    setParts(nextParts);
  };
  const drop = () => {
    drafts.get(project)?.delete(ask.id);
  };
  return { drop, parts, setPart };
}

/** Where `carryAskDrafts` writes in the tab's store. */
const CARRY_KEY = "overlord.ask-carry";

/** Writes every ask draft into `tab` (a store that lives as long as the tab) for the next page's `restoreAskDrafts`. */
export function carryAskDrafts(tab: StringStore): boolean {
  const all = [...drafts].flatMap(([project, asks]) =>
    [...asks].map(([id, parts]) => ({ id, parts, project })),
  );
  return tab.write(CARRY_KEY, JSON.stringify(all));
}

/** Takes back the ask drafts the page before carried in `tab`, once. */
export function restoreAskDrafts(tab: StringStore): void {
  const raw = tab.read(CARRY_KEY);
  tab.write(CARRY_KEY, null);
  if (raw === null) {
    return;
  }
  const carried = JSON.parse(raw) as {
    readonly id: number;
    readonly parts: AskPart[];
    readonly project: string;
  }[];
  for (const { id, parts, project } of carried) {
    let kept = drafts.get(project);
    if (kept === undefined) {
      kept = new Map();
      drafts.set(project, kept);
    }
    kept.set(id, parts);
  }
}
