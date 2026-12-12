import { describe, expect, it } from "vitest";
import { artifactOfPin } from "./pins";

describe("artifactOfPin", () => {
  it("reads the artifact a pin stands for from its source, and none for any other pin", () => {
    expect(artifactOfPin({ source: "artifact:art-k3j9x2qd" })).toBe("art-k3j9x2qd");
    expect(artifactOfPin({ source: "upgrade" })).toBeNull();
    expect(artifactOfPin({ source: null })).toBeNull();
  });
});
