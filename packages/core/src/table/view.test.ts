import { describe, expect, it } from "vitest";
import { fromToggle, readView, type View, writeView } from "./view";

/** A list page's view with nothing in its URL. */
const DEFAULTS: View = {
  filters: {},
  group: "band",
  q: "",
  sort: [{ desc: false, id: "order" }],
};

describe("a list page's view in the URL", () => {
  it("reads a filter value left with a stray % as written, rather than failing the page", () => {
    expect(readView({ f: "state:%" }, DEFAULTS).filters).toEqual({ state: ["%"] });
  });

  it("keeps a filter on the empty value through the URL, and a real ~ apart from it", () => {
    const view = { ...DEFAULTS, filters: { model: ["", "~"] } };
    const search = writeView(view, DEFAULTS);
    expect(search.f).toBe("model:~,%7E");
    expect(readView(search, DEFAULTS).filters).toEqual({ model: ["", "~"] });
  });

  it("round-trips search, filters, sort and grouping, leaving the defaults out", () => {
    const view = {
      filters: { source: ["slack", "gmail work"] },
      group: null,
      q: "cir",
      sort: [
        { desc: true, id: "age" },
        { desc: false, id: "level" },
      ],
    };
    const search = writeView(view, DEFAULTS);
    expect(search).toEqual({
      f: "source:slack,gmail%20work",
      group: "none",
      q: "cir",
      sort: "-age,level",
    });
    expect(readView(search, DEFAULTS)).toEqual(view);
    expect(writeView(DEFAULTS, DEFAULTS)).toEqual({
      f: undefined,
      group: undefined,
      q: undefined,
      sort: undefined,
    });
  });

  it("opens a link from before a Show toggle became a filter with no filter, its own filters kept", () => {
    expect(fromToggle({ closed: 1, project: "/p", q: "x" }, "closed")).toEqual({
      f: "",
      project: "/p",
      q: "x",
    });
    expect(fromToggle({ closed: 1, f: "status:paused" }, "closed")).toEqual({
      f: "status:paused",
    });
    expect(fromToggle({ f: "status:paused" }, "closed")).toEqual({ f: "status:paused" });
  });
});
