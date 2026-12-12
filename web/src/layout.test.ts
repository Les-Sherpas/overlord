/**
 * Pages are fluid: a page, pane or content column takes the whole width between the page's fixed margins, never a
 * centred fixed-width column (`max-w-*` with `mx-auto`). A cap stays legitimate on a control (a dialog, an input, a
 * chat bubble, the login card), which is never centred this way, and on the chat's reading column, whose cap is a line
 * length in characters (`--measure`, docs/research/chat-readability.md), not a page width.
 */
import { describe, expect, it } from "vitest";

const SOURCES: Record<string, string> = import.meta.glob(
  ["./**/*.tsx", "!./client/**", "!./**/*.test.tsx"],
  { eager: true, import: "default", query: "?raw" },
);

/** Every string literal holding both `mx-auto` and a `max-w-` class not capped at the reading measure, as `file:line`. */
function centredColumns(file: string, code: string): string[] {
  return code.split("\n").flatMap((line, i) => {
    const strings = line.match(/"[^"]*"|`[^`]*`/gu) ?? [];
    return strings.some(
      (s) =>
        /(^|[\s"`])mx-auto([\s"`]|$)/u.test(s) &&
        /\bmax-w-/u.test(s) &&
        !/\bmax-w-(\(--measure\)|\[calc\(var\(--measure\))/u.test(s),
    )
      ? [`${file}:${i + 1}`]
      : [];
  });
}

describe("page layout", () => {
  it("catches a centred fixed-width column", () => {
    expect(centredColumns("x.tsx", '<div className="mx-auto flex max-w-4xl">')).toEqual([
      "x.tsx:1",
    ]);
    expect(centredColumns("x.tsx", '<Card className="w-full max-w-sm">')).toEqual([]);
    expect(centredColumns("x.tsx", '<div className="mx-auto max-w-(--measure)">')).toEqual([]);
    expect(
      centredColumns("x.tsx", '<div className="mx-auto max-w-[calc(var(--measure)+3rem)]">'),
    ).toEqual([]);
  });

  it("reads every source", () => {
    expect(Object.keys(SOURCES).length).toBeGreaterThan(10);
  });

  it("draws no page as a centred fixed-width column", () => {
    expect(Object.entries(SOURCES).flatMap(([file, code]) => centredColumns(file, code))).toEqual(
      [],
    );
  });
});
