/**
 * Chat lenses no `lens_set` call of the transcript anchors. The chat draws a chat lens in place of its `lens_set` tool
 * call (`lens-call.ts`); a lens set from a shell (`mcp__overlord_lens_set @file`), an eval script, the CLI or another
 * session leaves no such call, yet overlordd stores it in this chat. Each such lens is drawn at the point of the
 * conversation it was first set (`created_ts`): setting it again redraws it there, as an anchored one stays at its call.
 */

import type { TranscriptEntry } from "@overlord/api/events";
import type { Lens } from "@overlord/api/lenses/query";

/** What placing a stored chat lens reads of it. */
export type StoredChatLens = Pick<Lens, "created_ts" | "id" | "title">;

/** The key, id and call id of the entry that draws stored lens `id`: never a transcript entry's (those are `<role>:…`). */
export const unanchoredKey = (id: string) => `lens:${id}`;

function entryOf(lens: StoredChatLens, at: number): TranscriptEntry {
  const key = unanchoredKey(lens.id);
  return {
    at,
    call: { id: key, name: "lens_set" },
    id: key,
    key,
    lens: { id: lens.id, title: lens.title },
    role: "lens",
    text: lens.title,
    ts: new Date(at).toISOString(),
  };
}

/**
 * `entries` with an entry for each of `lenses` (the chat's stored lenses, oldest first) that no lens entry of `drawn`
 * (every entry the chat draws, persisted and live) anchors, placed before the first entry written after it. `whole` says
 * the conversation's start is held: when it is not, a lens set before the first entry held waits for the page above it,
 * where its call may be. `entries` itself when there is none to add.
 */
export function withUnanchoredLenses(
  entries: readonly TranscriptEntry[],
  drawn: readonly TranscriptEntry[],
  lenses: readonly StoredChatLens[],
  whole: boolean,
): readonly TranscriptEntry[] {
  if (lenses.length === 0) {
    return entries;
  }
  const anchored = new Set<string>();
  for (const entry of drawn) {
    if (entry.role === "lens" && entry.lens != null) {
      anchored.add(entry.lens.id);
    }
  }
  const start = whole ? null : (entries.find((e) => e.at != null)?.at ?? null);
  const placed = lenses
    .filter((lens) => !anchored.has(lens.id))
    .map((lens) => entryOf(lens, Math.round(lens.created_ts * 1000)))
    .filter((entry) => whole || (start !== null && (entry.at ?? 0) >= start))
    .sort((a, b) => (a.at ?? 0) - (b.at ?? 0));
  if (placed.length === 0) {
    return entries;
  }
  const out: TranscriptEntry[] = [];
  let next = 0;
  for (const entry of entries) {
    while (next < placed.length && entry.at != null && (placed[next]?.at ?? 0) < entry.at) {
      out.push(placed[next] as TranscriptEntry);
      next += 1;
    }
    out.push(entry);
  }
  out.push(...placed.slice(next));
  return out;
}
