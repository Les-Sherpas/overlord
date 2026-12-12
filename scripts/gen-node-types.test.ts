import { expect, test as it } from "bun:test";
import { isStale } from "./gen-node-types.ts";

it("the committed node protocol types are the ones contract/node/v1 generates", async () => {
  expect(await isStale()).toBe(false);
});
