import { describe, expect, it } from "vitest";
import type { StringStore } from "../stringStore";
import { createTranscriptDepths } from "./transcriptDepth";

function memoryStore(): StringStore {
  const values = new Map<string, string>();
  return {
    read: (key) => values.get(key) ?? null,
    write: (key, value) => {
      if (value === null) {
        values.delete(key);
      } else {
        values.set(key, value);
      }
      return true;
    },
  };
}

describe("how far back a conversation was loaded", () => {
  it("keeps the deepest page loaded per conversation, across a reload of the store", () => {
    const store = memoryStore();
    const depths = createTranscriptDepths(store);
    depths.keep("perso", "ann", 40);
    depths.keep("perso", "ann", 20);
    depths.keep("perso", "ann", 30);
    expect(depths.depth("perso", "ann")).toBe(20);
    expect(depths.depth("perso", "bob")).toBeNull();
    expect(depths.depth("work", "ann")).toBeNull();
    expect(createTranscriptDepths(store).depth("perso", "ann")).toBe(20);
  });

  it("forgets a conversation that was replaced, for this visit and the next", () => {
    const store = memoryStore();
    const depths = createTranscriptDepths(store);
    depths.keep("perso", "ann", 0);
    depths.forget("perso", "ann");
    expect(depths.depth("perso", "ann")).toBeNull();
    expect(createTranscriptDepths(store).depth("perso", "ann")).toBeNull();
  });

  it("holds for the visit when the store refuses, and ignores a value it cannot read", () => {
    const refusing = createTranscriptDepths({ read: () => "garbage", write: () => false });
    expect(refusing.depth("perso", "ann")).toBeNull();
    refusing.keep("perso", "ann", 10);
    expect(refusing.depth("perso", "ann")).toBe(10);
  });

  it("reads the store again once the visit is cleared", () => {
    const store = memoryStore();
    const depths = createTranscriptDepths(store);
    depths.keep("perso", "ann", 10);
    store.write('overlord.transcript-depth:["perso","ann"]', null);
    expect(depths.depth("perso", "ann")).toBe(10);
    depths.clearVisit();
    expect(depths.depth("perso", "ann")).toBeNull();
  });
});
