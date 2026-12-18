import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { Count } from "./Count";

afterEach(cleanup);

describe("Count", () => {
  it("draws the number as text where the roll cannot run, and keeps its classes", () => {
    const { rerender } = render(<Count className="text-muted-foreground" value={3} />);
    expect(screen.getByText("3").className).toContain("text-muted-foreground");
    rerender(<Count className="text-muted-foreground" value={4} />);
    expect(screen.getByText("4")).toBeTruthy();
  });
});
