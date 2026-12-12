import type { Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import { fallbacksOf } from "./fallbacks";

const FALLBACK = {
  back: "claude-opus",
  configured: "claude-opus",
  model: "gpt-5",
  reason: "Anthropic answered 529",
  session: "Ann",
  since: "2026-12-05T10:00:00Z",
  slug: "BF",
};

/** The fixture with Ann on the fallback and Bob's fallback written as null. */
function snapshot(): Snapshot {
  return snapshotOf({
    ...fixture,
    table: {
      ...fixture.table,
      sessions: fixture.table.sessions.map((s) =>
        s.name === "Ann" ? { ...s, fallback: FALLBACK } : { ...s, fallback: null },
      ),
    },
  });
}

describe("fallbacksOf", () => {
  it("names none before the snapshot is read", () => {
    expect(fallbacksOf(undefined).size).toBe(0);
  });

  it("names each session on the fallback, by name, and no session whose fallback is null", () => {
    const fallbacks = fallbacksOf(snapshot());
    expect([...fallbacks.keys()]).toEqual(["Ann"]);
    expect(fallbacks.get("Ann")).toMatchObject({ model: "gpt-5", slug: "BF" });
    expect(fallbacksOf(snapshotOf(fixture)).size).toBe(0);
  });
});
