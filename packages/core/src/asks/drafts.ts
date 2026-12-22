import { useState } from "react";
import { z } from "zod";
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
  if (kept.size === 0) {
    drafts.delete(project);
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

/** An edited ask form lives only in this page until carried. */
export function hasAskDrafts(): boolean {
  return drafts.size > 0;
}

function keep(project: string, id: number, parts: readonly AskPart[]): void {
  let kept = drafts.get(project);
  if (kept === undefined) {
    kept = new Map();
    drafts.set(project, kept);
  }
  kept.set(id, parts);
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
    keep(project, ask.id, nextParts);
    setParts(nextParts);
  };
  const drop = () => {
    const kept = drafts.get(project);
    kept?.delete(ask.id);
    if (kept?.size === 0) {
      drafts.delete(project);
    }
  };
  return { drop, parts, setPart };
}

const zAskPart = z.discriminatedUnion("kind", [
  z.object({
    choices: z.array(
      z.object({
        checked: z.boolean(),
        disabled: z.boolean(),
        label: z.string(),
        value: z.string(),
      }),
    ),
    kind: z.literal("choice"),
    label: z.string(),
    multi: z.boolean(),
    name: z.string(),
    other: z.object({ checked: z.boolean(), text: z.string() }).exactOptional(),
    preset: z.boolean().exactOptional(),
    required: z.boolean(),
    source: z.enum(["group", "select"]),
  }),
  z.object({
    detail: z.string(),
    kind: z.literal("card"),
    label: z.string(),
    name: z.string(),
    value: z.boolean().nullable(),
  }),
  z.object({
    kind: z.enum(["text", "number", "email", "url", "textarea"]),
    label: z.string(),
    max: z.number().nullable(),
    maxlength: z.number().nullable(),
    min: z.number().nullable(),
    minlength: z.number().nullable(),
    name: z.string(),
    pattern: z.string().nullable(),
    required: z.boolean(),
    value: z.string(),
  }),
  z.object({ kind: z.literal("hidden"), name: z.string(), value: z.string() }),
  z.object({
    heading: z.boolean(),
    kind: z.literal("prose"),
    markdown: z.string().exactOptional(),
    text: z.string(),
  }),
]);

type CarriedAsk = {
  readonly id: number;
  readonly parts: readonly AskPart[];
  readonly project: string;
};

const zCarried = z.object({ id: z.int(), parts: z.array(zAskPart), project: z.string() });

/** A snapshot of every edited ask form for the next page. */
export function carryAskDrafts(): readonly CarriedAsk[] {
  return [...drafts].flatMap(([project, asks]) =>
    [...asks].map(([id, parts]) => ({ id, parts, project })),
  );
}

/** Restores valid forms, dropping incompatible or corrupted drafts rather than partially restoring a form. */
export function restoreAskDrafts(value: unknown): void {
  if (!Array.isArray(value)) {
    return;
  }
  for (const entry of value) {
    const parsed = zCarried.safeParse(entry);
    if (parsed.success) {
      const { id, parts, project } = parsed.data;
      keep(project, id, parts);
    }
  }
}
