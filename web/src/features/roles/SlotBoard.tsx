import type { AutoMerge, SlotRow } from "@overlord/api/client/types.gen";
import { autoMergeLine, type SlotEntry, slotEntry, slotQueues } from "@overlord/core/roles/board";
import { Badge, BRACKET_TAG } from "@/components/atoms/Badge";
import { SectionHeading } from "@/components/atoms/SectionHeading";

const STATE_TONE: Readonly<Record<SlotEntry["state"], "ok" | "secondary" | "outline">> = {
  called: "ok",
  cancelled: "outline",
  expired: "outline",
  merged: "outline",
  ordered: "outline",
  preparing: "secondary",
  ready: "secondary",
};

// At a desk the state, turn and clock sit in fixed columns under their titles; on a phone they share the slot's first
// line with its number, each as wide as its words.
const STATE_COLUMN = "w-20 flex justify-start max-sm:w-auto";
const TURN_COLUMN = "w-10 text-right max-sm:w-auto";
const CLOCK_COLUMN = "w-24 text-right max-sm:w-auto";

/** The board's column titles, aligned with the rows' fixed columns. */
function ColumnTitles() {
  return (
    <div
      aria-hidden="true"
      className="mt-2 flex gap-4 text-2xs tracking-wide text-subtle-foreground uppercase max-sm:hidden"
    >
      <span className="w-16 shrink-0">Slot</span>
      <span className="flex-1">Pull request · owner</span>
      <span className="flex shrink-0 gap-2 whitespace-nowrap">
        <span className={STATE_COLUMN}>State</span>
        <span className={TURN_COLUMN}>Turn</span>
        <span className={CLOCK_COLUMN}>Due / ETA</span>
      </span>
    </div>
  );
}

/**
 * One slot: at a desk a line of columns under the board's titles; on a phone, where those titles are gone, two lines —
 * its number, state, turn and clock first, then its pull request · owner and what it waits for across the full width.
 */
function SlotLine({ slot, now }: { readonly slot: SlotRow; readonly now: number }) {
  const entry = slotEntry(slot, now);
  const called = entry.state === "called";
  return (
    <li className="flex items-baseline gap-4 py-2 max-sm:grid max-sm:grid-cols-[auto_minmax(0,1fr)] max-sm:gap-x-3 max-sm:gap-y-1">
      <span
        className={`w-16 shrink-0 font-mono text-xl leading-none font-semibold max-sm:w-auto ${called ? "text-ok" : "text-foreground"}`}
      >
        <span className="sr-only">Merge slot</span> {entry.number}
      </span>
      <span className="min-w-0 flex-1 max-sm:col-span-2 max-sm:row-start-2">
        <span className="block truncate max-sm:whitespace-normal max-sm:[overflow-wrap:anywhere]">
          <span className="font-medium text-foreground">
            {slot.pr === null ? null : (
              <>
                <span className="sr-only">Pull request</span>{" "}
              </>
            )}
            {entry.target}
          </span>
          <span className="text-muted-foreground">{` · ${entry.owner}`}</span>
        </span>
        {entry.offDefault === "" ? null : (
          <span className="block text-xs text-subtle-foreground">{`Base ${entry.offDefault}`}</span>
        )}
        {entry.waiting === "" ? null : (
          <span className="block text-xs text-pretty text-subtle-foreground">{entry.waiting}</span>
        )}
      </span>
      <span className="flex shrink-0 items-center gap-2 text-xs whitespace-nowrap max-sm:col-start-2 max-sm:row-start-1 max-sm:flex-wrap max-sm:gap-x-3">
        <span className={STATE_COLUMN}>
          <Badge className={BRACKET_TAG} variant={entry.held ? "outline" : STATE_TONE[entry.state]}>
            {entry.held ? "held" : entry.state}
          </Badge>
        </span>
        {/* With no title above it on a phone, a turn says it is one; a slot out of the order says nothing there. */}
        <span
          className={`${TURN_COLUMN} text-muted-foreground ${entry.place === "—" ? "max-sm:hidden" : ""}`}
        >
          {entry.place === "—" ? null : <span className="sm:hidden">turn </span>}
          {entry.place}
        </span>
        <span className={`${CLOCK_COLUMN} text-muted-foreground`}>{entry.clock}</span>
      </span>
    </li>
  );
}

/**
 * The merge queue as a board under the roles table: what `merge.auto-merge` is (and the one line saying what the move
 * from merge lanes changed, until the option is set), then per repository and base one row per slot in calling order,
 * the order number first, then its pull request (or that none is attached yet), its owner, its state, its turn and its
 * deadline or estimate. A slot whose base is not its repository's default branch says so.
 */
export function SlotBoard({
  slots,
  now,
  autoMerge,
  change,
}: {
  readonly slots: readonly SlotRow[];
  readonly now: number;
  readonly autoMerge: AutoMerge;
  readonly change: string | null;
}) {
  if (slots.length === 0 && change === null) {
    return null;
  }
  return (
    <section aria-label="Merge queue" className="rounded-lg border bg-card px-4 py-3">
      <SectionHeading as="h2" marker tone="foreground">
        Merge queue
      </SectionHeading>
      <p className="mt-1 text-xs text-pretty text-muted-foreground">{autoMergeLine(autoMerge)}</p>
      {change === null ? null : <p className="mt-1 text-xs text-muted-foreground">{change}</p>}
      {slots.length === 0 ? null : <ColumnTitles />}
      {slotQueues(slots).map((queue) => (
        <section aria-label={`Merge slots on ${queue.target}`} className="mt-3" key={queue.target}>
          <h3 className="text-xs font-medium text-muted-foreground">{queue.target}</h3>
          <ol className="mt-1 divide-y divide-border text-sm">
            {queue.slots.map((slot) => (
              <SlotLine key={slot.slot} now={now} slot={slot} />
            ))}
          </ol>
        </section>
      ))}
    </section>
  );
}
