import type { Vocab } from "@overlord/api/vocab";
import type { Pulse as PulseTally } from "@overlord/core/sessions/attention";
import { word } from "@overlord/core/vocab";
import { StatSegment, StatStrip } from "@/components/molecules/StatStrip";

/**
 * The line over the Tasks table that answers the owner's first question — is anything stuck? — before they read a
 * row: how many open tasks, and how many of them work, wait on the owner, are stuck or are down, each in the tone its
 * row wears. Nothing stuck says so in neutral words; a tone only appears on a class that has a member.
 */
export function Pulse({ pulse, vocab }: { readonly pulse: PulseTally; readonly vocab: Vocab }) {
  const calm = pulse.down === 0 && pulse.stuck === 0 && pulse.asking === 0;
  return (
    <StatStrip
      label={`${word(vocab, "ticket", { sentence: true })} pulse`}
      lead={`${pulse.open} open ${word(vocab, "ticket", { count: pulse.open })}`}
      note={calm && pulse.open > 0 ? <span>nothing is stuck</span> : null}
    >
      <StatSegment count={pulse.down} label="down" tone="destructive" />
      <StatSegment count={pulse.stuck} label="stuck" tone="warn" />
      <StatSegment count={pulse.asking} label="asking you" tone="info" />
      <StatSegment count={pulse.working} label="working" tone="ok" />
    </StatStrip>
  );
}
