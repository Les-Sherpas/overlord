import { AuthRefused } from "@overlord/api/auth";
import { type ErrorComponentProps, useRouter } from "@tanstack/react-router";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AuthedError, RETRY_MS, Unreachable } from "./Unreachable";

vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<typeof import("@tanstack/react-router")>()),
  useRouter: vi.fn(),
}));

afterEach(() => {
  vi.useRealTimers();
});

describe("the unreachable page", () => {
  it("says the Mac didn't answer, and tries again on a tap", async () => {
    const retry = vi.fn();
    render(<Unreachable error={new AuthRefused(0, "Failed to fetch")} onRetry={retry} />);
    expect(screen.getByRole("heading", { name: "Overlord can't reach your Mac" })).toBeTruthy();
    expect(screen.getByText(/may be asleep/u)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(retry).toHaveBeenCalledOnce();
  });

  it("tries again on its own, every while and as soon as the device is back online", () => {
    vi.useFakeTimers();
    const retry = vi.fn();
    render(<Unreachable error={new TypeError("Failed to fetch")} onRetry={retry} />);
    vi.advanceTimersByTime(RETRY_MS);
    expect(retry).toHaveBeenCalledTimes(1);
    window.dispatchEvent(new Event("online"));
    expect(retry).toHaveBeenCalledTimes(2);
  });
});

describe("the unreachable page, offline", () => {
  it("says the device is offline, and leaves the error's own words out", () => {
    vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
    render(<Unreachable error={new TypeError("Failed to fetch")} onRetry={vi.fn()} />);
    expect(screen.getByText(/This device is offline/u)).toBeTruthy();
    expect(screen.queryByText("Failed to fetch")).toBeNull();
  });

  it("shows the error's own words under the description when online", () => {
    vi.spyOn(navigator, "onLine", "get").mockReturnValue(true);
    render(<Unreachable error={new TypeError("Failed to fetch")} onRetry={vi.fn()} />);
    expect(screen.getByText("Failed to fetch")).toBeTruthy();
  });
});

describe("what the signed-in layout draws when its session check fails", () => {
  const props = (error: unknown, reset = vi.fn()) =>
    ({ error, info: undefined, reset }) as unknown as ErrorComponentProps;

  it("is the unreachable page when overlordd never answered, its retry resetting the route and reading again", async () => {
    const invalidate = vi.fn(async () => undefined);
    vi.mocked(useRouter).mockReturnValue({ invalidate } as never);
    const reset = vi.fn();
    render(<AuthedError {...props(new AuthRefused(0, "Failed to fetch"), reset)} />);
    expect(screen.getByRole("heading", { name: "Overlord can't reach your Mac" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(reset).toHaveBeenCalledOnce();
    expect(invalidate).toHaveBeenCalledOnce();
  });

  it("is the routes' usual error for an answer of any status", () => {
    vi.mocked(useRouter).mockReturnValue({ invalidate: vi.fn() } as never);
    render(<AuthedError {...props(new AuthRefused(500, "boom"))} />);
    expect(screen.getByRole("heading", { name: "This page failed to load" })).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toBe("boom");
  });
});
