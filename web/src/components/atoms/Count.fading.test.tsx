import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { Count } from "./Count";

const flow = vi.hoisted(() => ({ supported: true }));
vi.mock("@number-flow/react", () => ({
  default: ({ value, className }: { value: number; className?: string }) => (
    <output className={className} data-testid="roll">
      {value}
    </output>
  ),
  useIsSupported: () => flow.supported,
}));

beforeEach(() => {
  flow.supported = true;
});

describe("Count where the digits can roll", () => {
  it("hands the number to the rolling digits", () => {
    stubMatchMedia(false);
    render(<Count className="text-xs" value={7} />);
    expect(screen.getByTestId("roll").textContent).toBe("7");
    expect(screen.getByTestId("roll").className).toBe("text-xs");
  });

  it("fades the new number in place, not on its first draw, for a reader who asked for less motion", () => {
    stubMatchMedia(true);
    const { rerender } = render(<Count value={7} />);
    expect(screen.queryByTestId("roll")).toBeNull();
    expect(screen.getByText("7").className).not.toContain("transition-opacity");
    rerender(<Count value={8} />);
    expect(screen.getByText("8").className).toContain("transition-opacity");
  });

  it("draws plain text where the roll cannot run, whatever the motion preference", () => {
    flow.supported = false;
    stubMatchMedia(true);
    render(<Count value={5} />);
    expect(screen.getByText("5").className).toBe("tabular-nums");
  });
});
