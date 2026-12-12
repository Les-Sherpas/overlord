import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ReadingSection } from "./ReadingSection";
import { resetReading, setReading } from "./reading";

afterEach(() => {
  cleanup();
  resetReading();
});

describe("Settings → Reading", () => {
  it("offers each choice of every control once", () => {
    // Minimap shows the one control that is otherwise hidden.
    setReading({ navigator: "minimap" });
    render(<ReadingSection />);
    const groups = screen.getAllByRole("radiogroup");
    expect(groups.length).toBeGreaterThan(1);
    for (const group of groups) {
      const radios = within(group).getAllByRole("radio");
      const labels = radios.map((r) => r.textContent);
      const spoken = radios.map((r) => r.getAttribute("aria-label"));
      expect(new Set(labels).size, labels.join(" · ")).toBe(labels.length);
      expect(new Set(spoken).size, spoken.join(" · ")).toBe(spoken.length);
    }
  });
});
