import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { StateTag } from "./tag";

afterEach(cleanup);

describe("StateTag", () => {
  it("draws waiting neutral with an icon", () => {
    render(<StateTag tag="waiting" />);
    const chip = screen.getByText("waiting").parentElement;
    expect(chip?.className).toContain("text-muted-foreground");
    expect(chip?.className).not.toContain("text-destructive");
    expect(chip?.querySelector("svg")).not.toBeNull();
  });

  it("draws blocked warn, never red", () => {
    render(<StateTag tag="blocked" />);
    const chip = screen.getByText("blocked").parentElement;
    expect(chip?.className).toContain("text-warn");
    expect(chip?.className).not.toContain("text-destructive");
  });

  it("draws any other tag without an icon", () => {
    const { container } = render(<StateTag tag="implementing" />);
    expect(container.querySelectorAll("svg")).toHaveLength(0);
  });
});
