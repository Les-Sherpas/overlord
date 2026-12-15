import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { composerDrafts } from "@/features/chat/drafts";
import { tabStore } from "@/lib/storage";
import { carryAcrossReload, clearOnSignOut } from "./visitState";

const ASK_CARRY_KEY = "overlord.ask-carry";

beforeEach(() => {
  tabStore.write(ASK_CARRY_KEY, null);
});
afterEach(() => {
  vi.restoreAllMocks();
});

it("carries the ask drafts only once the composers' were carried", async () => {
  vi.spyOn(composerDrafts, "carry").mockResolvedValueOnce(false);
  await expect(carryAcrossReload()).resolves.toBe(false);
  expect(tabStore.read(ASK_CARRY_KEY)).toBeNull();
  vi.spyOn(composerDrafts, "carry").mockResolvedValueOnce(true);
  await expect(carryAcrossReload()).resolves.toBe(true);
  expect(tabStore.read(ASK_CARRY_KEY)).not.toBeNull();
});

it("forgets the composers' drafts on signing out", () => {
  const clear = vi.spyOn(composerDrafts, "clearAll");
  clearOnSignOut();
  expect(clear).toHaveBeenCalledTimes(1);
});
