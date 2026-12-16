import type { PinView } from "@overlord/api/client/types.gen";
import { writePinUndone } from "@overlord/api/notes/pinWrites";
import { plainLine } from "../markdown/plainLine";
import type { Act } from "../panel/actions";

/** Undo of a note that ended: the pin is open again on the Notes page (`overlord pin undone`). */
export function reopenPin(pin: Pick<PinView, "id" | "title">, project: string): Act {
  const text = plainLine(pin.title);
  return {
    failed: `reopen “${text}”`,
    label: `Reopened: ${text}`,
    pending: "Reopening…",
    run: () => writePinUndone(project, pin.id),
  };
}
