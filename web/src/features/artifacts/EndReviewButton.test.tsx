import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { END_REVIEW_CONFIRM_MS, EndReviewButton } from "./EndReviewButton";

afterEach(() => {
  vi.useRealTimers();
});

describe("EndReviewButton", () => {
  it("ends the review on the second press only", async () => {
    const onEnd = vi.fn();
    render(<EndReviewButton onEnd={onEnd} pending={false} />);
    await userEvent.click(screen.getByRole("button", { name: "End review" }));
    expect(onEnd).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "End review?" }));
    expect(onEnd).toHaveBeenCalledOnce();
    expect(screen.getByRole("button", { name: "End review" })).toBeTruthy();
  });

  it("goes back after a few seconds, or when the focus leaves it", () => {
    vi.useFakeTimers();
    render(<EndReviewButton onEnd={vi.fn()} pending={false} />);
    fireEvent.click(screen.getByRole("button"));
    expect(screen.getByRole("button", { name: "End review?" })).toBeTruthy();
    act(() => {
      vi.advanceTimersByTime(END_REVIEW_CONFIRM_MS);
    });
    expect(screen.getByRole("button", { name: "End review" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button"));
    fireEvent.blur(screen.getByRole("button"));
    expect(screen.getByRole("button", { name: "End review" })).toBeTruthy();
  });

  it("says Ending… and is disabled while the end is pending", () => {
    render(<EndReviewButton onEnd={vi.fn()} pending />);
    const button = screen.getByRole("button", { name: "Ending…" });
    expect((button as HTMLButtonElement).disabled).toBe(true);
  });
});
