import { describe, expect, it } from "vitest";
import { memoryFilter, memorySearch, memorySearchOf } from "./routeSearch";

describe("the Memory page's search", () => {
  it("reads defaults from an empty URL and drops what it does not know", () => {
    expect(memoryFilter(memorySearch.parse({}))).toEqual({
      range: "any",
      searched: "",
      sources: [],
    });
    const odd = memorySearch.parse({ q: 7, range: "forever", source: "pin,bogus,subject" });
    expect(memoryFilter(odd)).toEqual({ range: "any", searched: "", sources: ["subject", "pin"] });
  });

  it("round-trips a filter through the URL, leaving defaults out so Back and a link restore it", () => {
    const filter = { range: "week", searched: "login loop", sources: ["retain", "note"] } as const;
    const search = memorySearchOf(filter);
    expect(search).toEqual({ q: "login loop", range: "week", source: "note,retain" });
    expect(memoryFilter(memorySearch.parse(search))).toEqual({
      ...filter,
      sources: ["note", "retain"],
    });
    expect(memorySearchOf({ range: "any", searched: "", sources: [] })).toEqual({
      q: undefined,
      range: undefined,
      source: undefined,
    });
  });
});
