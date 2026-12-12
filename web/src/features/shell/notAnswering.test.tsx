import { StreamStateContext, useChangeStream } from "@overlord/api/shell/useChangeStream";
import { DOWN_AFTER_MS } from "@overlord/core/shell/notAnswering";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeEventSource } from "@/test/fakeEventSource";
import { NotAnswering } from "./NotAnswering";

/** The banner under the shell's change stream, without the rest of the shell. */
function Banner() {
  const stream = useChangeStream("/test/workspace");
  return (
    <StreamStateContext.Provider value={stream}>
      <NotAnswering />
    </StreamStateContext.Provider>
  );
}

function renderBanner(): void {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Banner />
    </QueryClientProvider>,
  );
}

async function advance(ms: number): Promise<void> {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

/** `ms` of an open stream: overlordd's ping every 15 s, so the stream never reads as silent (`SILENT_MS`). */
async function answering(ms: number): Promise<void> {
  for (let passed = 0; passed < ms; passed += 15_000) {
    act(() => FakeEventSource.last().emit("ping", "{}"));
    await advance(15_000);
  }
  act(() => FakeEventSource.last().emit("ping", "{}"));
}

function banner(): HTMLElement | null {
  return screen.queryByRole("alert");
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("NotAnswering", () => {
  it("stays hidden while the stream is open, and through a drop shorter than the delay", async () => {
    renderBanner();
    const stream = FakeEventSource.last();
    act(() => stream.open());
    await answering(2 * DOWN_AFTER_MS);
    expect(banner()).toBeNull();
    act(() => stream.fail());
    await advance(DOWN_AFTER_MS - 1000);
    expect(banner()).toBeNull();
    act(() => stream.open());
    await answering(2 * DOWN_AFTER_MS);
    expect(banner()).toBeNull();
  });

  it("shows once the stream has been down for the whole delay, and goes when it opens again", async () => {
    renderBanner();
    act(() => FakeEventSource.last().open());
    // overlordd stops: the stream drops, then every reopen is refused.
    act(() => FakeEventSource.last().fail(true));
    await advance(DOWN_AFTER_MS - 1000);
    expect(banner()).toBeNull();
    await advance(2000);
    const shown = banner();
    expect(shown?.textContent).toMatch(/^Overlord isn't answering \(since \d{1,2}:\d\d[^)]*\)\./u);
    expect(shown?.textContent).toContain("The page shows the last data it got.");
    expect(shown?.textContent).toContain("The connection to it failed");
    act(() => FakeEventSource.last().open());
    await advance(1000);
    expect(banner()).toBeNull();
  });

  it("shows when the first stream never opens", async () => {
    renderBanner();
    act(() => FakeEventSource.last().fail(true));
    await advance(DOWN_AFTER_MS + 1000);
    expect(banner()).not.toBeNull();
  });

  it("goes for this silence when dismissed, and says the next one again", async () => {
    renderBanner();
    act(() => FakeEventSource.last().fail(true));
    await advance(DOWN_AFTER_MS + 1000);
    fireEvent.click(screen.getByRole("button", { name: "Dismiss the connection warning" }));
    expect(banner()).toBeNull();
    act(() => FakeEventSource.last().open());
    act(() => FakeEventSource.last().fail(true));
    await advance(DOWN_AFTER_MS + 1000);
    expect(banner()).not.toBeNull();
  });
});
