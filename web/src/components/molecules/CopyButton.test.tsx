import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CopyButton } from "./CopyButton";

afterEach(cleanup);

describe("a copy button", () => {
  it("copies its text and says Copied", async () => {
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    render(<CopyButton label="the path" text="a/b.ts" />);
    await userEvent.click(screen.getByRole("button", { name: "Copy the path" }));
    expect(writeText).toHaveBeenCalledWith("a/b.ts");
    expect(await screen.findByRole("button", { name: "Copied" })).toBeTruthy();
  });

  it("reads a text given as a function when pressed, not before", async () => {
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    let live = "first";
    render(
      <CopyButton label="code" text={() => live}>
        Copy
      </CopyButton>,
    );
    live = "second";
    await userEvent.click(screen.getByRole("button", { name: "Copy code" }));
    expect(writeText).toHaveBeenCalledWith("second");
  });
});
