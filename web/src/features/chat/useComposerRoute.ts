import type { PromptBody } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { type Delivery, deliveryOf, streamingOf } from "@overlord/core/chat/delivery";
import { useArmedStop } from "@overlord/core/chat/useArmedStop";
import { useState } from "react";
import { composerText } from "./composer.i18n";

/** How `useSend`'s `send` is called: the text, how it streams, and what runs once the agent admitted it. */
type Send = (
  raw: string,
  streaming: PromptBody["streamingBehavior"],
  admitted?: (message: string) => void,
) => boolean;

/**
 * Where the composer's next message goes and the two-press stop: the destination the route control chose (it lasts one
 * message, and a turn's end drops it), the armed stop, and the presses that send or stop.
 */
export function useComposerRoute({
  abort,
  busy,
  deliver,
  empty,
  send,
  setError,
  text,
}: {
  readonly abort: () => Promise<unknown>;
  readonly busy: boolean;
  readonly deliver: (message: string, queue: "steering" | "followUp") => Promise<unknown>;
  /** Nothing is written or cited: Stop & send then stops the turn. */
  readonly empty: boolean;
  readonly send: Send;
  readonly setError: (error: string | null) => void;
  readonly text: string;
}) {
  // The destination chosen by clicking the route control; Stop & send lasts one message, so a send clears it back.
  const [chosen, setChosen] = useState<Delivery | null>(null);
  // A send chosen through the route goes once: Stop & send is not a mode, so the turn after this one defaults to Queue.
  const [wasBusy, setWasBusy] = useState(busy);
  if (wasBusy !== busy) {
    setWasBusy(busy);
    if (!busy) {
      setChosen(null);
    }
  }
  const route = deliveryOf(chosen, busy);
  const { armed: held, armOrStop, disarm } = useArmedStop(abort, setError);
  // An arm stands only while it still means what its first press said: a turn runs, and the button's arm only while the
  // route is still Stop & send. Otherwise it is taken back in this render, before the stale hint could show.
  const armed = held !== null && busy && (held !== "button" || route === "stop") ? held : null;
  if (held !== null && armed === null) {
    disarm();
  }

  /**
   * Sends `raw` to `delivery`, and goes back to the default destination only once it went (a refusal keeps the user's
   * choice). Stop & send enters the message as a steer and, once the agent took it, delivers it with the server's atomic
   * abort-and-prompt: the turn is never stopped for a message that did not go.
   */
  const deliverTo = (raw: string, delivery: Delivery | null) => {
    const admitted =
      delivery === "stop"
        ? (message: string) => {
            deliver(message, "steering").catch((thrown: unknown) => setError(messageOf(thrown)));
          }
        : undefined;
    if (send(raw, streamingOf(delivery), admitted) && raw === text) {
      setChosen(null);
    }
  };
  // Stop & send with nothing to send is the stop itself: its first press arms, its second stops the turn.
  const press = () => {
    if (route === "stop" && empty) {
      armOrStop("button");
    } else {
      deliverTo(text, route);
    }
  };
  const armLine =
    armed === "key"
      ? composerText("pressEscAgain")
      : armed === "button"
        ? composerText("pressAgain")
        : null;
  return { armLine, armOrStop, armed, deliverTo, press, route, setChosen };
}
