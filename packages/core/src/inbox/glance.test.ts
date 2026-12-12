import type { TodoCounts } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { glanceOf } from "./glance";

const COUNTS: TodoCounts = {
  age: {},
  band: { closed: 40, hand: 2, later: 1, needs: 5 },
  commitment: {},
  level: {},
  source: {},
  state: { ask: 2, error: 1, new: 2 },
};

describe("the Inbox's glance", () => {
  it("counts what needs the owner, what asks them and what failed, from the server's counts", () => {
    expect(glanceOf(COUNTS)).toEqual({ asking: 2, failed: 1, needs: 5 });
  });

  it("reads zero for a state or band the server did not count, and nothing before the first page", () => {
    expect(glanceOf({ ...COUNTS, band: {}, state: {} })).toEqual({
      asking: 0,
      failed: 0,
      needs: 0,
    });
    expect(glanceOf(undefined)).toBeUndefined();
  });
});
