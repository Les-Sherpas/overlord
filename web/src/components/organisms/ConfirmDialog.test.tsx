import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ConfirmDialog } from "./ConfirmDialog";

afterEach(cleanup);

function dialog(over: Partial<Parameters<typeof ConfirmDialog>[0]> = {}) {
  const onConfirm = vi.fn();
  const onOpenChange = vi.fn();
  render(
    <ConfirmDialog
      confirmLabel="Remove"
      description="It comes off the list."
      onConfirm={onConfirm}
      onOpenChange={onOpenChange}
      open
      title="Remove it?"
      {...over}
    />,
  );
  return { onConfirm, onOpenChange };
}

describe("a confirmation", () => {
  it("runs the action on the confirming button and closes on Cancel", async () => {
    const { onConfirm, onOpenChange } = dialog({ cancelLabel: "Keep it" });
    expect(screen.getByRole("alertdialog", { name: "Remove it?" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    expect(onConfirm).toHaveBeenCalledOnce();
    await userEvent.click(screen.getByRole("button", { name: "Keep it" }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("refuses to close and to confirm again while the action runs", async () => {
    const { onConfirm, onOpenChange } = dialog({ pending: true });
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    await userEvent.keyboard("{Escape}");
    expect(onConfirm).not.toHaveBeenCalled();
    expect(onOpenChange).not.toHaveBeenCalled();
  });
});
