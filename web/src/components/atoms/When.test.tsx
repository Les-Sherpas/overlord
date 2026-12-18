import { cleanup, render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { When } from "./When";

describe("When", () => {
  it("puts the date of a day before today in a part of its own, so a narrow event line can leave it out; today has none", () => {
    const now = Date.now();
    render(<When at={now - 3 * 86_400_000} />);
    const before = document.querySelector("time");
    expect(before?.querySelector("[data-day]")?.textContent).toMatch(/\d/u);
    expect(before?.title).not.toBe("");
    cleanup();
    render(<When at={now} />);
    expect(document.querySelector("time [data-day]")).toBeNull();
  });
});
