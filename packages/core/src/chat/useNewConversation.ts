import { messageOf } from "@overlord/api/errors";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { chatText } from "./chat.i18n";

export type NewConversation = {
  /** `/new` was asked on a session holding a ticket and waits on the user's yes: its agent loses that ticket's context. */
  readonly confirming: boolean;
  readonly setConfirming: (confirming: boolean) => void;
  /** The slug of the ticket the session holds: what the confirmation names; null when it holds none. */
  readonly ticket: string | null;
  /** The user said yes: the new conversation starts. */
  readonly confirm: () => void;
  readonly starting: boolean;
  /** `/new` typed or picked: starts at once, or asks first when the session holds a ticket. */
  readonly request: () => void;
};

/** The refusal `/new` gives while a turn runs: the page never aborts a turn for it. */
export const newWhileBusy = (): string => chatText("newWhileBusy");

/**
 * A `/new` asked, confirmed when the session holds a ticket, then run through `startNew`; a refusal or failure goes to
 * `report`, a success to `onStarted`. A turn running (`busy`) refuses it without calling `startNew`.
 */
export function useNewConversation({
  busy,
  onStarted,
  report,
  startNew,
  ticket,
}: {
  readonly startNew: () => Promise<unknown>;
  readonly report: (error: string | null) => void;
  readonly onStarted: () => void;
  readonly busy: boolean;
  readonly ticket: string | null;
}): NewConversation {
  const [confirming, setConfirming] = useState(false);
  const run = useMutation({
    mutationFn: startNew,
    onError: (thrown) => report(messageOf(thrown)),
    onSuccess: onStarted,
  });
  return {
    confirm: () => {
      setConfirming(false);
      run.mutate();
    },
    confirming,
    request: () => {
      if (busy) {
        report(newWhileBusy());
      } else if (ticket === null) {
        run.mutate();
      } else {
        setConfirming(true);
      }
    },
    setConfirming,
    starting: run.isPending,
    ticket,
  };
}
