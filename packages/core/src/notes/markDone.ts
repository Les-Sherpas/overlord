import type { PinView } from "@overlord/api/client/types.gen";
import { writePinDone, writePinUndone } from "@overlord/api/notes/pinWrites";
import type { RowMotion } from "../inbox/leaving";
import { ROW_UNDO_MS } from "../inbox/marks";
import { plainLine } from "../markdown/plainLine";
import type { Act } from "../panel/actions";
import { notesText } from "./notes.i18n";

/**
 * A pin's check: the user ends it from the Notes page, as `overlord pin done` would. Its toast offers Undo for as long as a
 * todo row's, which opens the pin again (`overlord pin undone`), its condition and expiry as they were. The row fades out
 * and the ones below close up (`motion`); Undo opens the gap and tints it as it returns.
 */
export function markPinDone(
  pin: Pick<PinView, "id" | "text" | "title">,
  project: string,
  motion: RowMotion | null,
): Act {
  const key = String(pin.id);
  const text = plainLine(pin.title);
  return {
    failed: notesText("markDoneFailed", { text }),
    label: notesText("markedDone", { text }),
    pending: notesText("marking"),
    run: async () => {
      motion?.leave(key);
      await writePinDone(project, pin.id).catch((thrown: unknown) => {
        motion?.settle(key);
        throw thrown;
      });
    },
    undo: {
      failed: notesText("backFailed", { text }),
      label: notesText("back", { text }),
      pending: notesText("bringingBack"),
      run: async () => {
        motion?.restore(key);
        await writePinUndone(project, pin.id);
      },
    },
    undoFor: ROW_UNDO_MS,
  };
}
