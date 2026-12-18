import { type ErrorComponentProps, useRouter } from "@tanstack/react-router";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { QueryWait, RouteError, RoutePending } from "./RouteError";

vi.mock("@tanstack/react-router", async (original) => ({
  ...(await original<typeof import("@tanstack/react-router")>()),
  useRouter: vi.fn(),
}));

describe("a route that failed", () => {
  it("says what overlordd said, and a retry resets the route and reads it again", async () => {
    const invalidate = vi.fn(async () => undefined);
    vi.mocked(useRouter).mockReturnValue({ invalidate } as never);
    const reset = vi.fn();
    render(
      <RouteError
        error={{ error: "the store is locked" }}
        info={{ componentStack: "" }}
        reset={reset as ErrorComponentProps["reset"]}
      />,
    );
    expect(screen.getByRole("heading", { name: "This page failed to load" })).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toBe("the store is locked");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(reset).toHaveBeenCalledOnce();
    expect(invalidate).toHaveBeenCalledOnce();
  });
});

describe("a page waiting for its read", () => {
  const query = (over: Partial<Parameters<typeof QueryWait>[0]["query"]> = {}) => ({
    error: null,
    isFetching: false,
    refetch: vi.fn(),
    ...over,
  });

  it("says it is loading while the read has not failed", () => {
    render(<QueryWait query={query({ isFetching: true })} />);
    expect(screen.getByText("Loading…")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says why the read failed, and Try again reads it once more", async () => {
    const read = query({ error: new Error("overlordd is restarting") });
    render(<QueryWait query={read} />);
    expect(screen.getByRole("alert").textContent).toBe("overlordd is restarting");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(read.refetch).toHaveBeenCalledOnce();
  });

  it("disables Try again while the retry is on its way", () => {
    render(<QueryWait query={query({ error: new Error("down"), isFetching: true })} />);
    expect((screen.getByRole("button", { name: "Try again" }) as HTMLButtonElement).disabled).toBe(
      true,
    );
  });

  it("draws the pending page as a plain line", () => {
    render(<RoutePending />);
    expect(screen.getByText("Loading…")).toBeTruthy();
  });
});
