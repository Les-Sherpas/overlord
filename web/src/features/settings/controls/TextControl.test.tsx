import type { SettingRow } from "@overlord/api/client/types.gen";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { TextControl } from "./TextControl";

const AGENTS: SettingRow = {
  applies: "live",
  changed: true,
  control: { k: "number", min: 1 },
  default: "4",
  id: "capacity.agents",
  label: "Agents",
  note: "",
  section: "Capacity",
  set: ["overlord", "settings", "set"],
  source: "s",
  tab: "automation",
  value: "6",
  visible: true,
};

function mount(row: SettingRow = AGENTS) {
  const write = vi.fn();
  const reset = vi.fn();
  render(<TextControl disabled={false} landed={0} reset={reset} row={row} write={write} />);
  return { field: screen.getByRole("spinbutton", { name: "Agents" }), reset, write };
}

describe("TextControl", () => {
  it("shows why a number under its minimum or not whole is refused, keeps Save off and writes nothing", async () => {
    const user = userEvent.setup();
    const { field, write } = mount();
    await user.clear(field);
    await user.type(field, "0{Enter}");
    expect(screen.getByText("A whole number, at least 1.")).toBeTruthy();
    expect(field.getAttribute("aria-invalid")).toBe("true");
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(true);
    expect(write).not.toHaveBeenCalled();
  });

  it("writes a valid number on Enter", async () => {
    const user = userEvent.setup();
    const { field, write } = mount();
    await user.clear(field);
    await user.type(field, "8{Enter}");
    expect(write).toHaveBeenCalledWith("8");
  });

  it("gives an emptied field the row's default back", async () => {
    const user = userEvent.setup();
    const { field, reset, write } = mount();
    await user.clear(field);
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(reset).toHaveBeenCalledOnce();
    expect(write).not.toHaveBeenCalled();
  });

  it("Revert puts the stored value back, and an unchanged field offers no Save", async () => {
    const user = userEvent.setup();
    const { field } = mount();
    await user.clear(field);
    await user.type(field, "9");
    await user.click(screen.getByRole("button", { name: "Revert" }));
    expect((field as HTMLInputElement).value).toBe("6");
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
  });

  it("shows a row nothing writes as its value, with no field", () => {
    const { set: _, ...readOnly } = AGENTS;
    render(<TextControl disabled={false} landed={0} reset={null} row={readOnly} write={vi.fn()} />);
    expect(screen.getByText(/can't be changed here/u)).toBeTruthy();
    expect(screen.queryByRole("spinbutton")).toBeNull();
  });
});
