import type { Snapshot, TableTicket } from "@overlord/api/client/types.gen";
import { currentTickets } from "./status";

/**
 * The task a session runs now: its current open ticket (its oldest open one, the rest queued behind it), null while it
 * holds none (the main session, or one between tasks). What a line that speaks of a session ("Answer Ann") names beside
 * it, since the Tasks table never names sessions.
 */
export function taskOfSession(snapshot: Snapshot, session: string): TableTicket | null {
  const subjects = snapshot.table.subjects ?? [];
  const slug = currentTickets(subjects).get(session);
  return slug === undefined ? null : (subjects.find((s) => s.slug === slug) ?? null);
}
