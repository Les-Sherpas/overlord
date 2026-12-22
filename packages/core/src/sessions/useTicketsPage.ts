import type { Snapshot } from "@overlord/api/client/types.gen";
import { useMemo } from "react";
import { useLiveChanges } from "../table/liveChanges";
import { readAlerts } from "../workspace/alerts";
import { type PanelRow, panelRows, subjectRow } from "./rows";
import { ticketFacts } from "./status";
import { taskStatusKeyOf } from "./taskStatus";

/**
 * What the Tasks page reads from the snapshot: the asks, the table's rows with the state changes a live update just
 * made, the alerts and the ticket whose panel is open (`shown`, by slug).
 */
export function useTicketsPage(snapshot: Snapshot, shown: string | null, now: number) {
  const vocab = snapshot.vocab;
  const main = snapshot.table.workspace.main ?? null;
  const fresh = useMemo(() => panelRows(snapshot), [snapshot]);
  const changes = useLiveChanges(
    fresh,
    (r) => r.subject.slug,
    taskStatusKeyOf,
    (a, b) => a === b,
  );
  const rows = useMemo<PanelRow[]>(
    () =>
      changes.size === 0
        ? fresh
        : fresh.map((r) => {
            const from = changes.get(r.subject.slug);
            return from === undefined ? r : { ...r, from };
          }),
    [changes, fresh],
  );
  const openSubject =
    shown === null ? null : (snapshot.table.subjects.find((s) => s.slug === shown) ?? null);
  return {
    alerts: readAlerts(snapshot, now),
    asks: snapshot.asks,
    fresh,
    main,
    openRow:
      openSubject === null ? null : subjectRow(openSubject, ticketFacts(snapshot), snapshot.asks),
    rows,
    vocab,
  };
}
