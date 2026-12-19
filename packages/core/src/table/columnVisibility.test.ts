import { describe, expect, test } from "vitest";
import { columnVisibility } from "./columnVisibility";

const columns = [
  { id: "name", meta: { primary: true as const } },
  { id: "last", meta: { fromRoom: 600 } },
];

describe("columnVisibility fromRoom", () => {
  test("a column leaves a table narrower than its room and stays in a wider one", () => {
    expect(columnVisibility("lg", columns, [], { hidden: [], room: 500 }).visibility).toEqual({
      last: false,
    });
    expect(columnVisibility("lg", columns, [], { hidden: [], room: 600 }).visibility).toEqual({});
  });

  test("an unmeasured table keeps every column", () => {
    expect(columnVisibility("lg", columns, [], { hidden: [], room: null }).visibility).toEqual({});
  });
});
