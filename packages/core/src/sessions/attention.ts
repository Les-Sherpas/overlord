import type { SubjectRow } from "./rows";
import { stalledReason } from "./stagnation";

/** Every attention class, loudest first: the order the Tasks table puts its open rows in. */
export const ATTENTIONS = ["destructive", "warn", "info"] as const;

/** How loudly an open ticket's row calls for the owner: `destructive` is down, `warn` is stuck, `info` waits on them. */
export type Attention = (typeof ATTENTIONS)[number];

/**
 * What an open ticket's row says about itself at a glance, so the one that needs the owner is the loudest line of the
 * table: its session stopped (destructive); a provider incident, a stalled run or a watcher behind or failing (warn);
 * a session waiting on the owner, holding a form for them or with an ask pending (info). Null while it moves, and for a
 * closed ticket.
 */
export function attentionOf(row: SubjectRow): Attention | undefined {
  if (row.activity === null) {
    return undefined;
  }
  if (row.activity === "stopped") {
    return "destructive";
  }
  if (
    row.activity === "incident" ||
    stalledReason(row.subject) !== null ||
    row.subject.watcher?.stale === true
  ) {
    return "warn";
  }
  return row.activity === "asking" || row.asks.length > 0 ? "info" : undefined;
}

/** A row's place in the table's default order: its attention class, loudest first, then every quiet row. */
export function attentionRank(row: SubjectRow): number {
  const attention = attentionOf(row);
  return attention === undefined ? ATTENTIONS.length : ATTENTIONS.indexOf(attention);
}

/** The tally the Tasks page reads out above its table. */
export type Pulse = {
  readonly open: number;
  readonly working: number;
  readonly asking: number;
  readonly stuck: number;
  readonly down: number;
};

/**
 * How many open tickets wait on the owner, are stuck (warn) and are down (destructive), each counted once in its loudest
 * class, and how many move: a working session counts as working on its own, whether or not it also asks the owner
 * something, unless it is stuck or down, when it does not move.
 */
export function pulseOf(rows: readonly SubjectRow[]): Pulse {
  const tally = { asking: 0, down: 0, open: 0, stuck: 0, working: 0 };
  for (const row of rows) {
    if (row.activity === null) {
      continue;
    }
    tally.open += 1;
    const attention = attentionOf(row);
    if (attention === "destructive") {
      tally.down += 1;
    } else if (attention === "warn") {
      tally.stuck += 1;
    } else if (attention === "info") {
      tally.asking += 1;
    }
    if (row.activity === "working" && attention !== "warn") {
      tally.working += 1;
    }
  }
  return tally;
}
