import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type * as Rasterize from "./rasterize";
import { SourceIconButton } from "./SourceIconButton";

// jsdom draws no canvas: the redraw is the browser's, checked by Row.stories' upload story; here it hands back a PNG.
vi.mock("./rasterize", async (actual) => ({
  ...(await actual<typeof Rasterize>()),
  rasterize: vi.fn(
    async () => new Blob([new Uint8Array([0x89, 0x50, 0x4e, 0x47])], { type: "image/png" }),
  ),
}));

const PROJECT = "/test/workspace";
const URL_V1 = "/api/sources/slack/icon?project=%2Ftest%2Fworkspace&v=0123456789abcdef";

let calls: Call[] = [];
let stored: string | null = null;
let errors: (string | null)[] = [];

beforeEach(() => {
  stored = null;
  errors = [];
  calls = serve({
    "DELETE /api/sources/:source/icon": ({ params }) => {
      stored = null;
      return { source: params.source, url: null };
    },
    "GET /api/sources/icons": () => ({
      icons: stored === null ? [] : [{ source: "slack", url: stored }],
    }),
    "PUT /api/sources/:source/icon": ({ params }) => {
      stored = URL_V1;
      return { source: params.source, url: URL_V1 };
    },
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <SourceIconButton channel="slack" onError={(e) => errors.push(e)} project={PROJECT} />
    </QueryClientProvider>,
  );
});

const writes = () => calls.filter((c) => c.method !== "GET");
const input = () => screen.getByTestId<HTMLInputElement>("icon-file-slack");

describe("a scout's icon button", () => {
  it("is a button named for its source", () => {
    expect(screen.getByRole("button", { name: "Change Slack icon" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Reset/u })).toBeNull();
  });

  it("refuses a file over 512 KB or of another type, sending nothing", async () => {
    const big = new File([new Uint8Array(512 * 1024 + 1)], "big.png", { type: "image/png" });
    await userEvent.upload(input(), big, { applyAccept: false });
    const gif = new File(["GIF89a"], "anim.gif", { type: "image/gif" });
    await userEvent.upload(input(), gif, { applyAccept: false });
    expect(errors).toEqual([
      "This image is over 512 KB: pick a smaller one.",
      "Pick a PNG, JPEG, WebP or SVG image.",
    ]);
    expect(writes()).toEqual([]);
  });

  it("uploads the picked image as a PNG for its source, then offers Reset, which deletes it", async () => {
    const png = new File([new Uint8Array([1, 2, 3])], "me.png", { type: "image/png" });
    await userEvent.upload(input(), png);
    await waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: { data: "iVBORw==", mimeType: "image/png" },
      method: "PUT",
      path: "/api/sources/slack/icon",
      query: { project: PROJECT },
    });
    await userEvent.click(
      await screen.findByRole("button", { name: "Reset Slack icon to its logo" }),
    );
    await waitFor(() => expect(writes()).toHaveLength(2));
    expect(writes()[1]).toMatchObject({ method: "DELETE", path: "/api/sources/slack/icon" });
    await waitFor(() => expect(screen.queryByRole("button", { name: /^Reset/u })).toBeNull());
    expect(errors).toEqual([null, null]);
  });
});
