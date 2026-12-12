import type { Snapshot } from "@overlord/api/client/types.gen";
import { shown, snapshotQuery } from "@overlord/api/snapshot";
import { todosOn } from "@overlord/api/todos";
import { useQuery } from "@tanstack/react-query";
import { sessionState } from "../sessions/status";
import { word } from "../vocab";
import { mainAsks, mainPins } from "./lists";

/** The snapshot's Brief: the main session's questions, what is left to do and what ended lately, null until the snapshot is read. */
export function useBriefPanel(main: string, project: string) {
  const snapshot = useQuery(snapshotQuery(project));
  if (snapshot.data === undefined) {
    return null;
  }
  const panel = snapshot.data;
  const status = panel.status?.pins;
  return {
    asks: mainAsks(panel.asks, main),
    done: panel.status?.pins_done ?? [],
    panel,
    pins: status === undefined ? null : mainPins(status, todosOn(snapshot.data)),
    pinsOn: shown(snapshot.data, "pins"),
    sweeping: sweeperWorking(panel),
  };
}

/** The main session's open questions as a number and the vocabulary's word for them; zero until the snapshot is read. */
export function useBriefAsks(
  main: string | null,
  project: string,
): { count: number; label: string } {
  const brief = useBriefPanel(main ?? "", project);
  const count = main === null ? 0 : (brief?.asks.length ?? 0);
  return {
    count,
    label: brief === null ? "asks" : word(brief.panel.vocab, "ask", { count }),
  };
}

/** Whether the workspace's sweeper is in a turn now: it is going through Keep in mind. */
function sweeperWorking(panel: Snapshot): boolean {
  const sweeper = (panel.status?.sessions ?? []).find((s) => s.profile === "sweeper");
  return sweeper !== undefined && sessionState(panel, sweeper.name).status === "working";
}
