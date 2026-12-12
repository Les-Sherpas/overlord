import {
  BLOCK,
  COLOURS,
  type HighlightReply,
  type TokenLine,
} from "@overlord/core/files/highlight/protocol";
import typescript from "@shikijs/langs/typescript";
import { createCssVariablesTheme, createHighlighterCore } from "shiki/core";
import { createJavaScriptRegexEngine } from "shiki/engine/javascript";
import { describe, expect, it } from "vitest";
import { blocksOf, serve } from "./tokenize";

const hl = await createHighlighterCore({
  engine: createJavaScriptRegexEngine(),
  langs: [typescript],
  themes: [createCssVariablesTheme({ name: "panel", variablePrefix: "--hl-" })],
});

/** A template literal opened on block 1's last line and closed on block 2's first. */
const SPLIT = `${"const a = 1;\n".repeat(BLOCK - 1)}const s = \`open\n still in the string\`;\nconst b = 2;\n`;

/** The first line of `text`, tokenized alone. */
function firstLine(text: string): TokenLine {
  return [...blocksOf(hl, text, "typescript")].at(0)?.at(0) ?? [];
}

describe("blocksOf", () => {
  it("blocks the file by BLOCK lines and keeps every character", () => {
    const blocks = [...blocksOf(hl, SPLIT, "typescript")];
    expect(blocks.map((block) => block.length)).toEqual([BLOCK, 2]);
    const text = blocks
      .flat()
      .map((line) => line.map(([part]) => part).join(""))
      .join("\n");
    expect(text).toBe(SPLIT.slice(0, -1));
  });

  it("carries the grammar across a block boundary", () => {
    // Without the carried state, block 2 would start outside the template literal and colour its text as code.
    const [first, second] = [...blocksOf(hl, SPLIT, "typescript")];
    const opened = first?.at(-1)?.find(([part]) => part.includes("open"))?.[1];
    const inside = second?.at(0)?.find(([part]) => part.includes("still"))?.[1];
    expect(inside).toBeDefined();
    expect(inside).toBe(opened);
  });

  it("colours keywords, strings and comments by the theme's variables", () => {
    const named = firstLine('const x = "y"; // z').map(([part, colour]) => [
      part.trim(),
      COLOURS[colour],
    ]);
    expect(named).toContainEqual(["const", "token-keyword"]);
    expect(
      named.some(([part, name]) => part?.includes("y") && name === "token-string-expression"),
    ).toBe(true);
    expect(named.some(([part, name]) => part?.includes("// z") && name === "token-comment")).toBe(
      true,
    );
  });

  it("leaves a line over 5000 characters as one uncoloured token", () => {
    const long = `const x = "${"a".repeat(6000)}";`;
    expect(firstLine(long)).toEqual([[long, 0]]);
  });
});

describe("serve", () => {
  it("posts every block in order, the last marked", async () => {
    const replies: HighlightReply[] = [];
    await serve((reply) => replies.push(reply))({ id: 1, lang: "typescript", text: SPLIT });
    expect(replies.map((reply) => ("index" in reply ? [reply.index, reply.last] : reply))).toEqual([
      [0, false],
      [1, true],
    ]);
  });

  it("stops a cancelled request between blocks", async () => {
    const replies: HighlightReply[] = [];
    const handle = serve((reply) => {
      replies.push(reply);
      void handle({ cancel: true, id: 1 });
    });
    await handle({ id: 1, lang: "typescript", text: SPLIT });
    expect(replies).toHaveLength(1);
  });
});
