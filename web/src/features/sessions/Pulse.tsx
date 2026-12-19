import type { Vocab } from "@overlord/api/vocab";
import type { PulseClass, Pulse as PulseTally } from "@overlord/core/sessions/attention";
import { word } from "@overlord/core/vocab";
import type { ReactNode } from "react";
import { StatStrip } from "@/components/molecules/StatStrip";

/**
 * The line over the Tasks table that answers the owner's first question — is anything stuck? — before they read a
 * row: how many open tasks, and how many of them work, wait on the owner, are stuck or are down, each in the tone its
 * row wears. Nothing stuck says so in neutral words; a tone only appears on a class that has a member.
 */
export function Pulse({
  pulse,
  vocab,
  lit,
  onLight,
  middle,
  end,
}: {
  readonly pulse: PulseTally;
  readonly vocab: Vocab;
  /** The class the Graph view has lit, when it is showing. */
  readonly lit?: PulseClass | null | undefined;
  /** Lights a class's tasks in the Graph view; absent where no graph is showing, and the counts stay plain text. */
  readonly onLight?: ((c: PulseClass) => void) | undefined;
  /** Controls in the strip's empty middle, and at its right end (the Graph view's Group by and legend). */
  readonly middle?: ReactNode | undefined;
  readonly end?: ReactNode | undefined;
}) {
  const calm = pulse.down === 0 && pulse.stuck === 0 && pulse.asking === 0;
  const pick = (c: PulseClass) =>
    onLight === undefined ? {} : { onSelect: () => onLight(c), selected: lit === c };
  return (
    <StatStrip
      label={`${word(vocab, "ticket", { sentence: true })} pulse`}
      lead={`${pulse.open} open ${word(vocab, "ticket", { count: pulse.open })}`}
      end={end}
      middle={middle}
      note={calm && pulse.open > 0 ? <span>nothing is stuck</span> : null}
      parts={[
        { count: pulse.down, label: "down", tone: "destructive", ...pick("down") },
        { count: pulse.stuck, label: "stuck", tone: "warn", ...pick("stuck") },
        { count: pulse.asking, label: "asking you", tone: "info", ...pick("asking") },
        { count: pulse.working, label: "working", tone: "ok", ...pick("working") },
      ]}
    />
  );
}
