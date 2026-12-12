// @vitest-environment jsdom
import { setPlatform } from "@overlord/api/platform";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { testPlatform } from "@overlord/api/testing/platform";
import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { type ChatState, initial } from "./fold";
import { useComposerPrediction } from "./useComposerPrediction";

beforeEach(() => {
  setPlatform(testPlatform());
});

function sessionWith(prediction: ChatState["prediction"]): ChatState {
  return { ...initial([]), prediction };
}

const PATH = "POST /api/sessions/:id/composer-prediction";

describe("omp's next-message offer", () => {
  it("subscribes once the stream is joined and shows the answered offer until the stream speaks", async () => {
    const calls = serve({
      [PATH]: () => ({ choices: ["run the tests"], supported: true }),
    });
    const { result, rerender } = renderHook(
      ({ state }) =>
        useComposerPrediction("Ann", "workspace", { connected: true, enabled: true, state }),
      { initialProps: { state: sessionWith(undefined) } },
    );
    await waitFor(() => expect(result.current.choices).toEqual(["run the tests"]));
    expect(calls.map((c) => [c.path, c.body])).toEqual([
      ["/api/sessions/Ann/composer-prediction", { event: "subscribe" }],
    ]);
    rerender({ state: sessionWith(["show the diff"]) });
    expect(result.current.choices).toEqual(["show the diff"]);
    // A turn began: the stream says none, and the older answer does not come back.
    rerender({ state: sessionWith(null) });
    expect(result.current.choices).toBeNull();
  });

  it("asks nothing while the stream is not joined or the user turned offers off, and shows nothing", async () => {
    const calls = serve({ [PATH]: () => ({ choices: ["x"], supported: true }) });
    const { result } = renderHook(() =>
      useComposerPrediction("Ann", "workspace", {
        connected: false,
        enabled: true,
        state: sessionWith(undefined),
      }),
    );
    const off = renderHook(() =>
      useComposerPrediction("Ann", "workspace", {
        connected: true,
        enabled: false,
        state: sessionWith(["from the stream"]),
      }),
    );
    await act(async () => undefined);
    expect(calls).toEqual([]);
    expect(result.current.choices).toBeNull();
    expect(off.result.current.choices).toBeNull();
  });

  it("subscribes again at every join, since a restarted omp forgot it", async () => {
    const calls = serve({ [PATH]: () => ({ choices: null, supported: true }) });
    const { rerender } = renderHook(
      ({ connected }) =>
        useComposerPrediction("Ann", "workspace", {
          connected,
          enabled: true,
          state: sessionWith(undefined),
        }),
      { initialProps: { connected: true } },
    );
    await waitFor(() => expect(calls).toHaveLength(1));
    rerender({ connected: false });
    rerender({ connected: true });
    await waitFor(() => expect(calls).toHaveLength(2));
  });

  it("leaves no offer when overlordd refuses, and reports shown and accepted rank to omp", async () => {
    let refuse = true;
    const calls = serve({
      [PATH]: ({ body }) =>
        refuse && (body as { event: string }).event === "subscribe"
          ? Response.json({ error: "not running" }, { status: 409 })
          : { choices: null, supported: true },
    });
    const { result } = renderHook(() =>
      useComposerPrediction("Ann", "workspace", {
        connected: true,
        enabled: true,
        state: sessionWith(undefined),
      }),
    );
    await waitFor(() => expect(calls).toHaveLength(1));
    expect(result.current.choices).toBeNull();
    refuse = false;
    act(() => {
      result.current.shown();
      result.current.accepted(0);
    });
    await waitFor(() => expect(calls).toHaveLength(3));
    expect(calls.slice(1).map((c) => c.body)).toEqual([
      { event: "shown" },
      { event: "accepted", rank: 0 },
    ]);
  });
});
