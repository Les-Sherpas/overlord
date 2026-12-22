/**
 * What the notification centre lists and what the bell counts, from the store's entries: grouped by session and ticket
 * under a time heading. The open asks are never notices: the centre lists them from the snapshot itself.
 */

import { isFleeting, type NoticeEntry } from "./notify";

export type CentreFilter = "all" | "unread" | "needs";

export type CentreGroup = {
  /** The session it belongs to; null for the app's own (sign-in, updates, copies). */
  readonly session: string | null;
  readonly ticket: string | null;
  readonly entries: readonly NoticeEntry[];
};

export type CentreSection = { readonly label: string; readonly groups: readonly CentreGroup[] };

/** A group under this heading arrived within it. */
const RECENT_MS = 10 * 60_000;

function shownBy(filter: CentreFilter, entry: NoticeEntry): boolean {
  switch (filter) {
    case "all":
      return true;
    case "unread":
      return !entry.read;
    case "needs":
      return entry.notice.kind === "error" && !entry.read;
  }
}

/** The centre's filtered sections, newest first; interacting rows can stay visible after they are read. */
export function centreOf(
  entries: readonly NoticeEntry[],
  filter: CentreFilter,
  now: number,
  keepVisible?: (id: number) => boolean,
): readonly CentreSection[] {
  const listed = entries
    .filter((e) => !isFleeting(e) && (shownBy(filter, e) || keepVisible?.(e.id)))
    .toSorted((a, b) => b.last - a.last);
  const groups = new Map<
    string,
    { session: string | null; ticket: string | null; entries: NoticeEntry[] }
  >();
  for (const entry of listed) {
    const session = entry.notice.session ?? null;
    const ticket = entry.notice.ticket ?? null;
    const key = `${session ?? ""}\n${ticket ?? ""}`;
    const group = groups.get(key) ?? { entries: [], session, ticket };
    group.entries.push(entry);
    groups.set(key, group);
  }
  const sections: { label: string; groups: CentreGroup[] }[] = [];
  for (const group of groups.values()) {
    const newest = group.entries[0]?.last ?? 0;
    const label = now - newest < RECENT_MS ? "Last 10 minutes" : "Earlier";
    const last = sections.at(-1);
    if (last?.label === label) {
      last.groups.push(group);
    } else {
      sections.push({ groups: [group], label });
    }
  }
  return sections;
}

/**
 * The bell's count: what is unread in the centre (work in flight aside) and the open asks (`asks`, from the snapshot);
 * `needsYou` when an ask waits, which turns its badge purple.
 */
export function bellOf(
  entries: readonly NoticeEntry[],
  asks: number,
): { readonly count: number; readonly needsYou: boolean } {
  const unread = entries.filter((e) => !e.read && e.notice.kind !== "loading").length;
  return { count: unread + asks, needsYou: asks > 0 };
}
