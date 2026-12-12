import { describe, expect, it } from "vitest";
import { remarkLineBreaks } from "./lineBreaks";

type Node = { type: string; value?: string; children?: Node[] };

function run(tree: Node): Node {
  remarkLineBreaks()(tree);
  return tree;
}

describe("remarkLineBreaks", () => {
  it("turns each newline of a paragraph's text into a break between its lines", () => {
    const tree = run({
      children: [{ children: [{ type: "text", value: "one\ntwo\nthree" }], type: "paragraph" }],
      type: "root",
    });
    expect(tree.children?.[0]?.children).toEqual([
      { type: "text", value: "one" },
      { type: "break" },
      { type: "text", value: "two" },
      { type: "break" },
      { type: "text", value: "three" },
    ]);
  });

  it("reaches text inside emphasis and list items, and leaves code's value whole", () => {
    const code = { type: "inlineCode", value: "a\nb" };
    const tree = run({
      children: [
        {
          children: [
            {
              children: [{ children: [{ type: "text", value: "x\ny" }], type: "strong" }, code],
              type: "paragraph",
            },
          ],
          type: "listItem",
        },
      ],
      type: "root",
    });
    const para = tree.children?.[0]?.children?.[0];
    expect(para?.children?.[0]?.children).toEqual([
      { type: "text", value: "x" },
      { type: "break" },
      { type: "text", value: "y" },
    ]);
    expect(para?.children?.[1]).toBe(code);
  });
});
