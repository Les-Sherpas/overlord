import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { serve } from "../testing/fakeOverlordd";
import { pluginRoutes, REFERENCE_SRC, REFERENCE_VIEW, REVIEW_VIEW } from "../testing/plugins";
import { allowPlugin, frameScreen, pluginsQuery } from "./query";

describe("the plugin reads", () => {
  it("reads the plugins overlordd loaded", async () => {
    const calls = serve(pluginRoutes());
    const view = await new QueryClient().fetchQuery(pluginsQuery("/test/workspace"));
    expect(view).toEqual(REFERENCE_VIEW);
    expect(calls.map((call) => `${call.method} ${call.path}`)).toEqual(["GET /api/plugins"]);
  });

  it("asks for a frame of one screen of one plugin, naming it in the path and the body", async () => {
    const calls = serve(pluginRoutes());
    await expect(frameScreen("reference@overlord", "hello", "/test/workspace")).resolves.toEqual({
      src: REFERENCE_SRC,
    });
    expect(calls).toMatchObject([
      {
        body: { project: "/test/workspace", screen: "hello" },
        method: "POST",
        path: "/api/plugins/reference%40overlord/frame",
      },
    ]);
  });

  it("rejects when overlordd refuses the frame, as it does for a plugin that did not load", async () => {
    serve({
      "POST /api/plugins/:id/frame": () =>
        Response.json({ error: "plugin is not loaded" }, { status: 409 }),
    });
    await expect(frameScreen("bad@m", "hello", "/test/workspace")).rejects.toBeDefined();
  });

  it("allows a plugin under the grant key it was shown, naming the plugin in the path", async () => {
    const calls = serve(pluginRoutes(REVIEW_VIEW));
    await expect(allowPlugin("reference@overlord", "key-new")).resolves.toMatchObject({
      grant: "granted",
    });
    expect(calls).toMatchObject([
      {
        body: { grant_key: "key-new" },
        method: "POST",
        path: "/api/plugins/reference%40overlord/allow",
      },
    ]);
  });

  it("rejects an allow whose key is no longer the plugin's", async () => {
    serve(pluginRoutes(REVIEW_VIEW));
    await expect(allowPlugin("reference@overlord", "key-old")).rejects.toMatchObject({
      error: "the plugin changed since it was shown",
    });
  });
});
