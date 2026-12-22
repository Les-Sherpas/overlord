// @vitest-environment jsdom
import { type ArtifactFrame, frameKey } from "@overlord/api/artifacts/api";
import { setPlatform } from "@overlord/api/platform";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { testPlatform } from "@overlord/api/testing/platform";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { KEEP_ALIVE_MS, LAPSE_MS, useArtifactFrame } from "./useArtifactFrame";

const PROJECT = "/test/workspace";
const ID = "art-k3j9x2qd";

let state = "open";
let calls: Call[] = [];
let frames = 0;

function listed() {
  return {
    createdTs: 1_800_000_000,
    endedTs: null,
    file: "/w/.lavish/billing/index.html",
    files: ["/w/.lavish/billing/index.html"],
    id: ID,
    kind: "lavish",
    pr: null,
    project: null,
    session: "Ann",
    slug: "billing",
    state,
    ticketTitle: null,
    title: "Billing options",
    updatedTs: 1_800_000_000,
  };
}

let hidden = false;
const watchers = new Set<() => void>();

function visibility(value: "hidden" | "visible"): void {
  hidden = value === "hidden";
}

function visibilityChanged(): void {
  for (const watcher of watchers) {
    watcher();
  }
}

/** The hook in a fresh client, its first frame answered; `framed()` counts the frames asked for. */
async function mounted(pending?: Promise<ArtifactFrame>) {
  frames = 0;
  calls = serve({
    "GET /api/artifacts": () => [listed()],
    "POST /api/artifacts/:id/frame": () => {
      frames += 1;
      return frames === 2 && pending !== undefined ? pending : frameOf(frames);
    },
  });
  const client = new QueryClient();
  const wrapper = ({ children }: { children: ReactNode }) =>
    createElement(QueryClientProvider, { client }, children);
  const mount = () =>
    renderHook(
      ({ scheme }: { scheme: "light" | "dark" }) => useArtifactFrame(PROJECT, ID, scheme),
      {
        initialProps: { scheme: "light" },
        wrapper,
      },
    );
  const hook = mount();
  await tick(10);
  return { client, hook, mount };
}

function frameOf(revision: number) {
  return {
    revision,
    src: `/lavish/v/c/artifact/k/index.html?artifact_load_token=tok-${revision}`,
    state,
    title: "Billing options",
  };
}

async function startLapsedRenewal() {
  visibility("hidden");
  await tick(LAPSE_MS + 1);
  visibility("visible");
  act(visibilityChanged);
  await tick(10);
  expect(framed()).toBe(2);
}

const tick = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const framed = () => calls.filter((c) => c.path === `/api/artifacts/${ID}/frame`).length;

beforeEach(() => {
  state = "open";
  visibility("visible");
  watchers.clear();
  setPlatform(
    testPlatform({
      visibility: {
        isHidden: () => hidden,
        subscribe: (watcher) => {
          watchers.add(watcher);
          return () => watchers.delete(watcher);
        },
      },
    }),
  );
  vi.useFakeTimers({ shouldAdvanceTime: false });
});
afterEach(() => {
  vi.useRealTimers();
});

describe("useArtifactFrame keep-alive", () => {
  it("frames an open artifact every minute, and keeps the frame on show", async () => {
    const { hook } = await mounted();
    expect(framed()).toBe(1);
    await tick(KEEP_ALIVE_MS);
    expect(framed()).toBe(2);
    await tick(KEEP_ALIVE_MS);
    expect(framed()).toBe(3);
    expect(hook.result.current.frame?.revision).toBe(1);
  });

  it("keeps the active page and renewal cadence when the theme changes", async () => {
    const { hook } = await mounted();
    await tick(KEEP_ALIVE_MS);
    await tick(KEEP_ALIVE_MS / 2);
    hook.rerender({ scheme: "dark" });

    await tick(KEEP_ALIVE_MS / 2);

    expect(framed()).toBe(3);
    expect(calls.at(-1)?.body).toEqual({ scheme: "dark" });
    expect(hook.result.current.frame?.src).toBe(frameOf(1).src);
  });

  it("recovers a lapsed frame with the current theme, not a pending answer for the previous theme", async () => {
    const renewal = Promise.withResolvers<ArtifactFrame>();
    const { hook } = await mounted(renewal.promise);
    await startLapsedRenewal();
    hook.rerender({ scheme: "dark" });

    renewal.resolve(frameOf(2));
    await tick(10);
    expect(hook.result.current.frame?.src).toBe(frameOf(1).src);

    act(visibilityChanged);
    await tick(10);
    expect(calls.at(-1)?.body).toEqual({ scheme: "dark" });
    expect(hook.result.current.frame?.src).toBe(frameOf(3).src);
  });

  it("does not frame while the page is hidden, and frames at once when it shows again, replacing the page after a lapse", async () => {
    const { hook } = await mounted();
    visibility("hidden");
    await tick(LAPSE_MS * 3);
    expect(framed()).toBe(1);
    visibility("visible");
    await act(async () => {
      visibilityChanged();
      await vi.advanceTimersByTimeAsync(10);
    });
    expect(framed()).toBe(2);
    expect(hook.result.current.frame?.revision).toBe(2);
  });

  it("keeps the page on show when no lapse came before the answer", async () => {
    const { hook } = await mounted();
    await tick(KEEP_ALIVE_MS / 2);
    await act(async () => {
      visibilityChanged();
      await vi.advanceTimersByTimeAsync(10);
    });
    expect(framed()).toBe(2);
    expect(hook.result.current.frame?.revision).toBe(1);
  });

  it("stops once the list says the review ended, and does not start for an ended artifact", async () => {
    const { client, hook } = await mounted();
    await tick(KEEP_ALIVE_MS);
    expect(framed()).toBe(2);
    state = "ended";
    await act(() =>
      client.invalidateQueries({ predicate: (query) => query.queryKey[0] !== "artifact-frame" }),
    );
    await tick(10);
    expect(hook.result.current.state).toBe("ended");
    await tick(KEEP_ALIVE_MS * 3);
    expect(framed()).toBe(2);
  });

  it("stops when the panel unmounts", async () => {
    const { hook } = await mounted();
    hook.unmount();
    await tick(KEEP_ALIVE_MS * 3);
    expect(framed()).toBe(1);
  });

  it.each(["closed", "reopened", "refreshed"] as const)(
    "discards a late renewal when the panel was %s",
    async (transition) => {
      const renewal = Promise.withResolvers<ArtifactFrame>();
      const { client, hook, mount } = await mounted(renewal.promise);
      await startLapsedRenewal();

      if (transition !== "refreshed") {
        hook.unmount();
        await tick(10);
        expect(client.getQueryState(frameKey(PROJECT, ID))).toBeUndefined();
      } else {
        act(() => hook.result.current.retry());
        await tick(10);
      }
      const active = transition === "reopened" ? mount() : hook;
      if (transition !== "closed") {
        await tick(10);
        expect(active.result.current.frame?.src).toBe(frameOf(3).src);
      }

      renewal.resolve({ ...frameOf(2), state: "open" });
      await tick(10);
      if (transition === "closed") {
        expect(client.getQueryState(frameKey(PROJECT, ID))).toBeUndefined();
      } else {
        expect(active.result.current.frame?.src).toBe(frameOf(3).src);
      }
    },
  );
});
