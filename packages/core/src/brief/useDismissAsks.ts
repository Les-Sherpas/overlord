import type { AskJson } from "@overlord/api/client/types.gen";
import { useState } from "react";
import { answerAskOrThrow } from "../home/answerAsk";
import { usePanel } from "../panel/context";

/**
 * Dismissing questions unanswered, as the ask dialog's Dismiss does, under one toast: one after the other, a refusal
 * stopping there with the ones before it staying dismissed. `dismissing` holds the ids still in flight, so their rows
 * cannot post twice before the snapshot drops them.
 */
export function useDismissAsks(main: string) {
  const { act } = usePanel();
  const [dismissing, setDismissing] = useState<ReadonlySet<number>>(new Set());
  const dismiss = (gone: readonly AskJson[]) => {
    const marked = (on: boolean) =>
      setDismissing((was) => {
        const next = new Set(was);
        for (const ask of gone) {
          if (on) {
            next.add(ask.id);
          } else {
            next.delete(ask.id);
          }
        }
        return next;
      });
    const one = gone.length === 1;
    act({
      label: one ? `Dismissed ${main}'s ask` : `Dismissed ${gone.length} of ${main}'s asks`,
      pending: one ? `Dismissing ${main}'s ask…` : `Dismissing ${gone.length} asks…`,
      run: async () => {
        marked(true);
        try {
          for (const ask of gone) {
            await answerAskOrThrow(ask, { cancelled: true });
          }
        } finally {
          marked(false);
        }
      },
    });
  };
  return { dismiss, dismissing };
}
