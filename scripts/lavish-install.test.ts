// `bun test scripts/lavish-install.test.ts`: the candidate install's refusal of a version that is no x.y.z, before any npm
// would run.
import { describe, expect, test as it } from "bun:test";
import { install } from "./lavish-install.ts";

describe("install", () => {
  it("refuses what is no x.y.z", async () => {
    await expect(install({ env: {}, root: "/nonexistent", version: "latest" })).rejects.toThrow(
      "no x.y.z",
    );
  });
});
