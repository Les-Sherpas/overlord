import { expect, test } from "bun:test";
import { join } from "node:path";

test("server ops report failures and finish deferred setup on retry", () => {
  const result = Bun.spawnSync(["bash", join(import.meta.dir, "server-ops.test.sh")]);
  expect(result.exitCode, result.stderr.toString()).toBe(0);
}, 15_000);
