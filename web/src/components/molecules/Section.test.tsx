import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Section } from "./Section";

describe("a panel section", () => {
  it("is named by its heading, with the count after it", () => {
    render(
      <Section count={3} title="Pinned">
        <p>a row</p>
      </Section>,
    );
    const region = screen.getByRole("region", { name: "Pinned" });
    expect(region.querySelector("h2")?.textContent).toBe("Pinned");
    expect(region.querySelector("header")?.textContent).toBe("Pinned3");
    expect(region.textContent).toContain("a row");
    expect(region.id).toBe("");
    expect(region.hasAttribute("tabindex")).toBe(false);
  });

  it("draws no count when it has none, and a count of zero", () => {
    const { rerender } = render(<Section title="Asks">rows</Section>);
    expect(screen.getByRole("region", { name: "Asks" }).querySelector("header")?.textContent).toBe(
      "Asks",
    );
    rerender(
      <Section count={0} title="Asks">
        rows
      </Section>,
    );
    expect(screen.getByRole("region", { name: "Asks" }).querySelector("header")?.textContent).toBe(
      "Asks0",
    );
  });

  it("is a target a jump link can move focus to when it has an anchor", () => {
    render(
      <Section anchor="panel-asks" title="Asks">
        rows
      </Section>,
    );
    const region = screen.getByRole("region", { name: "Asks" });
    expect(region.id).toBe("panel-asks");
    expect(region.getAttribute("tabindex")).toBe("-1");
  });

  it("sets the accent tone on the primary's quiet fill", () => {
    const { rerender } = render(<Section title="Asks">rows</Section>);
    expect(screen.getByRole("region", { name: "Asks" }).className).not.toContain("bg-accent");
    rerender(
      <Section title="Asks" tone="accent">
        rows
      </Section>,
    );
    const region = screen.getByRole("region", { name: "Asks" });
    expect(region.className).toContain("bg-accent");
    expect(region.querySelector("header")?.className).toContain("border-accent-border");
  });
});
