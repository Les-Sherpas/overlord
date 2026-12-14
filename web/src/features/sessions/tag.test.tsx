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

describe("StateTag as a line", () => {
  it("leads in its tone with no border, and muted under another fact", () => {
    const { rerender } = render(<StateTag line="lead" tag="ci failed" />);
    const lead = screen.getByText("ci failed").parentElement;
    expect(lead?.className).toContain("text-destructive");
    expect(lead?.className).toContain("font-medium");
    expect(lead?.className).not.toContain("border");
    rerender(<StateTag line="aside" tag="ci failed" />);
    const aside = screen.getByText("ci failed").parentElement;
    expect(aside?.className).toContain("text-muted-foreground");
    expect(aside?.className).not.toContain("text-destructive");
  });

  it("reads grey when held, whatever its words", () => {
    render(<StateTag held line="lead" tag="ci failed" />);
    expect(screen.getByText("ci failed").parentElement?.className).toContain(
      "text-muted-foreground",
    );
  });
});
