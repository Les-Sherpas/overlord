import { describe, expect, it } from "vitest";
import { type HastNode, markHeadings, slugOf } from "./headings";

describe("slugOf", () => {
  it("is GitHub's fragment for a heading", () => {
    expect(slugOf(" Getting Started! ")).toBe("getting-started");
    expect(slugOf("API: v2 (beta)")).toBe("api-v2-beta");
    expect(slugOf("Été déjà")).toBe("été-déjà");
  });
});

describe("markHeadings", () => {
  it("marks each heading with the slug of its words, leaving other elements alone", () => {
    const heading: HastNode = {
      children: [
        { type: "text", value: "Hello " },
        { children: [{ type: "text", value: "World" }], tagName: "em", type: "element" },
      ],
      tagName: "h2",
      type: "element",
    };
    const paragraph: HastNode = { children: [], tagName: "p", type: "element" };
    markHeadings({ children: [heading, paragraph], type: "root" });
    expect(heading.properties).toEqual({ dataAnchor: "hello-world" });
    expect(paragraph.properties).toBeUndefined();
  });

  it("preserves authored fragments even when numbered headings appear after duplicates", () => {
    const headings = ["Part", "Part", "Part-1", "Part-2", "Part", "Part-1"].map(
      (value): HastNode => ({
        children: [{ type: "text", value }],
        tagName: "h2",
        type: "element",
      }),
    );
    markHeadings({ children: headings, type: "root" });
    expect(headings.map((heading) => heading.properties?.dataAnchor)).toEqual([
      "part",
      "part-3",
      "part-1",
      "part-2",
      "part-4",
      "part-1-1",
    ]);
  });
});
