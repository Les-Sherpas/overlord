import type { Snapshot } from "@overlord/api/client/types.gen";
import { useEffect, useRef, useState } from "react";
import { useLiveChanges } from "../table/liveChanges";
import { readAlerts } from "../workspace/alerts";
import { type PanelRow, panelRows, stateShape, subjectRow } from "./rows";
import { ticketFacts } from "./status";
import { sameShape } from "./tag";
import { ticketsPageAnnounceText } from "./useTicketsPage.i18n";

/**
 * What the Tasks page reads from the snapshot: the panel, the main session's asks, the table's rows with the state
 * changes a live update just made, the alerts, the ticket whose panel is open (`shown`, by
 * slug) and the polite announcement when the last ask is answered.
 */
export function useTicketsPage(snapshot: Snapshot, shown: string | null) {
  const vocab = snapshot.vocab;
  const main = snapshot.table.workspace.main ?? null;
  const mainAsks = snapshot.asks.filter((a) => a.session === main);
  const fresh = panelRows(snapshot);
  const changes = useLiveChanges(fresh, (r) => r.subject.slug, stateShape, sameShape);
  const rows: PanelRow[] =
    changes.size === 0
      ? fresh
      : fresh.map((r) => {
          const from = changes.get(r.subject.slug);
          return from === undefined ? r : { ...r, from };
        });
  const hadAsks = useRef(mainAsks.length > 0);
  const [announcement, announce] = useState("");
  useEffect(() => {
    announce(hadAsks.current && mainAsks.length === 0 ? ticketsPageAnnounceText("noAsks") : "");
    hadAsks.current = mainAsks.length > 0;
  }, [mainAsks.length]);
  const openSubject =
    shown === null ? null : (snapshot.table.subjects.find((s) => s.slug === shown) ?? null);
  return {
    alerts: readAlerts(snapshot, vocab),
    announcement,
    asks: snapshot.asks,
    changes,
    main,
    mainAsks,
    openRow:
      openSubject === null ? null : subjectRow(openSubject, ticketFacts(snapshot), snapshot.asks),
    rows,
    vocab,
  };
}
