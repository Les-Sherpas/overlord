/**
 * What the notification centre lists and what the bell counts, from the store's entries: the decisions first, then the
 * rest grouped by session and ticket under a time heading. The open asks are listed by the centre from the snapshot
 * itself, so their pop-up entries (keyed `askKey`) are never listed a second time.
 */

import { isFleeting, type NoticeEntry } from "./notify";
import { notifyText } from "./notify.i18n";

/** The key of an open ask's pop-up: the asks watcher notifies under it and removes it once the ask is answered. */
export function askKey(id: number): string {
  return `${ASK_KEY_PREFIX}${id}`;
}

/** What every ask's key starts with: the entries so keyed are the snapshot's to list, never the store's. */
const ASK_KEY_PREFIX = "ask:";

export type CentreFilter = "all" | "unread" | "needs";

export type CentreGroup = {
  /** The session it belongs to; null for the app's own (sign-in, updates, copies). */
  readonly session: string | null;
  readonly ticket: string | null;
  readonly entries: readonly NoticeEntry[];
};

export type CentreSection = { readonly label: string; readonly groups: readonly CentreGroup[] };

export type Centre = {
  /** Decisions waiting on the owner that are not open asks. */
  readonly decisions: readonly NoticeEntry[];
  readonly sections: readonly CentreSection[];
};

/** A group under this heading arrived within it. */
const RECENT_MS = 10 * 60_000;

function shownBy(filter: CentreFilter, entry: NoticeEntry): boolean {
  switch (filter) {
    case "all":
      return true;
    case "unread":
      return !entry.read;
    case "needs":
      return entry.notice.kind === "decision" || (entry.notice.kind === "error" && !entry.read);
  }
}

/** The centre's lists for `filter` at `now`: a receipt with no Details is never kept, and open asks are the snapshot's to list. */
export function centreOf(
  entries: readonly NoticeEntry[],
  filter: CentreFilter,
  now: number,
): Centre {
  const kept = entries.filter(
    (e) =>
      !isFleeting(e) && e.notice.key?.startsWith(ASK_KEY_PREFIX) !== true && shownBy(filter, e),
  );
  const decisions = kept.filter((e) => e.notice.kind === "decision");
  const rest = kept.filter((e) => e.notice.kind !== "decision").toSorted((a, b) => b.last - a.last);
  const groups = new Map<
    string,
    { session: string | null; ticket: string | null; entries: NoticeEntry[] }
  >();
  for (const entry of rest) {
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
    const label = notifyText(now - newest < RECENT_MS ? "lastTenMinutes" : "earlier");
    const last = sections.at(-1);
    if (last?.label === label) {
      last.groups.push(group);
    } else {
      sections.push({ groups: [group], label });
    }
  }
  return { decisions, sections };
}

/**
 * The bell's count: what is unread in the centre (work in flight aside), the decisions waiting and the open asks
 * (`asks`, from the snapshot); `needsYou` when a decision or an ask waits, which turns its badge purple.
 */
export function bellOf(
  entries: readonly NoticeEntry[],
  asks: number,
): { readonly count: number; readonly needsYou: boolean } {
  const decisions = entries.filter(
    (e) => e.notice.kind === "decision" && e.notice.key?.startsWith(ASK_KEY_PREFIX) !== true,
  ).length;
  const unread = entries.filter(
    (e) => !e.read && e.notice.kind !== "loading" && e.notice.kind !== "decision",
  ).length;
  return { count: unread + decisions + asks, needsYou: decisions + asks > 0 };
}
