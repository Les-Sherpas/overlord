import { Kbd } from "@/components/atoms/Kbd";
import { SHIFT } from "./keys";

/**
 * The other keys the idle bar offers after "Enter starts a new turn": a new line, commands, files, tickets, dashboard items. Drawn on
 * the under-line's right where there is room, the last ones leaving first as the line narrows (so the sentence on the
 * left is never cut), and cut entirely on a phone, where the box and the buttons do the job.
 */
export function KeyHints({ tickets }: { readonly tickets: string }) {
  return (
    <span className="flex items-center gap-1">
      <Kbd variant="hint">{SHIFT}Enter</Kbd> new line
      <span aria-hidden="true">·</span>
      <Kbd variant="hint">/</Kbd> commands
      <span className="contents @max-[640px]:hidden">
        <span aria-hidden="true">·</span>
        <Kbd variant="hint">@</Kbd> files
      </span>
      <span className="contents @max-[800px]:hidden">
        <span aria-hidden="true">·</span>
        <Kbd variant="hint">$</Kbd> {tickets}
        <span aria-hidden="true">·</span>
        <Kbd variant="hint">%</Kbd> dashboard
      </span>
    </span>
  );
}
