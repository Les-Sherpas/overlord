import { describe, expect, test as it } from "bun:test";
import {
  combinedRows,
  isTestFunction,
  lcovRows,
  percent,
  productFiles,
  rustRows,
  testSpans,
  unitOfRustFile,
  webRows,
  webUnitOf,
} from "./coverage-table.ts";

function counter(covered: number, count: number) {
  return { count, covered };
}
function file(filename: string, covered: number, count: number) {
  return {
    filename,
    summary: {
      functions: counter(covered, count),
      lines: counter(covered, count),
      regions: counter(covered, count),
    },
  };
}

describe("the Rust table", () => {
  it("names the crate, and the module for the overlord crate", () => {
    expect(unitOfRustFile("/w/crates/overlord-core/src/guard/rules.rs")).toBe("overlord-core");
    expect(unitOfRustFile("/w/crates/overlord/src/swarm/mod.rs")).toBe("overlord/swarm");
    expect(unitOfRustFile("/w/crates/overlord/src/sha.rs")).toBe("overlord/sha");
    expect(unitOfRustFile("/rustc/library/core/src/fmt.rs")).toBeNull();
  });

  it("sums files into crates, modules and a total, largest first", () => {
    const rows = rustRows([
      file("/w/crates/overlord/src/swarm/a.rs", 90, 100),
      file("/w/crates/overlord/src/swarm/b.rs", 10, 100),
      file("/w/crates/overlord/src/todo/a.rs", 50, 50),
      file("/w/crates/overlord-db/src/lib.rs", 8, 10),
      file("/rustc/library/core/src/fmt.rs", 0, 1000),
    ]);
    expect(rows.crates.map((r) => r.name)).toEqual(["overlord", "overlord-db"]);
    expect(rows.modules.map((r) => [r.name, r.tally.lines.covered, r.tally.lines.count])).toEqual([
      ["overlord/swarm", 100, 200],
      ["overlord/todo", 50, 50],
    ]);
    expect(rows.total.lines).toEqual({ count: 260, covered: 158 });
  });
});

describe("the web table", () => {
  it("groups a feature by its directory and the rest by their first directory", () => {
    expect(webUnitOf("/w/web/src/features/chat/ui/Row.tsx")).toBe("src/features/chat");
    expect(webUnitOf("/w/web/src/features/chat/fold.ts")).toBe("src/features/chat");
    expect(webUnitOf("/w/web/src/components/atoms/Button.tsx")).toBe("src/components");
    expect(webUnitOf("/w/web/src/pwa.ts")).toBe("src/pwa.ts");
    expect(webUnitOf("/w/web/../packages/core/src/chat/fold.ts")).toBe("packages/core/chat");
    expect(webUnitOf("/w/packages/api/src/auth.ts")).toBe("packages/api/auth.ts");
  });

  it("leaves vitest's own total out and drops directories with no line", () => {
    const web = webRows({
      total: { lines: { covered: 99, total: 99 } },
      "/w/web/src/lib/a.ts": { lines: { covered: 3, total: 4 } },
      "/w/web/src/env.d.ts": { lines: { covered: 0, total: 0 } },
    });
    expect(web.rows.map((r) => r.name)).toEqual(["src/lib"]);
    expect(web.total.lines).toEqual({ count: 4, covered: 3 });
  });
});

it("a counter with nothing to cover reads 100 percent", () => {
  expect(percent(counter(0, 0))).toBe(100);
  expect(percent(counter(1, 3))).toBe(33.3);
});

describe("test code inside a product file", () => {
  const source = "/w/crates/overlord/src/mesh.rs";
  const testFn = "_RNvNtNtCs1_8overlord4mesh5testss_19a_bad_token_is_refused";
  const productFn = "_RNvNtCs1_8overlord4mesh4open";

  it("is a function whose mangled path holds a tests module, not one named like it", () => {
    expect(isTestFunction(testFn)).toBe(true);
    expect(isTestFunction(productFn)).toBe(false);
    expect(isTestFunction("_RNvNtCs1_8overlord4mesh15tests_aggregate")).toBe(false);
  });

  it("leaves the product file's lines and functions without its test module's", () => {
    const spans = testSpans([
      { filenames: [source], name: testFn, regions: [[20, 1, 24, 2, 1, 0, 0, 0]] },
      { filenames: [source], name: productFn, regions: [[2, 1, 5, 2, 1, 0, 0, 0]] },
    ]);
    expect(spans.get(source)).toEqual([[20, 24]]);
    const lcov = [
      `SF:${source}`,
      `FN:2,${productFn}`,
      `FN:20,${testFn}`,
      `FNDA:1,${productFn}`,
      `FNDA:1,${testFn}`,
      "DA:2,1",
      "DA:3,0",
      "DA:4,1",
      "DA:21,1",
      "DA:22,1",
      "end_of_record",
    ].join("\n");
    expect(productFiles(lcov, spans)).toEqual([
      {
        filename: source,
        summary: { functions: { count: 1, covered: 1 }, lines: { count: 3, covered: 2 } },
      },
    ]);
  });
});

describe("the extension table", () => {
  it("reads each source file's LF and LH and leaves test files out", () => {
    const lcov = [
      "TN:\nSF:overlord-peers.ts\nDA:1,1\nLF:10\nLH:7\nend_of_record",
      "TN:\nSF:overlord-peers.test.ts\nLF:50\nLH:50\nend_of_record",
      "TN:\nSF:lib/overlord.ts\nLF:30\nLH:30\nend_of_record",
      "TN:\nSF:types/empty.ts\nLF:0\nLH:0\nend_of_record\n",
    ].join("\n");
    const { rows, total } = lcovRows(lcov);
    expect(rows.map((row) => [row.name, row.tally.lines])).toEqual([
      ["lib/overlord.ts", { count: 30, covered: 30 }],
      ["overlord-peers.ts", { count: 10, covered: 7 }],
    ]);
    expect(total.lines).toEqual({ count: 40, covered: 37 });
  });
});

describe("the combined table", () => {
  it("weighs each side by its lines, not by its percentage", () => {
    const { rows, total } = combinedRows([
      { count: 1000, covered: 900, side: "rust" },
      { count: 100, covered: 50, side: "extension" },
    ]);
    expect(rows.map((row) => row.name)).toEqual(["rust", "extension"]);
    expect(total.lines).toEqual({ count: 1100, covered: 950 });
  });
});
