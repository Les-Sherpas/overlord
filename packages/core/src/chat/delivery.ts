import type { PromptBody } from "@overlord/api/client/types.gen";

/**
 * Where the composer's next message goes while a turn runs: into the running turn at its next step (`steer`), after it
 * ends (`queue`), or by stopping it and starting the next with the message (`stop`). Idle, the only destination is a new
 * turn, and its prompt carries no streaming behaviour at all (`deliveryOf` is null).
 */
export type Delivery = "steer" | "queue" | "stop";

/** Every destination, in the order the route control draws them. */
export const DELIVERIES = ["steer", "queue", "stop"] as const;

/** Where Enter sends while a turn runs until the route control chooses otherwise: after the turn. */
export const DEFAULT_DELIVERY: Delivery = "queue";

export const DELIVERY_WORDS: Readonly<Record<Delivery, string>> = {
  queue: "Queue",
  steer: "Steer",
  stop: "Stop & send",
};

/** How the under-line says it: the words that follow "Enter ", the destination's own emphasised. */
export const DELIVERY_SAID: Readonly<Record<Delivery, string>> = {
  queue: "queues after this turn",
  steer: "steers the running turn at its next step",
  stop: "stops this turn, and starts the next with your message",
};

/** The same in the fewest words: a phone's under-line cuts the sentence down to this. */
export const DELIVERY_SHORT: Readonly<Record<Delivery, string>> = {
  queue: "queues",
  steer: "steers",
  stop: "stops and sends",
};

/** The streaming behaviour a destination's prompt carries; a new turn (null) carries none. */
export function streamingOf(delivery: Delivery | null): PromptBody["streamingBehavior"] {
  if (delivery === null) {
    return undefined;
  }
  // Queue is the agent's `followUp`: it runs once the running turn ends. Stop & send enters as a steer, which the
  // composer then takes out and delivers with the server's atomic abort-and-prompt (`/queued/deliver`).
  return delivery === "queue" ? "followUp" : "steer";
}

/** What `Ctrl+Enter` (`⌘Enter`) does instead of Enter: Queue becomes Steer, any other destination becomes Queue. */
export function invertedOf(delivery: Delivery): Delivery {
  return delivery === "queue" ? "steer" : "queue";
}

/** The destination the route control shows checked: the chosen one, else Queue, while a turn runs; null when idle. */
export function deliveryOf(chosen: Delivery | null, busy: boolean): Delivery | null {
  return busy ? (chosen ?? DEFAULT_DELIVERY) : null;
}
