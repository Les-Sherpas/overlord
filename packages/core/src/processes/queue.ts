import type { Held, ProcessEntry } from "@overlord/api/client/types.gen";
import { spanShort } from "../time";
import { leftSaid, MIB_PER_GIB, MILLICORES_PER_CORE, needSaid } from "./pool";
import { queueText } from "./queue.i18n";

type QueueEntry = Pick<ProcessEntry, "running" | "service" | "untrackedBy">;

/**
 * The queue's entries counted as its surfaces say them: running (a tracked process, not a service), queued (waiting
 * for a slot), services, and untracked (a process the owner stopped counting: it runs outside the budget).
 */
export function queueCounts(entries: readonly QueueEntry[]): {
  readonly running: number;
  readonly queued: number;
  readonly services: number;
  readonly untracked: number;
} {
  return {
    queued: entries.filter((e) => !e.running && !e.service).length,
    running: entries.filter((e) => e.running && !e.service && e.untrackedBy === null).length,
    services: entries.filter((e) => e.service).length,
    untracked: entries.filter((e) => !e.service && e.untrackedBy !== null).length,
  };
}

/** The counts as one line: `2 running · 3 queued`, then services and uncounted runs when there are some; `no process running` when empty. */
export function queueSummary(entries: readonly QueueEntry[]): string {
  if (entries.length === 0) {
    return queueText("noneRunning");
  }
  const { running, queued, services, untracked } = queueCounts(entries);
  return [
    queueText("running", { n: running }),
    queueText("queued", { n: queued }),
    ...(services > 0 ? [queueText("services", { n: services })] : []),
    ...(untracked > 0 ? [queueText("uncounted", { n: untracked })] : []),
  ].join(" · ");
}

/** Whether the queue is held, and how long its head has waited. */
export type QueueState = {
  /**
   * Why the queue does not move, as overlordd's pass decides it, with the held entry's place in the queue (null when the
   * entry is not listed); null when the queue moves.
   */
  readonly held: (Held & { readonly position: number | null }) | null;
  /** How long the next entry in line (queue place 1) has waited, in ms; null when nothing waits. */
  readonly headWaited: number | null;
};

/**
 * The queue's hold as the server reports it (`held`, the pass's own check, so the page and admission never disagree),
 * placed in the queue, and how long the entry first in line has waited (`now` and `since` in the same unit, ms).
 */
export function queueState(
  entries: readonly Pick<
    ProcessEntry,
    "id" | "running" | "service" | "untrackedBy" | "position" | "since"
  >[],
  held: Held | null,
  now: number,
): QueueState {
  const waiting = entries.filter((e) => !e.running && !e.service && e.untrackedBy === null);
  const head = waiting.reduce<(typeof waiting)[number] | null>(
    (first, e) => (first === null || e.position < first.position ? e : first),
    null,
  );
  return {
    headWaited: head === null ? null : Math.max(0, now - head.since),
    held:
      held === null
        ? null
        : { ...held, position: entries.find((e) => e.id === held.id)?.position ?? null },
  };
}

/** What the held entry is short of, in the meters' units: `4 cores, 2.2 left`, `8 GiB of memory, 3.9 GiB left`. */
function shortOf(held: Extract<Held, { kind: "room" }>): string {
  if (held.axis === "cpu") {
    const needs = needSaid(held.needs, MILLICORES_PER_CORE);
    return queueText("cpuShort", {
      cores: Number(needs),
      left: leftSaid(held.left, MILLICORES_PER_CORE),
      needs,
    });
  }
  return queueText("memoryShort", {
    left: leftSaid(held.left, MIB_PER_GIB),
    needs: needSaid(held.needs, MIB_PER_GIB),
  });
}

/**
 * The state as the pool card says it: `Held: next in line needs 4 cores, 2.2 left`, null when the queue moves; `Next
 * in line has waited 40s`.
 */
export function queueWords(state: QueueState): { held: string | null; head: string | null } {
  const { held } = state;
  let said: string | null = null;
  const place = held === null ? null : held.position;
  const next = place === null || place <= 1;
  if (held?.kind === "room") {
    said = queueText(next ? "heldRoomNext" : "heldRoomPlace", {
      position: place ?? 1,
      short: shortOf(held),
    });
  } else if (held?.kind === "unread") {
    said = queueText(next ? "heldUnreadNext" : "heldUnreadPlace", { position: place ?? 1 });
  }
  return {
    head:
      state.headWaited === null
        ? null
        : queueText("headWaited", { span: spanShort(state.headWaited) }),
    held: said,
  };
}
