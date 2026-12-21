import { usePanel } from "@overlord/core/panel/context";
import type { SubjectRow } from "@overlord/core/sessions/rows";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";

/**
 * A task's pending ask, as a chip that opens it: the Questions list at it, as the task menu's "Open …'s ask" does (the panel's
 * `openAsk`), for the oldest of its session's asks. A real button, drawn 24px tall beside the 20px state tag on every
 * pointer; on touch an invisible band above and below makes it a 44px target without making the row taller. Nothing
 * without an ask. The row's Status cell and the task's panel both lead with it.
 */
export function AskChip({ row }: { readonly row: SubjectRow }) {
  const { openAsk } = usePanel();
  const [oldest] = row.asks;
  if (oldest === undefined) {
    return null;
  }
  const count = row.asks.length;
  return (
    <Badge
      aria-label={`Asks you: open ${oldest.session}'s ${count === 1 ? "ask" : `oldest ask (${count})`}`}
      className="relative h-6 cursor-pointer overflow-visible hover:border-info pointer-coarse:after:absolute pointer-coarse:after:inset-x-0 pointer-coarse:after:-inset-y-2.5"
      data-slot="task-asks"
      onClick={() => openAsk(oldest)}
      render={<Button variant="bare" />}
      variant="info"
    >
      {count === 1 ? "Asks you" : `Asks you · ${count}`}
    </Badge>
  );
}
