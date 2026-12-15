import { userApprovalsQuery } from "@overlord/api/approvals/approvals";
import type { Snapshot } from "@overlord/api/client/types.gen";
import { nodeApprovalsQuery } from "@overlord/api/node/approvals";
import { shown, snapshotQuery } from "@overlord/api/snapshot";
import { todosOn } from "@overlord/api/todos";
import { useQuery } from "@tanstack/react-query";
import { userApprovalCards } from "../approvals/approvals";
import { needsCount, readNeeds } from "../home/needs";
import { approvalCards } from "../node/approval";
import { sessionState } from "../sessions/status";
import { word } from "../vocab";
import { mainAsks, mainPins } from "./lists";

/** The names of the workspace's sessions, its main session's included: whose approvals the Brief lists. */
export function workspaceSessions(panel: Snapshot): string[] {
  const names = (panel.table.sessions ?? []).map((s) => s.name);
  const main = panel.table.workspace.main ?? null;
  return main === null || names.includes(main) ? names : [...names, main];
}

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

/**
 * Everything the Brief lists as waiting on the owner (every open ask, the sessions stopped or stalled, the approvals
 * still waiting) as a number and its word: the vocabulary's word for asks while only asks wait, else "items". It is the
 * one sign of them outside the Brief: nothing waits over the chat's composer (DESIGN.md rule one). Zero until the
 * snapshot is read, and with no main session.
 */
export function useBriefWaiting(
  main: string | null,
  project: string,
): { count: number; label: string } {
  const snapshot = useQuery(snapshotQuery(project));
  const users = useQuery(userApprovalsQuery).data?.approvals ?? [];
  const nodes = useQuery(nodeApprovalsQuery).data?.approvals ?? [];
  const panel = snapshot.data;
  if (main === null || panel === undefined) {
    return { count: 0, label: "asks" };
  }
  const needs = readNeeds(panel);
  const sessions = workspaceSessions(panel);
  const count =
    needsCount(needs) +
    userApprovalCards(users, { project, sessions }).length +
    approvalCards(nodes, sessions).length;
  return {
    count,
    label:
      count === needs.asks.length
        ? word(panel.vocab, "ask", { count })
        : count === 1
          ? "item"
          : "items",
  };
}

/** Whether the workspace's sweeper is in a turn now: it is going through Keep in mind. */
function sweeperWorking(panel: Snapshot): boolean {
  const sweeper = (panel.status?.sessions ?? []).find((s) => s.profile === "sweeper");
  return sweeper !== undefined && sessionState(panel, sweeper.name).status === "working";
}
