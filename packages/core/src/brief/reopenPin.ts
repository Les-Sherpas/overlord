import { writePinUndone } from "@overlord/api/brief/pinWrites";
import type { PinView } from "@overlord/api/client/types.gen";
import { plainLine } from "../markdown/plainLine";
import type { Act } from "../panel/actions";

/** Undo of a note the sweeper closed: the pin is open again in Keep in mind (`overlord pin undone`). */
export function reopenPin(pin: Pick<PinView, "id" | "title">, project: string): Act {
  const text = plainLine(pin.title);
  return {
    failed: `reopen “${text}”`,
    label: `Reopened: ${text}`,
    pending: "Reopening…",
    run: () => writePinUndone(project, pin.id),
  };
}
