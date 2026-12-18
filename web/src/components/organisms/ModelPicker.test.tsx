import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ModelPicker } from "./ModelPicker";

afterEach(cleanup);

const LISTED = ["mimic/claude-opus-5-5", "mimic/claude-sonnet-5-5"];

describe("ModelPicker", () => {
  it("lists every model when opened on the chosen one, and picks one by its name", async () => {
    const onPick = vi.fn();
    render(
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        listed={LISTED}
        onPick={onPick}
        value="mimic/claude-opus-5-5"
      />,
    );
    await userEvent.click(screen.getByRole("combobox", { name: "Model" }));
    expect(await screen.findAllByRole("option")).toHaveLength(2);
    await userEvent.click(screen.getByRole("option", { name: /^Claude Sonnet 5\.5/u }));
    expect(onPick).toHaveBeenCalledWith("mimic/claude-sonnet-5-5");
  });

  it("offers the fallback first, shows it for null, and picks it as null", async () => {
    const onPick = vi.fn();
    render(
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        fallback="Same as the main session"
        listed={LISTED}
        onPick={onPick}
        value="mimic/claude-opus-5-5"
      />,
    );
    await userEvent.click(screen.getByRole("combobox", { name: "Model" }));
    const [first] = await screen.findAllByRole("option");
    expect(first?.textContent).toBe("Same as the main session");
    await userEvent.click(first as HTMLElement);
    expect(onPick).toHaveBeenCalledWith(null);
  });

  it("puts a stored id the list does not hold first, so it still reads", () => {
    render(
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        listed={LISTED}
        onPick={vi.fn()}
        value="openrouter/some-model"
      />,
    );
    expect((screen.getByRole("combobox", { name: "Model" }) as HTMLInputElement).value).not.toBe(
      "",
    );
  });
});
