import { zTodo } from "@overlord/api/client/zod.gen";
import { describe, expect, it } from "vitest";
import { chipSummary, inboxDims, sameValues } from "./filters";

const VOCAB = { "state.todo.delegating": { many: "delegating", one: "delegating" } };
const stateDim = () => {
  const dim = inboxDims(VOCAB, undefined).find((d) => d.id === "state");
  if (dim === undefined) {
    throw new Error("the bar has a State filter");
  }
  return dim;
};

describe("the State filter", () => {
  it("offers every state overlordd's todo schema holds, so no state is a todo the user cannot filter on", () => {
    expect([...stateDim().values].sort()).toEqual([...zTodo.shape.state.options].sort());
  });

  it("names a delegating todo's state with the workspace's word", () => {
    expect(stateDim().name("delegating")).toBe("delegating");
  });
});

describe("a filter button's summary", () => {
  const band = () => {
    const dim = inboxDims(VOCAB, undefined).find((d) => d.id === "band");
    if (dim === undefined) {
      throw new Error("the bar has an Attention filter");
    }
    return dim;
  };

  it("names the first chosen value in the filter's order and counts the rest, never `N selected`", () => {
    expect(chipSummary(band(), ["later", "hand", "needs"])).toBe("Needs you +2");
    expect(chipSummary(band(), ["hand"])).toBe("In hand");
    expect(chipSummary(band(), [])).toBe("All");
  });

  it("sees a filter on its default values, in any order, as not narrowing the view", () => {
    expect(sameValues(["later", "needs", "hand"], ["needs", "hand", "later"])).toBe(true);
    expect(sameValues(["needs"], ["needs", "hand", "later"])).toBe(false);
    expect(sameValues([], undefined)).toBe(true);
  });
});
