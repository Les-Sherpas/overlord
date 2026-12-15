import { describe, expect, it } from "vitest";
import { serve } from "../testing/fakeOverlordd";
import { browserLiveSocketPath, browserQuery } from "./browser";

describe("the server browser's calls", () => {
  it("names a tab's live socket by its escaped id", () => {
    expect(browserLiveSocketPath("AB/12 x")).toBe("/api/browser/tabs/AB%2F12%20x/live");
  });

  it("reads the browser's state from GET /api/browser", async () => {
    const state = { enabled: true, tabs: [], up: false };
    const calls = serve({ "GET /api/browser": () => state });
    const client = new (await import("@tanstack/react-query")).QueryClient();
    await expect(client.fetchQuery(browserQuery)).resolves.toEqual(state);
    expect(calls[0]?.path).toBe("/api/browser");
  });
});
