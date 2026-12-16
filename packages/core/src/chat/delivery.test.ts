import { describe, expect, it } from "vitest";
import {
  DELIVERIES,
  DELIVERY_SAID,
  DELIVERY_SHORT,
  DELIVERY_WORDS,
  type Delivery,
  deliveryOf,
  invertedOf,
  streamingOf,
} from "./delivery";

describe("the destination of a message", () => {
  it("is Queue by default while a turn runs, a new turn (nothing) when idle", () => {
    expect([deliveryOf(null, true), deliveryOf("steer", true), deliveryOf(null, false)]).toEqual([
      "queue",
      "steer",
      null,
    ]);
  });

  it("keeps a chosen Stop & send while the turn runs, and lets it go once the turn does", () => {
    expect([deliveryOf("stop", true), deliveryOf("stop", false)]).toEqual(["stop", null]);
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

  it("names every destination in words, in the under-line and in its short form", () => {
    for (const delivery of DELIVERIES satisfies readonly Delivery[]) {
      expect(DELIVERY_WORDS[delivery]).not.toBe("");
      expect(DELIVERY_SAID[delivery]).not.toBe("");
      expect(DELIVERY_SHORT[delivery]).not.toBe("");
    }
  });
});
