import type { PendingSelection } from "@overlord/core/models";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ModelPicker } from "./ModelPicker";

afterEach(cleanup);

const LISTED = ["mimic/claude-opus-5-5", "mimic/claude-sonnet-5-5"] as const;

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

  it("reads a removed model and its stored effort without offering it as a new choice", async () => {
    const onPick = vi.fn();
    render(
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        efforts={{ "mimic/claude-opus-5-5": ["off", "high"] }}
        listed={LISTED}
        onPick={onPick}
        value="openrouter/some-model:low"
      />,
    );
    expect(screen.getByText(/some-model.*no longer listed/u)).toBeTruthy();
    expect(screen.getByText(/“low” is unavailable/u)).toBeTruthy();
    const user = userEvent.setup();
    const picker = screen.getByRole("combobox", { name: "Model" });
    await user.click(picker);
    await user.clear(picker);
    await user.type(picker, "some-model{Enter}");
    expect(screen.queryAllByRole("option")).toEqual([]);
    expect(onPick).not.toHaveBeenCalled();
  });

  it("opens the Effort list on a matching key without committing until Enter", async () => {
    const onPick = vi.fn();
    const user = userEvent.setup();
    render(
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        efforts={{ [LISTED[0]]: ["low", "high"] }}
        listed={LISTED}
        onPick={onPick}
        value={`${LISTED[0]}:low`}
      />,
    );
    const effort = screen.getByRole("combobox", { name: "Effort" });
    effort.focus();
    await user.keyboard("h");
    const high = await screen.findByRole("option", { name: "high" });
    await waitFor(() => expect(document.activeElement).toBe(high));
    expect(onPick).not.toHaveBeenCalled();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(document.activeElement).toBe(effort));
    expect(onPick).not.toHaveBeenCalled();
    await user.keyboard("h");
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("option", { name: "high" })),
    );
    await user.keyboard("{Enter}");
    expect(onPick).toHaveBeenCalledExactlyOnceWith(`${LISTED[0]}:high`);
  });

  it("does not commit when the selected effort disappears from the ladder", async () => {
    const onPick = vi.fn();
    const field = (levels: string[]) => (
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        efforts={{ [LISTED[0]]: levels }}
        listed={LISTED}
        onPick={onPick}
        value={`${LISTED[0]}:high`}
      />
    );
    const { rerender } = render(field(["low", "high"]));
    await userEvent.click(screen.getByRole("combobox", { name: "Effort" }));
    await screen.findByRole("option", { name: "high" });
    rerender(field(["low"]));
    expect(screen.getByText(/Effort “high” is unavailable/u)).toBeTruthy();
    expect(onPick).not.toHaveBeenCalled();
  });

  it("keeps the previous effort until the incompatible model's new effort is selected", async () => {
    const onPick = vi.fn();
    const user = userEvent.setup();
    render(
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        efforts={{ [LISTED[0]]: ["high"], [LISTED[1]]: ["persistent", "off", "low"] }}
        listed={LISTED}
        onPick={onPick}
        value={`${LISTED[0]}:high`}
      />,
    );
    const model = screen.getByRole("combobox", { name: "Model" });
    await user.click(model);
    await user.clear(model);
    await user.type(model, "sonnet{ArrowDown}{Enter}");
    expect(onPick).not.toHaveBeenCalled();
    expect(screen.getByText(/“high” is unavailable/u)).toBeTruthy();
    await user.click(screen.getByRole("combobox", { name: "Effort" }));
    const options = within(await screen.findByRole("listbox")).getAllByRole("option");
    expect(options.map((option) => option.textContent)).toEqual(["persistent", "off", "low"]);
    await user.click(screen.getByRole("option", { name: "persistent" }));
    expect(onPick).toHaveBeenCalledWith(`${LISTED[1]}:persistent`);
  });

  it("keeps a removed draft blocked until the user deliberately cancels it", async () => {
    const onPick = vi.fn();
    const onDraftChange = vi.fn();
    const user = userEvent.setup();
    const field = (listed: readonly string[]) => (
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        efforts={{ [LISTED[0]]: ["high"], [LISTED[1]]: [] }}
        listed={listed}
        onDraftChange={onDraftChange}
        onPick={onPick}
        value={`${LISTED[0]}:high`}
      />
    );
    const { rerender } = render(field(LISTED));
    await user.click(screen.getByRole("combobox", { name: "Model" }));
    await user.click(await screen.findByRole("option", { name: /^Claude Sonnet/u }));
    expect(onDraftChange).toHaveBeenLastCalledWith(true);
    rerender(field([LISTED[0]]));
    expect(screen.getByText(/^Draft model .* is no longer listed/u)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Switch without effort override" })).toHaveProperty(
      "disabled",
      true,
    );
    expect(onDraftChange).toHaveBeenLastCalledWith(true);
    expect(onPick).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Cancel model change" }));
    expect(onDraftChange).toHaveBeenLastCalledWith(false);
  });

  it("restores a parent-owned pending model after remount and clears it on Cancel", async () => {
    const onPendingSelectionChange = vi.fn();
    const onPick = vi.fn();
    const user = userEvent.setup();
    const field = (pendingSelection: PendingSelection | null) => (
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        efforts={{ [LISTED[0]]: ["high"], [LISTED[1]]: [] }}
        listed={LISTED}
        onPendingSelectionChange={onPendingSelectionChange}
        onPick={onPick}
        pendingSelection={pendingSelection}
        value={`${LISTED[0]}:high`}
      />
    );
    const original = render(field(null));
    await user.click(screen.getByRole("combobox", { name: "Model" }));
    await user.click(await screen.findByRole("option", { name: /^Claude Sonnet/u }));
    expect(onPendingSelectionChange).toHaveBeenLastCalledWith({ model: LISTED[1] });
    expect(onPick).not.toHaveBeenCalled();

    original.unmount();
    const restored = render(field({ model: LISTED[1] }));
    expect(screen.getByRole("combobox", { name: "Model" })).toHaveProperty(
      "value",
      "Claude Sonnet 5.5",
    );
    await user.click(screen.getByRole("button", { name: "Cancel model change" }));
    expect(onPendingSelectionChange).toHaveBeenLastCalledWith(null);
    restored.rerender(field(null));
    expect(screen.getByRole("combobox", { name: "Model" })).toHaveProperty(
      "value",
      "Claude Opus 5.5",
    );
    expect(onPick).not.toHaveBeenCalled();
  });

  it("requires explicit removal of an override when changing to a model without effort", async () => {
    const onPick = vi.fn();
    const user = userEvent.setup();
    render(
      <ModelPicker
        attrs={{ "aria-label": "Model" }}
        efforts={{ [LISTED[0]]: ["high"], [LISTED[1]]: [] }}
        listed={LISTED}
        onPick={onPick}
        value={`${LISTED[0]}:high`}
      />,
    );
    await user.click(screen.getByRole("combobox", { name: "Model" }));
    await user.click(await screen.findByRole("option", { name: /^Claude Sonnet/u }));
    expect(screen.getByText("Not supported by this model")).toBeTruthy();
    expect(onPick).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Switch without effort override" }));
    expect(onPick).toHaveBeenCalledWith(LISTED[1]);
  });
});
