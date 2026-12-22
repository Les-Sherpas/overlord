import { configureApi } from "@overlord/api/client";
import type { Lens } from "@overlord/api/lenses/query";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { LENS_DOCUMENT, LENS_FRAME_URL, LENS_READY } from "@overlord/core/lenses/frame";
import { QueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { webPlatform } from "@/platform";
import { LensFrame } from "./LensFrame";

const LENS: Lens = {
  actions: [],
  question: null,
  html: "<p>hi</p>",
  id: "deploys",
  placement: "dashboard",
  script: null,
  session: null,
  set_by: "builder-1",
  set_ts: 1,
  created_ts: 1,
  template: null,
  title: "Deploys",
};

beforeAll(() => {
  configureApi(webPlatform, new QueryClient());
});

afterEach(() => {
  vi.unstubAllGlobals();
});

/** The frame posts `data` to the host as its own window would. */
function fromFrame(data: unknown, source: Window | null) {
  act(() => {
    window.dispatchEvent(new MessageEvent("message", { data, source }));
  });
}

const request = (call: number, method: string, path: string, body?: unknown) => ({
  body,
  call,
  kind: "overlord-lens-request",
  method,
  path,
});

function mount() {
  const calls = serve({
    "GET /api/lenses/:id/read": ({ query }) => ({ body: `{"read":"${query.path}"}`, status: 200 }),
    "POST /api/lenses/:id/fetch": ({ body }) =>
      (body as { url: string }).url.includes("down")
        ? Response.json({ error: "host revoked" }, { status: 403 })
        : { body: '{"t":1}', headers: { "content-type": "application/json" }, status: 200 },
    "PUT /api/settings/:id": () => ({ ok: true }),
  });
  const view = render(<LensFrame host="dashboard" lens={LENS} project="/w" />);
  const frame = view.container.querySelector("iframe") as HTMLIFrameElement;
  const target = frame.contentWindow as Window;
  const posted = vi.spyOn(target, "postMessage");
  return { calls, frame, posted, target, view };
}

describe("a lens frame's bridge", () => {
  it("answers a GET through the lens's read route, and ignores a message from another window", async () => {
    const { calls, frame, posted, target } = mount();
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(frame.getAttribute("src")).toBe(LENS_FRAME_URL);
    fromFrame({ kind: LENS_READY }, target);
    expect(posted).toHaveBeenCalledWith(
      { html: expect.stringContaining("window.overlord"), kind: LENS_DOCUMENT },
      "*",
    );
    posted.mockClear();

    fromFrame(request(1, "GET", "/api/snapshot"), window);
    fromFrame(request(2, "GET", "/api/snapshot"), target);
    await waitFor(() => expect(posted).toHaveBeenCalledTimes(1));
    expect(posted).toHaveBeenCalledWith(
      {
        body: '{"read":"/api/snapshot?project=%2Fw"}',
        call: 2,
        kind: "overlord-lens-response",
        status: 200,
      },
      "*",
    );
    expect(calls.map((c) => `${c.method} ${c.path}`)).toEqual(["GET /api/lenses/deploys/read"]);
  });

  it("holds a non-GET until Allow, then makes the request with the session", async () => {
    const { calls, posted, target } = mount();
    fromFrame(request(3, "PUT", "/api/settings/x", { value: "on" }), target);
    expect(
      await screen.findByText("This lens wants to PUT /api/settings/x?project=%2Fw"),
    ).toBeTruthy();
    expect(calls).toEqual([]);
    expect(posted).not.toHaveBeenCalled();

    await userEvent.click(screen.getByRole("button", { name: "Allow" }));
    await waitFor(() => expect(posted).toHaveBeenCalledTimes(1));
    expect(calls).toMatchObject([
      { body: { value: "on" }, method: "PUT", path: "/api/settings/x" },
    ]);
    expect(posted.mock.calls[0]?.[0]).toMatchObject({ call: 3, status: 200 });
  });

  it("discards a retired document's confirmation and lets the replacement ask again", async () => {
    const { calls, frame, target, view } = mount();
    fromFrame(request(3, "PUT", "/api/settings/old", { value: "old" }), target);
    expect(screen.getByRole("button", { name: "Allow" })).toBeTruthy();

    view.rerender(
      <LensFrame host="dashboard" lens={{ ...LENS, html: "<p>Revised</p>" }} project="/w" />,
    );
    const replacement = view.container.querySelector("iframe");
    expect(replacement).not.toBe(frame);
    expect(screen.queryByRole("button", { name: "Allow" })).toBeNull();

    fromFrame(request(3, "PUT", "/api/settings/new", { value: "new" }), target);
    expect(screen.queryByRole("button", { name: "Allow" })).toBeNull();
    fromFrame(
      request(3, "PUT", "/api/settings/new", { value: "new" }),
      replacement?.contentWindow ?? null,
    );
    await userEvent.click(screen.getByRole("button", { name: "Allow" }));
    await waitFor(() =>
      expect(calls).toMatchObject([
        { body: { value: "new" }, method: "PUT", path: "/api/settings/new" },
      ]),
    );
  });

  it("does nothing on Deny but tell the frame so", async () => {
    const { calls, posted, target } = mount();
    fromFrame(request(4, "DELETE", "/api/settings/x"), target);
    await userEvent.click(await screen.findByRole("button", { name: "Deny" }));
    expect(calls).toEqual([]);
    expect(posted).toHaveBeenCalledTimes(1);
    expect(posted.mock.calls[0]?.[0]).toMatchObject({ call: 4, status: 403 });
    expect(screen.queryByRole("button", { name: "Allow" })).toBeNull();
  });

  it("sends a fetch to the egress route at once, with no Allow, and answers with its headers", async () => {
    const { calls, posted, target } = mount();
    const init = { method: "POST", secret: { header: "Authorization", ref: "secret:perso/K" } };
    fromFrame(request(5, "FETCH", "https://api.example.com/x", init), target);
    await waitFor(() => expect(posted).toHaveBeenCalledTimes(1));
    expect(screen.queryByRole("button", { name: "Allow" })).toBeNull();
    expect(calls).toMatchObject([
      {
        body: { url: "https://api.example.com/x", ...init },
        path: "/api/lenses/deploys/fetch",
        query: { project: "/w" },
      },
    ]);
    expect(posted).toHaveBeenCalledWith(
      {
        body: '{"t":1}',
        call: 5,
        headers: { "content-type": "application/json" },
        kind: "overlord-lens-response",
        status: 200,
      },
      "*",
    );
  });

  it("answers a refused fetch with the refusal's status and message", async () => {
    const { posted, target } = mount();
    fromFrame(request(6, "FETCH", "https://down.example.com/", {}), target);
    await waitFor(() => expect(posted).toHaveBeenCalledTimes(1));
    expect(posted.mock.calls[0]?.[0]).toMatchObject({
      body: "host revoked",
      call: 6,
      status: 403,
    });
  });
});
