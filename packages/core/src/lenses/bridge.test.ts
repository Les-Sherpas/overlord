import { describe, expect, it } from "vitest";
import { LENS_BRIDGE, LENS_FETCH, LENS_REQUEST, lensApiPath, lensRequestOf } from "./bridge";

describe("a lens frame's request", () => {
  it("accepts a fetch with any URL as its path and the init as its body", () => {
    const init = { headers: { accept: "application/json" }, secret: { ref: "secret:perso/KEY" } };
    expect(
      lensRequestOf({
        body: init,
        call: 4,
        kind: LENS_REQUEST,
        method: LENS_FETCH,
        path: "https://api.example.com/v1/x?q=1",
      }),
    ).toEqual({ body: init, call: 4, method: "FETCH", path: "https://api.example.com/v1/x?q=1" });
  });

  it("ignores a message that is no request or whose method is no upper-case word", () => {
    expect(lensRequestOf({ call: 1, kind: "other", method: "GET", path: "/api/x" })).toBeNull();
    expect(
      lensRequestOf({ call: 1, kind: LENS_REQUEST, method: "get", path: "/api/x" }),
    ).toBeNull();
  });

  it("defines overlord.fetch in the frame", () => {
    expect(LENS_BRIDGE).toContain("fetch:(url,init)");
  });

  it("keeps an API path in its workspace and refuses any other", () => {
    expect(lensApiPath("/api/snapshot", "/w")).toBe("/api/snapshot?project=%2Fw");
    expect(lensApiPath("https://evil.example/", "/w")).toBeNull();
  });
});
