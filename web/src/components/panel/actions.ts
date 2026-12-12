import { messageOf } from "@overlord/api/errors";
import { usePanelActionMutation } from "@overlord/api/panel/actions";
import { reasonParts, titleAndBody } from "@overlord/core/notify/words";
import { type Act, doneOf, pendingText } from "@overlord/core/panel/actions";
import { notifications, postNotice } from "@/features/notify/notify";

/**
 * Every panel action goes through here: its outcome in one notice that turns from work in flight into its done
 * receipt (or Undo bar) or into overlordd's refusal, said in words with the raw reason behind Details; the snapshot and
 * the todos refetched once it settles (`usePanelActionMutation`).
 */
export function usePanelActions(project: string): (a: Act) => void {
  // The context is the notice's id, so the outcome replaces the work in flight in place.
  const mutate: (a: Act) => void = usePanelActionMutation<Act, number>(project, {
    onError: (error, a, id) => {
      if (a.inline) {
        if (id !== undefined) {
          notifications.remove(id);
        }
        return;
      }
      const failure = {
        ...reasonParts(messageOf(error)),
        kind: "error" as const,
        title: a.failed === undefined ? "That didn't go through" : `Couldn't ${a.failed}`,
      };
      if (id === undefined) {
        postNotice({ ...failure, area: "Actions" });
      } else {
        notifications.update(id, failure);
      }
    },
    onMutate: (a) => postNotice({ area: "Actions", kind: "loading", title: pendingText(a) }),
    onSuccess: (a, id) => {
      const done = doneOf(a);
      const undo = done.undo;
      const outcome = {
        ...titleAndBody(done.label),
        kind: "success" as const,
        ...(undo === undefined ? {} : { undo: { ms: undo.duration, run: () => mutate(undo.act) } }),
      };
      if (id === undefined) {
        postNotice({ ...outcome, area: "Actions" });
      } else {
        notifications.update(id, outcome);
      }
    },
  });
  return mutate;
}
