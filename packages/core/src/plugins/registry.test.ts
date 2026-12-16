import type { PluginsView, PluginView } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { screenKeyOf, screenRegistry } from "./registry";

const screen = (id: string, order: number, title = id) => ({
  fill: false,
  icon: "puzzle" as const,
  id,
  order,
  placement: "resident" as const,
  title,
});
const plugin = (id: string, over: Partial<PluginView> = {}): PluginView => ({
  components: { mcp_servers: [], skills: [] },
  description: null,
  enabled: true,
  grant: "granted",
  grant_key: `key-${id}`,
  id,
  name: id,
  permissions: [],
  screens: [screen("main", 10)],
  shown: true,
  source: { kind: "marketplace", marketplace: "m" },
  state: { kind: "ok" },
  version: "1.0.0",
  ...over,
});

describe("screenRegistry", () => {
  it("lists nothing while the workspace's plugin screens are off, and leaves out a plugin hidden there", () => {
    const off: PluginsView = {
      overlord_version: "10.1.0",
      plugins_enabled: false,
      plugins: [plugin("a@m")],
    };
    expect(screenRegistry(off, []).resident).toEqual([]);
    const hidden: PluginsView = {
      overlord_version: "10.1.0",
      plugins_enabled: true,
      plugins: [plugin("a@m", { shown: false }), plugin("b@m")],
    };
    expect(screenRegistry(hidden, []).resident.map((entry) => entry.pluginId)).toEqual(["b@m"]);
  });

  it("lists only the screens of plugins that are enabled and whose manifest is ok", () => {
    const view: PluginsView = {
      overlord_version: "10.1.0",
      plugins_enabled: true,
      plugins: [
        plugin("good@m"),
        plugin("off@m", { enabled: false }),
        plugin("bad@m", { state: { errors: [{ message: "x", pointer: "/a" }], kind: "invalid" } }),
        plugin("new@m", { state: { contract: { major: 2, minor: 0 }, kind: "unsupported" } }),
      ],
    };
    expect(screenRegistry(view, []).resident.map((entry) => entry.key)).toEqual([
      "screen:good@m/main",
    ]);
  });

  it("carries each plugin's grant state and permissions on its entries, a screen to review included", () => {
    const view: PluginsView = {
      overlord_version: "10.1.0",
      plugins_enabled: true,
      plugins: [plugin("a@m", { grant: "needs_review", permissions: [{ kind: "sessions.read" }] })],
    };
    expect(screenRegistry(view, []).resident[0]).toMatchObject({
      grant: "needs_review",
      permissions: [{ kind: "sessions.read" }],
    });
  });

  it("lists the screens that declare a card, resident or launcher, by order then title, with their size", () => {
    const view: PluginsView = {
      overlord_version: "10.1.0",
      plugins_enabled: true,
      plugins: [
        plugin("a@m", {
          screens: [
            { ...screen("zeta", 20), card: { size: "m" } },
            { ...screen("plain", 5) },
            { ...screen("alpha", 20), card: { size: "s" }, placement: "launcher" },
          ],
        }),
        plugin("off@m", { enabled: false, screens: [{ ...screen("x", 1), card: { size: "s" } }] }),
      ],
    };
    const registry = screenRegistry(view, []);
    expect(registry.cards.map((entry) => [entry.key, entry.card?.size])).toEqual([
      ["screen:a@m/alpha", "s"],
      ["screen:a@m/zeta", "m"],
    ]);
    expect(registry.byKey.get("screen:a@m/plain")?.card).toBeNull();
  });

  it("is empty before the plugins are read", () => {
    const registry = screenRegistry(undefined, []);
    expect(registry.cards).toEqual([]);
    expect(registry.resident).toEqual([]);
    expect(registry.launcher).toEqual([]);
    expect(registry.byKey.size).toBe(0);
  });

  it("orders residents by the user's order, then the plugin's order, then the title", () => {
    const view: PluginsView = {
      overlord_version: "10.1.0",
      plugins_enabled: true,
      plugins: [
        plugin("a@m", { screens: [screen("z", 5, "Zed"), screen("y", 5, "Why"), screen("x", 1)] }),
        plugin("b@m", { screens: [screen("u", 99)] }),
      ],
    };
    expect(screenRegistry(view, []).resident.map((entry) => entry.screenId)).toEqual([
      "x",
      "y",
      "z",
      "u",
    ]);
    expect(
      screenRegistry(view, [screenKeyOf("b@m", "u"), screenKeyOf("a@m", "z")]).resident.map(
        (entry) => entry.screenId,
      ),
    ).toEqual(["u", "z", "x", "y"]);
  });

  it("keeps launcher screens apart, by order then title, and finds any entry by its key", () => {
    const view: PluginsView = {
      overlord_version: "10.1.0",
      plugins_enabled: true,
      plugins: [
        plugin("a@m", {
          screens: [
            { ...screen("l2", 2), placement: "launcher" },
            { ...screen("l1", 1), placement: "launcher" },
            screen("r", 3),
          ],
        }),
      ],
    };
    const registry = screenRegistry(view, []);
    expect(registry.launcher.map((entry) => entry.screenId)).toEqual(["l1", "l2"]);
    expect(registry.resident.map((entry) => entry.screenId)).toEqual(["r"]);
    expect(registry.byKey.get("screen:a@m/l1")?.placement).toBe("launcher");
  });
});
