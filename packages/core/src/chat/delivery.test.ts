import { describe, expect, it } from "vitest";
import { DELIVERIES, deliveryOf, invertedOf, streamingOf } from "./delivery";

describe("the destination of a message", () => {
  it("is Queue by default while a turn runs, a new turn (nothing) when idle", () => {
    expect([deliveryOf(null, true), deliveryOf("steer", true), deliveryOf(null, false)]).toEqual([
      "queue",
      "steer",
      null,
    ]);
  });

  it("carries the agent's streaming behaviour: Queue is followUp, Steer and Stop & send steer, a new turn none", () => {
    expect(DELIVERIES.map((delivery) => [delivery, streamingOf(delivery)] as const)).toEqual([
      ["steer", "steer"],
      ["queue", "followUp"],
      ["stop", "steer"],
    ]);
    expect(streamingOf(null)).toBeUndefined();
  });

  it("inverts for Ctrl+Enter or ⌘Enter: Queue steers, Steer and Stop & send queue", () => {
    expect((["steer", "queue", "stop"] as const).map(invertedOf)).toEqual([
      "queue",
      "steer",
      "queue",
    ]);
  });
});
