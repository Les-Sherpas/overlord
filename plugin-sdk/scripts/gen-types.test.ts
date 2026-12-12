import { expect, test as it } from "bun:test";
import { staleFiles } from "./gen-types.ts";

it("the committed SDK types and schema copies are the ones the contract generates", async () => {
  expect(await staleFiles()).toEqual([]);
});
