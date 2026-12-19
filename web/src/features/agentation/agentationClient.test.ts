import { afterEach, describe, expect, it, vi } from "vitest";
import { endpointFor, lensPage, postMockupAnnotation } from "./agentationClient";

const PICKED = {
  rect: { height: 20, width: 100, x: 10, y: 30 },
  selector: "#total",
  tag: "td",
  text: "Total 42",
};

afterEach(() => {
  vi.unstubAllGlobals();
});

/** A fake agentation server behind the proxy: creates session `s1`, accepts annotations. */
function stubServer() {
  const calls: { url: string; body: unknown }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init: RequestInit) => {
      calls.push({ body: JSON.parse(init.body as string), url });
      return Response.json(url.endsWith("/sessions") ? { id: "s1" } : { id: "a1" });
    }),
  );
  return calls;
}

describe("the agentation client", () => {
  it("names the proxy by the encoded workspace key", () => {
    expect(endpointFor("/perso/overlord")).toBe(
      `${location.origin}/agentation/%2Fperso%2Foverlord`,
    );
  });

  it("creates the page's session once, then posts each annotation to it with the comment and the page url", async () => {
    const calls = stubServer();
    const endpoint = endpointFor("/w-client");
    const frameRect = { height: 400, width: 600, x: 50, y: 100 };
    const page = lensPage("deploys");
    await postMockupAnnotation({ comment: "too wide", endpoint, frameRect, page, picked: PICKED });
    await postMockupAnnotation({ comment: "again", endpoint, frameRect, page, picked: PICKED });
    expect(calls.map((c) => c.url)).toEqual([
      `${endpoint}/sessions`,
      `${endpoint}/sessions/s1/annotations`,
      `${endpoint}/sessions/s1/annotations`,
    ]);
    expect(calls[0]?.body).toEqual({ url: "overlord://lens/deploys" });
    expect(calls[1]?.body).toMatchObject({
      boundingBox: { height: 20, width: 100, x: 60, y: 130 + window.scrollY },
      comment: "too wide",
      element: "td",
      elementPath: "#total",
      nearbyText: "Total 42",
      timestamp: expect.any(Number),
      url: "overlord://lens/deploys",
      x: expect.any(Number),
      y: expect.any(Number),
    });
  });

  it("forgets a failed session, so the next annotation asks for one again", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response("no", { status: 502 })),
    );
    const endpoint = endpointFor("/w-retry");
    const args = {
      comment: "c",
      endpoint,
      frameRect: { height: 1, width: 1, x: 0, y: 0 },
      page: lensPage("x"),
      picked: PICKED,
    };
    await expect(postMockupAnnotation(args)).rejects.toThrow("502");
    const calls = stubServer();
    await postMockupAnnotation(args);
    expect(calls[0]?.url).toBe(`${endpoint}/sessions`);
  });
});
