import { usePanel } from "@overlord/core/panel/context";
import type { SubjectRow } from "@overlord/core/sessions/rows";
import { Badge } from "@/components/ui/badge";
import { askChipText } from "./AskChip.i18n";

/**
 * A task's pending ask, as a chip that opens it: the answer dialog the task menu's "Answer …'s ask" opens (the panel's
 * `answer`), for the oldest of its session's asks. A real button, drawn 24px tall beside the 20px state tag on every
 * pointer; on touch an invisible band above and below makes it a 44px target without making the row taller. Nothing
 * without an ask. The row's Status cell and the task's panel both lead with it.
 */
export function AskChip({ row }: { readonly row: SubjectRow }) {
  const { answer } = usePanel();
  const [oldest] = row.asks;
  if (oldest === undefined) {
    return null;
  }
  const count = row.asks.length;
  return (
    <Badge
      aria-label={
        count === 1
          ? askChipText("label", { session: oldest.session })
          : askChipText("labelOldest", { n: count, session: oldest.session })
      }
      className="relative h-6 cursor-pointer overflow-visible hover:border-info pointer-coarse:after:absolute pointer-coarse:after:inset-x-0 pointer-coarse:after:-inset-y-2.5"
      data-slot="task-asks"
      onClick={() => answer(oldest)}
      render={<button type="button" />}
      variant="info"
    >
      {count === 1 ? askChipText("asksYou") : askChipText("asksYouCount", { n: count })}
    </Badge>
  );
}
