import { describe, expect, it } from "vitest";
import { pluginTopicOf, relayedTopics } from "./topics";

describe("pluginTopicOf", () => {
  it("maps the stream's topics, and only this plugin's own", () => {
    expect(pluginTopicOf("snapshot", "a@m")).toBe("snapshot");
    expect(pluginTopicOf("status:Ann", "a@m")).toBe("session-status");
    expect(pluginTopicOf("status:Ann:with:colons", "a@m")).toBe("session-status");
    expect(pluginTopicOf("plugin:a@m", "a@m")).toBe("plugin");
    expect(pluginTopicOf("plugin:b@m", "a@m")).toBeNull();
    expect(pluginTopicOf("plugin-files:a@m", "a@m")).toBe("plugin-files");
    expect(pluginTopicOf("plugin-files:b@m", "a@m")).toBeNull();
    for (const unrelated of ["usage", "upgrade", "mcp-auth", "titles:Ann", "artifact:x", "mimic"]) {
      expect(pluginTopicOf(unrelated, "a@m"), unrelated).toBeNull();
    }
  });
});

describe("relayedTopics", () => {
  it("relays only what the frame subscribed to, once each", () => {
    const subscribed = new Set(["sessions", "plugin"] as const);
    expect(
      relayedTopics(
        ["snapshot", "sessions", "plugin:a@m", "plugin:b@m", "sessions", "status:Ann"],
        "a@m",
        subscribed,
      ),
    ).toEqual(["sessions", "plugin"]);
    expect(relayedTopics(["snapshot"], "a@m", new Set())).toEqual([]);
  });
});
