import { expect, test } from "vitest";
import { EnvSchema, env } from "./env";

test("parses the Vite env at startup", () => {
  expect(env.MODE).toBe("test");
  expect(env.VITE_OVERLORD_PROJECT).toBe("/perso/overlord");
});

test("rejects a VITE_OVERLORD_API that is not a URL", () => {
  const parsed = EnvSchema.safeParse({ MODE: "test", VITE_OVERLORD_API: "not-a-url" });
  expect(parsed.success).toBe(false);
});

test("takes a VITE_OVERLORD_API that is a URL", () => {
  const parsed = EnvSchema.safeParse({ MODE: "test", VITE_OVERLORD_API: "http://127.0.0.1:7380" });
  expect(parsed.success).toBe(true);
});

test("takes a build mode of its own, as `vite build --mode analyze` sets", () => {
  expect(EnvSchema.safeParse({ MODE: "analyze" }).success).toBe(true);
});
