import type { TranscriptEntry } from "@overlord/api/events";
import { describe, expect, it } from "vitest";
import { unanchoredKey, withUnanchoredLenses } from "./lens-unanchored";

const AT = Date.UTC(2026, 11, 19, 14, 0);

function said(role: TranscriptEntry["role"], at: number): TranscriptEntry {
  return { at, id: `${role}-${at}`, key: `${role}:${at}`, role, text: role, ts: null };
}

const stored = (id: string, at: number) => ({ created_ts: at / 1000, id, title: `Lens ${id}` });

const ENTRIES = [said("user", AT), said("assistant", AT + 10_000), said("user", AT + 20_000)];

const keys = (entries: readonly TranscriptEntry[]) => entries.map((e) => e.key);

describe("a chat lens no lens_set call anchors", () => {
  it("is drawn before the first entry written after it was first set", () => {
    const out = withUnanchoredLenses(ENTRIES, ENTRIES, [stored("diag", AT + 15_000)], true);
    expect(keys(out)).toEqual([
      `user:${AT}`,
      `assistant:${AT + 10_000}`,
      "lens:diag",
      `user:${AT + 20_000}`,
    ]);
    expect(out[2]).toMatchObject({
      lens: { id: "diag", title: "Lens diag" },
      role: "lens",
      at: AT + 15_000,
    });
  });

  it("set after every entry is drawn last", () => {
    const out = withUnanchoredLenses(ENTRIES, ENTRIES, [stored("late", AT + 60_000)], true);
    expect(keys(out).at(-1)).toBe(unanchoredKey("late"));
  });

  it("is not drawn twice when a lens_set call of the chat draws it, persisted or live", () => {
    const call: TranscriptEntry = {
      ...said("lens", AT + 5_000),
      call: { id: "c1", name: "mcp__overlord_lens_set" },
      lens: { id: "diag", title: "Lens diag" },
    };
    const entries = [...ENTRIES, call];
    expect(withUnanchoredLenses(entries, entries, [stored("diag", AT + 5_000)], true)).toBe(
      entries,
    );
    expect(
      withUnanchoredLenses(ENTRIES, [...ENTRIES, call], [stored("diag", AT + 5_000)], true),
    ).toBe(ENTRIES);
  });

  it("set before the first entry held waits for the page above while there is one", () => {
    const lenses = [stored("old", AT - 60_000), stored("new", AT + 15_000)];
    expect(keys(withUnanchoredLenses(ENTRIES, ENTRIES, lenses, false))).not.toContain("lens:old");
    expect(keys(withUnanchoredLenses(ENTRIES, ENTRIES, lenses, false))).toContain("lens:new");
    expect(keys(withUnanchoredLenses(ENTRIES, ENTRIES, lenses, true))[0]).toBe("lens:old");
  });
});
