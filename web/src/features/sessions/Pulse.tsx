import type { Vocab } from "@overlord/api/vocab";
import type { Pulse as PulseTally } from "@overlord/core/sessions/attention";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { pulseText } from "./Pulse.i18n";

/** One class of the tally: a square in its tone, the count and its word. A class with nothing in it draws nothing. */
export function Segment({
  count,
  tone,
  label,
}: {
  readonly count: number;
  readonly tone: string;
  readonly label: string;
}) {
  if (count === 0) {
    return null;
  }
  return (
    <li className="flex items-center gap-1.5">
      <span aria-hidden="true" className={cn("size-2 rounded-[1px]", tone)} />
      <span className="font-medium text-foreground tabular-nums">{count}</span>
      <span>{label}</span>
    </li>
  );
}

/**
 * The line over the Tasks table that answers the owner's first question — is anything stuck? — before they read a
 * row: how many open tasks, and how many of them work, wait on the owner, are stuck or are down, each in the tone its
 * row wears. Nothing stuck says so in neutral words; a tone only appears on a class that has a member.
 */
export function Pulse({ pulse, vocab }: { readonly pulse: PulseTally; readonly vocab: Vocab }) {
  const calm = pulse.down === 0 && pulse.stuck === 0 && pulse.asking === 0;
  return (
    <section
      aria-label={pulseText("label", { ticket: word(vocab, "ticket", { sentence: true }) })}
      className="flex min-h-8 flex-wrap items-center gap-x-5 gap-y-1 rounded-md border bg-card px-3 py-1.5 text-xs text-muted-foreground"
    >
      <span className="text-foreground tabular-nums">
        {pulseText("open", {
          n: pulse.open,
          tickets: word(vocab, "ticket", { count: pulse.open }),
        })}
      </span>
      <ul className="flex flex-wrap items-center gap-x-4 gap-y-1">
        <Segment count={pulse.down} label={pulseText("down")} tone="bg-destructive-core" />
        <Segment count={pulse.stuck} label={pulseText("stuck")} tone="bg-warn-core" />
        <Segment count={pulse.asking} label={pulseText("asking")} tone="bg-info-core" />
        <Segment count={pulse.working} label={pulseText("working")} tone="bg-ok-core" />
      </ul>
      {calm && pulse.open > 0 ? <span>{pulseText("calm")}</span> : null}
    </section>
  );
}
